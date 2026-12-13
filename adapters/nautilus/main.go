// Factory-Sim in-process adapter. All buffers are borrowed for one call.
package main

/*
#include <stdint.h>

// Wire format for plc_scan_typed_v1. Reserved must be zero.
// Signed integers use sign-extended two's complement, floats use IEEE bits,
// and TIME is a nonnegative count of nanoseconds.
enum {
    PLC_BOOL = 1, PLC_I16, PLC_I32, PLC_I64, PLC_U16, PLC_U32, PLC_U64,
    PLC_F32, PLC_F64, PLC_TIME
};
typedef struct {
    uint32_t kind;
    uint32_t reserved;
    uint64_t bits;
} PlcSignalValueV1;

// Immutable runtime task descriptor returned in execution order.
typedef struct {
    uint32_t task_id;
    uint32_t period_ticks;
    uint64_t interval_ns;
} PlcTaskScheduleV1;

// Signal descriptors use a separate, contiguous UTF-8 name buffer.
enum { PLC_INPUT = 1, PLC_OUTPUT };
typedef struct {
    uint32_t signal_id;
    uint32_t direction;
    uint32_t wire_kind;
    uint32_t iec_kind;
    uint32_t name_offset;
    uint32_t name_length;
} PlcSignalSpecV1;
*/
import "C"
import (
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"runtime"
	"runtime/cgo"
	"strings"
	"sync"
	"time"
	"unsafe"

	"github.com/joyautomation/nautilus/acceptance"
	nio "github.com/joyautomation/nautilus/io"
	"github.com/joyautomation/nautilus/lang/ir"
	"github.com/joyautomation/nautilus/lang/st"
	rt "github.com/joyautomation/nautilus/runtime"
)

var revision string // injected by the pinned build
type binding struct {
	Signal, Direction string
	Type              string `json:"value_type"`
}
type task struct {
	Name, Program string
	Period        uint32 `json:"period_ticks"`
}
type config struct {
	ClockHz   uint32 `json:"clock_hz"`
	Tasks     []task
	Period    uint32 `json:"period_ticks"`
	Program   string
	Libraries []string
	Bindings  []binding
	Initial   map[string]json.RawMessage
}
type scheduledTask struct {
	rt.TaskSchedule
	period uint64
}

type resolvedPort struct {
	binding
	direction uint32
	wireKind  uint32
	iecKind   uint32
}

type factoryClock struct {
	*acceptance.VirtualClock
}

func (clock factoryClock) FactoryTimerFractionNs() int64 {
	return int64(clock.Now().Nanosecond()) % int64(time.Millisecond)
}

type controller struct {
	runtime *rt.Runtime
	tasks   []scheduledTask
	sync.Mutex
	clock       *acceptance.VirtualClock
	portImage   *rt.FactoryPortImage
	ports       []resolvedPort
	nameBytes   uint32
	inputSlots  []int
	inputs      []any
	outputSlots []int
	sampled     []any
	outputs     []uint64
	typedOnly   bool
	fault       error
	clockHz     uint64
	tick        uint64
}

func convert(v float64, kind string) (any, error) {
	switch kind {
	case "bool":
		if v == 1 || v == 0 {
			return v == 1, nil
		}
	case "int":
		if math.Trunc(v) == v && v >= math.MinInt32 && v <= math.MaxInt32 {
			return int64(v), nil
		}
	case "float":
		if !math.IsNaN(v) && math.Abs(v) <= math.MaxFloat32 {
			return v, nil
		}
	}
	return nil, fmt.Errorf("invalid %s value %v", kind, v)
}

type scalar struct {
	kind uint32
	iec  string
}

func signalType(name string) scalar {
	switch name {
	case "bool":
		return scalar{C.PLC_BOOL, "BOOL"}
	case "i16":
		return scalar{C.PLC_I16, "INT"}
	case "int", "i32":
		return scalar{C.PLC_I32, "DINT"}
	case "i64":
		return scalar{C.PLC_I64, "LINT"}
	case "u16":
		return scalar{C.PLC_U16, "UINT"}
	case "u32":
		return scalar{C.PLC_U32, "UDINT"}
	case "u64":
		return scalar{C.PLC_U64, "ULINT"}
	case "float", "f32":
		return scalar{C.PLC_F32, "REAL"}
	case "f64":
		return scalar{C.PLC_F64, "LREAL"}
	case "time":
		return scalar{C.PLC_TIME, "TIME"}
	default:
		return scalar{}
	}
}

func typedInput(kind uint32, bits uint64) (any, error) {
	signed := int64(bits)
	switch kind {
	case C.PLC_BOOL:
		if bits <= 1 {
			return bits == 1, nil
		}
	case C.PLC_I16:
		if signed >= math.MinInt16 && signed <= math.MaxInt16 {
			return signed, nil
		}
	case C.PLC_I32:
		if signed >= math.MinInt32 && signed <= math.MaxInt32 {
			return signed, nil
		}
	case C.PLC_I64:
		return signed, nil
	case C.PLC_U16:
		if bits <= math.MaxUint16 {
			return signed, nil
		}
	case C.PLC_U32:
		if bits <= math.MaxUint32 {
			return signed, nil
		}
	case C.PLC_U64:
		// The pinned Nautilus IR evaluates integers as signed int64.
		if bits <= math.MaxInt64 {
			return signed, nil
		}
	case C.PLC_F32:
		if bits <= math.MaxUint32 {
			f := float64(math.Float32frombits(uint32(bits)))
			if !math.IsNaN(f) && !math.IsInf(f, 0) {
				return f, nil
			}
		}
	case C.PLC_F64:
		f := math.Float64frombits(bits)
		if !math.IsNaN(f) && !math.IsInf(f, 0) {
			return f, nil
		}
	case C.PLC_TIME:
		if bits%uint64(time.Millisecond) == 0 {
			return ir.TimeVal(int64(bits / uint64(time.Millisecond))), nil
		}
	}
	return nil, fmt.Errorf("invalid scalar type %d or payload %#x", kind, bits)
}

func typedOutput(kind uint32, value any) (uint64, error) {
	var bits uint64
	switch x := value.(type) {
	case bool:
		if kind != C.PLC_BOOL {
			return 0, fmt.Errorf("expected numeric output, got BOOL")
		}
		if x {
			bits = 1
		}
	case int64:
		switch kind {
		case C.PLC_I16, C.PLC_I32, C.PLC_I64, C.PLC_U16, C.PLC_U32, C.PLC_U64:
			bits = uint64(x)
		case C.PLC_TIME:
			if x < 0 || uint64(x) > math.MaxUint64/uint64(time.Millisecond) {
				return 0, fmt.Errorf("TIME %d ms outside wire range", x)
			}
			bits = uint64(x) * uint64(time.Millisecond)
		default:
			return 0, fmt.Errorf("unexpected integral output for wire type %d", kind)
		}
	case float64:
		switch kind {
		case C.PLC_F32:
			bits = uint64(math.Float32bits(float32(x)))
		case C.PLC_F64:
			bits = math.Float64bits(x)
		default:
			return 0, fmt.Errorf("unexpected real output for wire type %d", kind)
		}
	default:
		return 0, fmt.Errorf("bad runtime output (%T)", value)
	}
	_, err := typedInput(kind, bits)
	return bits, err
}

// Legacy initial values are JSON scalars. Wider values are explicit typed
// objects, for example {"i64":9007199254740993}.
func parseInitial(raw json.RawMessage) (any, scalar, error) {
	if !bytes.HasPrefix(bytes.TrimSpace(raw), []byte("{")) {
		var value any
		err := json.Unmarshal(raw, &value)
		return value, scalar{}, err
	}
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(raw, &fields); err != nil {
		return nil, scalar{}, err
	}
	if len(fields) != 1 {
		return nil, scalar{}, fmt.Errorf("expected one typed initial value")
	}
	for name, number := range fields {
		if bytes.Equal(bytes.TrimSpace(number), []byte("null")) {
			return nil, scalar{}, fmt.Errorf("initial %s cannot be null", name)
		}
		kind := signalType(name)
		var bits uint64
		switch kind.kind {
		case C.PLC_I16, C.PLC_I64:
			var value int64
			if err := json.Unmarshal(number, &value); err != nil {
				return nil, scalar{}, err
			}
			bits = uint64(value)
		case C.PLC_U16, C.PLC_U32, C.PLC_U64, C.PLC_TIME:
			if err := json.Unmarshal(number, &bits); err != nil {
				return nil, scalar{}, err
			}
		case C.PLC_F64:
			var value float64
			if err := json.Unmarshal(number, &value); err != nil {
				return nil, scalar{}, err
			}
			bits = math.Float64bits(value)
		default:
			return nil, scalar{}, fmt.Errorf("unknown extended initial type %q", name)
		}
		value, err := typedInput(kind.kind, bits)
		return value, kind, err
	}
	panic("expected one decoded initial field")
}

type preparedDefinition struct {
	cfg      config
	programs sync.Map // source -> func() (*rt.PreparedPLC, error)
}

func (d *preparedDefinition) newProgram(src string, opts st.LowerOpts) (*rt.Program, error) {
	// The definition owns an immutable resource configuration, so all
	// instantiations have the same scope and peer set for this source.
	lower := sync.OnceValues(func() (*rt.PreparedPLC, error) { return rt.PreparePLC(src, opts) })
	entry, _ := d.programs.LoadOrStore(src, lower)
	program, err := entry.(func() (*rt.PreparedPLC, error))()
	if err != nil {
		return nil, err
	}
	return program.NewProgram(opts), nil
}

func create(cfg config) (*controller, error) {
	return createWithCompiler(cfg, rt.CompileWith)
}

func createWithCompiler(cfg config, compile func(string, st.LowerOpts) (*rt.Program, error)) (*controller, error) {
	if cfg.ClockHz == 0 {
		cfg.ClockHz = 120
	}
	if cfg.ClockHz > 1_000_000_000 {
		return nil, fmt.Errorf("timebase exceeds nanosecond precision")
	}
	hz := int64(cfg.ClockHz)
	ns := int64(cfg.Period) * 1e9
	if ns == 0 {
		return nil, fmt.Errorf("main period must be positive")
	}
	opts := rt.Options{Scan: time.Duration(ns / hz), Program: cfg.Program, Libraries: cfg.Libraries, Seed: nio.Values{}}
	for _, t := range cfg.Tasks {
		ns := int64(t.Period) * 1000000000
		if ns == 0 {
			return nil, fmt.Errorf("task %s period must be positive", t.Name)
		}
		opts.Tasks = append(opts.Tasks, rt.Task{Name: t.Name, Program: t.Program, Scan: time.Duration(ns / hz), Libraries: cfg.Libraries})
	}
	for _, p := range cfg.Bindings {
		if p.Direction == "sensor" {
			opts.Inputs = append(opts.Inputs, p.Signal)
		} else if p.Direction == "actuator" {
			opts.Outputs = append(opts.Outputs, p.Signal)
		} else {
			return nil, fmt.Errorf("invalid direction")
		}
		zero, err := typedInput(signalType(p.Type).kind, 0)
		if err != nil {
			return nil, err
		}
		opts.Seed[p.Signal] = zero
	}
	initial := make(map[string]any, len(cfg.Initial))
	initialTypes := make(map[string]scalar)
	for key, raw := range cfg.Initial {
		value, kind, err := parseInitial(raw)
		if err != nil {
			return nil, fmt.Errorf("initial %s: %w", key, err)
		}
		initial[key] = value
		if kind.kind != 0 {
			initialTypes[key] = kind
			// Apply typed values after the runtime exposes the declarations.
			continue
		}
		if !strings.Contains(key, "::") {
			opts.Seed[key] = value
		}
	}
	clock := acceptance.NewClock()
	opts.Clock = factoryClock{clock}
	runtime, err := rt.NewWithCompiler(opts, compile)
	if err != nil {
		return nil, err
	}
	tasks, err := runtimeSchedule(cfg, runtime.Schedule())
	if err != nil {
		return nil, err
	}
	types := runtime.TagTypes()
	for key, value := range initial {
		declaration := initialTypes[key]
		if task, name, local := strings.Cut(key, "::"); local {
			prog := runtime.TaskProgram(task)
			if task == "" || prog == nil {
				return nil, fmt.Errorf("unknown initial variable task %q", task)
			}
			if duration, ok := value.(ir.Value); ok {
				value = duration.I // InitializeTypedLocal takes TIME in milliseconds.
			}
			if err := prog.InitializeTypedLocal(name, declaration.iec, value); err != nil {
				return nil, fmt.Errorf("initial %s: %w", key, err)
			}
			continue
		}
		kind := types[key].String()
		if declaration.kind != 0 {
			if declaration.iec != kind {
				return nil, fmt.Errorf("initial %s expects %s, ST declaration is %s", key, declaration.iec, kind)
			}
			runtime.Tags().Set(key, value)
			continue
		}
		switch kind {
		case "BOOL":
			if _, ok := value.(bool); !ok {
				return nil, fmt.Errorf("initial %s must be BOOL", key)
			}
		case "DINT", "INT", "REAL", "LREAL":
			v, ok := value.(float64)
			if !ok {
				return nil, fmt.Errorf("initial %s must be numeric", key)
			}
			expected := "float"
			if kind == "INT" || kind == "DINT" {
				expected = "int"
			}
			if kind == "INT" && (v < math.MinInt16 || v > math.MaxInt16) {
				return nil, fmt.Errorf("initial %s outside INT range", key)
			}
			val, err := convert(v, expected)
			if err != nil {
				return nil, err
			}
			runtime.Tags().Set(key, val)
		default:
			return nil, fmt.Errorf("initial variable %s has unsupported or missing type %s", key, kind)
		}
	}
	ports, nameBytes, typedOnly, err := runtimePorts(cfg.Bindings, runtime.Inputs(), runtime.Outputs(), types)
	if err != nil {
		return nil, err
	}
	portImage, err := runtime.BindFactoryPortImage(opts.Inputs, opts.Outputs)
	if err != nil {
		return nil, err
	}
	inputSlots := make([]int, 0, len(opts.Inputs))
	outputSlots := make([]int, 0, len(opts.Outputs))
	for i, port := range ports {
		if port.direction == C.PLC_INPUT {
			inputSlots = append(inputSlots, i)
		} else {
			outputSlots = append(outputSlots, i)
		}
	}
	return &controller{
		runtime: runtime, clockHz: uint64(hz), tasks: tasks, clock: clock, portImage: portImage,
		ports: ports, nameBytes: nameBytes, typedOnly: typedOnly,
		inputSlots: inputSlots, inputs: make([]any, len(inputSlots)),
		outputSlots: outputSlots, sampled: make([]any, len(outputSlots)), outputs: make([]uint64, len(outputSlots)),
	}, nil
}

func runtimePorts(bindings []binding, inputs, outputs []string, types map[string]*ir.Type) ([]resolvedPort, uint32, bool, error) {
	directions := make(map[string]uint32, len(inputs)+len(outputs))
	for _, name := range inputs {
		directions[name] = C.PLC_INPUT
	}
	for _, name := range outputs {
		directions[name] = C.PLC_OUTPUT
	}
	ports := make([]resolvedPort, len(bindings))
	var nameBytes uint64
	typedOnly := false
	for i, port := range bindings {
		want := uint32(C.PLC_INPUT)
		if port.Direction == "actuator" {
			want = C.PLC_OUTPUT
		}
		direction := directions[port.Signal]
		if direction != want {
			return nil, 0, false, fmt.Errorf("port %s missing from Nautilus %s ports or declared in the wrong direction", port.Signal, port.Direction)
		}
		delete(directions, port.Signal)

		declared := types[port.Signal].String()
		wire := signalType(port.Type)
		kind := wire.kind
		if port.Type == "float" && declared == "LREAL" {
			kind = C.PLC_F64
		} else if kind == 0 || declared != wire.iec {
			return nil, 0, false, fmt.Errorf("port %s expects %s, ST declaration is %s", port.Signal, port.Type, declared)
		}
		typedOnly = typedOnly || (port.Type != "bool" && port.Type != "int" && port.Type != "float")
		ports[i] = resolvedPort{binding: port, direction: direction, wireKind: wire.kind, iecKind: kind}
		nameBytes += uint64(len(port.Signal))
	}
	if len(directions) != 0 || len(inputs)+len(outputs) != len(bindings) {
		return nil, 0, false, fmt.Errorf("Nautilus I/O does not match the configured port list")
	}
	if nameBytes > math.MaxUint32 {
		return nil, 0, false, fmt.Errorf("signal name buffer exceeds the ABI size limit")
	}
	return ports, uint32(nameBytes), typedOnly, nil
}

func runtimeSchedule(cfg config, actual []rt.TaskSchedule) ([]scheduledTask, error) {
	if len(actual) != 1+len(cfg.Tasks) {
		return nil, fmt.Errorf("Nautilus returned %d tasks, expected %d", len(actual), 1+len(cfg.Tasks))
	}
	tasks := make([]scheduledTask, len(actual))
	seen := make(map[string]struct{}, len(actual))
	for i, task := range actual {
		name, period := rt.MainTaskName, cfg.Period
		if i > 0 {
			name, period = cfg.Tasks[i-1].Name, cfg.Tasks[i-1].Period
			if name == "" {
				name = fmt.Sprintf("task%d", i)
			}
		}
		if _, duplicate := seen[task.Name]; duplicate {
			return nil, fmt.Errorf("duplicate Nautilus task name %q", task.Name)
		}
		seen[task.Name] = struct{}{}
		expected := time.Duration(uint64(period) * uint64(time.Second) / uint64(cfg.ClockHz))
		if task.Name != name || task.Interval != expected {
			return nil, fmt.Errorf("unexpected Nautilus task %d: %q every %s, expected %q every %s", i, task.Name, task.Interval, name, expected)
		}
		tasks[i] = scheduledTask{TaskSchedule: task, period: uint64(period)}
	}
	return tasks, nil
}

// All fallible ABI calls return 0 on success and write a nul-terminated diagnostic on error.
func finish(status *C.int32_t, dst *C.char, n C.uint32_t, err *error) {
	if r := recover(); r != nil {
		*err = fmt.Errorf("Go adapter panic: %v", r)
	}
	if *err == nil {
		return
	}
	*status = 1
	if dst != nil && n > 0 {
		buf := unsafe.Slice((*byte)(unsafe.Pointer(dst)), int(n))
		k := copy(buf[:len(buf)-1], (*err).Error())
		buf[k] = 0
	}
}

//export plc_version
func plc_version(dst *C.char, n C.uint32_t) C.uint32_t {
	if n == 40 && dst != nil {
		copy(unsafe.Slice((*byte)(unsafe.Pointer(dst)), 40), revision)
	}
	return 1
}

// plc_go_max_procs queries (limit == 0) or sets the process-wide Go CPU budget.
// The caller sets it before starting any parallel controller runs.
//
//export plc_go_max_procs
func plc_go_max_procs(limit C.uint32_t, actual *C.uint32_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	if actual == nil {
		err = fmt.Errorf("null Go CPU budget result")
		return
	}
	if uint32(limit) > uint32(runtime.NumCPU()) {
		err = fmt.Errorf("requested Go CPU budget %d exceeds the %d logical CPUs available to Nautilus", limit, runtime.NumCPU())
		return
	}
	if limit != 0 {
		runtime.GOMAXPROCS(int(limit))
	}
	*actual = C.uint32_t(runtime.GOMAXPROCS(0))
	return
}

//export plc_max_clock_hz
func plc_max_clock_hz() C.uint32_t { return 1_000_000_000 }

//export plc_create
func plc_create(src *C.char, n C.uint32_t, out *C.uint64_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	if out == nil || src == nil {
		err = fmt.Errorf("null create buffer")
		return
	}
	var cfg config
	err = json.Unmarshal(unsafe.Slice((*byte)(unsafe.Pointer(src)), int(n)), &cfg)
	if err != nil {
		return
	}
	var c *controller
	c, err = create(cfg)
	if err == nil {
		*out = C.uint64_t(cgo.NewHandle(c))
	}
	return
}

//export plc_prepare
func plc_prepare(src *C.char, n C.uint32_t, out *C.uint64_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	if out == nil || src == nil {
		err = fmt.Errorf("null prepare buffer")
		return
	}
	var cfg config
	err = json.Unmarshal(unsafe.Slice((*byte)(unsafe.Pointer(src)), int(n)), &cfg)
	if err == nil {
		*out = C.uint64_t(cgo.NewHandle(&preparedDefinition{cfg: cfg}))
	}
	return
}

//export plc_create_prepared
func plc_create_prepared(id C.uint64_t, out *C.uint64_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	if out == nil {
		err = fmt.Errorf("null create buffer")
		return
	}
	definition := cgo.Handle(id).Value().(*preparedDefinition)
	var controller *controller
	controller, err = createWithCompiler(definition.cfg, definition.newProgram)
	if err == nil {
		*out = C.uint64_t(cgo.NewHandle(controller))
	}
	return
}

//export plc_destroy
func plc_destroy(id C.uint64_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	cgo.Handle(id).Delete()
	return
}

//export plc_scan
func plc_scan(id C.uint64_t, tick C.uint64_t, data *C.double, count C.uint32_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	c := cgo.Handle(id).Value().(*controller)
	if int(count) != len(c.ports) || (count > 0 && data == nil) {
		err = fmt.Errorf("incorrect scan buffer")
		return
	}
	err = c.scan(uint64(tick), unsafe.Slice((*float64)(unsafe.Pointer(data)), int(count)))
	return
}

//export plc_scan_typed_v1
func plc_scan_typed_v1(id C.uint64_t, tick C.uint64_t, data *C.PlcSignalValueV1, count C.uint32_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	c := cgo.Handle(id).Value().(*controller)
	if int(count) != len(c.ports) || (count > 0 && data == nil) {
		err = fmt.Errorf("incorrect typed scan buffer")
		return
	}
	err = c.scanTyped(uint64(tick), unsafe.Slice(data, int(count)))
	return
}

// plc_get_schema_v1 reports both required sizes. If either buffer is short,
// neither buffer is written. Name offsets refer to bytes, without terminators.
//
//export plc_get_schema_v1
func plc_get_schema_v1(id C.uint64_t, dst *C.PlcSignalSpecV1, capacity C.uint32_t, names *C.char, nameCapacity C.uint32_t, used *C.uint32_t, namesUsed *C.uint32_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	if used == nil || namesUsed == nil || (dst == nil && capacity != 0) || (names == nil && nameCapacity != 0) {
		err = fmt.Errorf("null signal schema buffer")
		return
	}
	c := cgo.Handle(id).Value().(*controller)
	*used = C.uint32_t(len(c.ports))
	*namesUsed = C.uint32_t(c.nameBytes)
	if capacity < *used || nameCapacity < *namesUsed {
		return
	}
	records := unsafe.Slice(dst, int(*used))
	text := unsafe.Slice((*byte)(unsafe.Pointer(names)), int(*namesUsed))
	var offset uint32
	for i, port := range c.ports {
		length := uint32(len(port.Signal))
		copy(text[offset:offset+length], port.Signal)
		records[i] = C.PlcSignalSpecV1{
			signal_id: C.uint32_t(i), direction: C.uint32_t(port.direction),
			wire_kind: C.uint32_t(port.wireKind), iec_kind: C.uint32_t(port.iecKind),
			name_offset: C.uint32_t(offset), name_length: C.uint32_t(length),
		}
		offset += length
	}
	return
}

// plc_get_schedule_v1 returns the timebase and required record count. A short
// buffer is left untouched so callers can first query with no buffer.
//
//export plc_get_schedule_v1
func plc_get_schedule_v1(id C.uint64_t, dst *C.PlcTaskScheduleV1, capacity C.uint32_t, used *C.uint32_t, hz *C.uint32_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	if used == nil || hz == nil || (dst == nil && capacity != 0) {
		err = fmt.Errorf("null schedule buffer")
		return
	}
	c := cgo.Handle(id).Value().(*controller)
	*used = C.uint32_t(len(c.tasks))
	*hz = C.uint32_t(c.clockHz)
	if capacity < *used {
		return
	}
	records := unsafe.Slice(dst, len(c.tasks))
	for i, task := range c.tasks {
		records[i] = C.PlcTaskScheduleV1{
			task_id: C.uint32_t(i), period_ticks: C.uint32_t(task.period), interval_ns: C.uint64_t(task.Interval),
		}
	}
	return
}

type taskWatch struct {
	Name      string             `json:"name"`
	Tick      uint64             `json:"tick"`
	Variables []rt.WatchVariable `json:"variables"`
}

type controllerWatch struct {
	Tick  uint64      `json:"tick"`
	Tasks []taskWatch `json:"tasks"`
}

func (c *controller) inspect() (watch controllerWatch, err error) {
	c.Lock()
	defer c.Unlock()
	defer c.latchPanic(&err)
	if c.fault != nil {
		return watch, c.fault
	}
	watch = controllerWatch{Tick: c.tick}
	for _, task := range c.tasks {
		watch.Tasks = append(watch.Tasks, taskWatch{
			Name: task.Name, Tick: c.tick - c.tick%task.period,
			Variables: c.runtime.TaskProgram(task.Name).WatchLocals(),
		})
	}
	return watch, nil
}

// plc_inspect reports its byte count even when the caller's buffer is too
// small. In that case it leaves the data buffer untouched so callers can retry.
// This optional ABI v1 function is separate from the scan path.
//
//export plc_inspect
func plc_inspect(id C.uint64_t, dst *C.char, capacity C.uint32_t, used *C.uint32_t, msg *C.char, size C.uint32_t) (status C.int32_t) {
	var err error
	defer finish(&status, msg, size, &err)
	if used == nil || (dst == nil && capacity != 0) {
		err = fmt.Errorf("null inspection buffer")
		return
	}
	c := cgo.Handle(id).Value().(*controller)
	watch, err := c.inspect()
	if err != nil {
		return
	}
	data, err := json.Marshal(watch)
	if err != nil {
		return
	}
	if len(data) > 1024*1024 {
		err = fmt.Errorf("controller inspection exceeds 1 MiB")
		return
	}
	*used = C.uint32_t(len(data))
	if capacity >= *used {
		copy(unsafe.Slice((*byte)(unsafe.Pointer(dst)), len(data)), data)
	}
	return
}

// latchPanic is deferred while holding the instance mutex. A partially
// executed runtime must be discarded rather than scanned again.
func (c *controller) latchPanic(err *error) {
	if cause := recover(); cause != nil {
		c.fault = fmt.Errorf("Go adapter panic: %v", cause)
		*err = c.fault
	}
}

func (c *controller) scan(tick uint64, vals []float64) error {
	if c.typedOnly {
		return fmt.Errorf("controller requires the typed scan API")
	}
	return c.scanImage(tick, func(i int) (any, error) {
		return convert(vals[i], c.ports[i].Type)
	}, func(i int, output any) (uint64, error) {
		var v float64
		switch x := output.(type) {
		case bool:
			if x {
				v = 1
			}
		case int64:
			v = float64(x)
		case float64:
			v = x
		default:
			return 0, fmt.Errorf("bad runtime output (%T)", x)
		}
		_, err := convert(v, c.ports[i].Type)
		return math.Float64bits(v), err
	}, func(i int, bits uint64) {
		vals[i] = math.Float64frombits(bits)
	})
}

func (c *controller) scanTyped(tick uint64, vals []C.PlcSignalValueV1) error {
	return c.scanImage(tick, func(i int) (any, error) {
		v := vals[i]
		if uint32(v.kind) != c.ports[i].wireKind || v.reserved != 0 {
			return nil, fmt.Errorf("incorrect signal type or reserved field")
		}
		return typedInput(uint32(v.kind), uint64(v.bits))
	}, func(i int, output any) (uint64, error) {
		return typedOutput(c.ports[i].wireKind, output)
	}, func(i int, bits uint64) {
		vals[i] = C.PlcSignalValueV1{kind: C.uint32_t(c.ports[i].wireKind), bits: C.uint64_t(bits)}
	})
}

// scanElapsed rounds an absolute model tick down to nanoseconds. The clock
// frequency is validated at creation, so the subsecond product fits in uint64.
func scanElapsed(tick, hz uint64) (time.Duration, bool) {
	const nanosPerSecond = uint64(time.Second)
	const maxNanos = uint64(math.MaxInt64)
	seconds := tick / hz
	nanos := (tick % hz) * nanosPerSecond / hz
	if seconds > maxNanos/nanosPerSecond ||
		(seconds == maxNanos/nanosPerSecond && nanos > maxNanos%nanosPerSecond) {
		return 0, false
	}
	return time.Duration(seconds*nanosPerSecond + nanos), true
}

func (c *controller) scanImage(tick uint64, read func(int) (any, error), encode func(int, any) (uint64, error), publish func(int, uint64)) (err error) {
	c.Lock()
	defer c.Unlock()
	defer c.latchPanic(&err)
	if c.fault != nil {
		return c.fault
	}
	nextStep := uint64(math.MaxUint64)
	for _, task := range c.tasks {
		nextStep = min(nextStep, task.period-c.tick%task.period)
	}
	if tick <= c.tick || tick-c.tick != nextStep {
		return fmt.Errorf("invalid scan boundary %d", tick)
	}
	elapsed, ok := scanElapsed(tick, c.clockHz)
	if !ok {
		return fmt.Errorf("invalid scan boundary %d: elapsed time exceeds the Nautilus clock range", tick)
	}
	for i, slot := range c.inputSlots {
		c.inputs[i], err = read(slot)
		if err != nil {
			return fmt.Errorf("input %s: %w", c.ports[slot].Signal, err)
		}
	}
	// Deliver the input snapshot once before any task at this boundary.
	mainDue := tick%c.tasks[0].period == 0
	if err := c.portImage.PublishInputs(c.inputs, mainDue); err != nil {
		return err
	}
	// Run in Runtime.Schedule order at the same absolute timestamp.
	c.clock.Set(acceptance.Epoch.Add(elapsed))
	if mainDue {
		c.runtime.Scan()
	}
	for _, task := range c.tasks[1:] {
		if tick%task.period == 0 {
			if err := c.runtime.ScanTask(task.Name); err != nil {
				return err
			}
		}
	}
	c.tick = tick
	if faults, why := c.runtime.FactoryLogicErrors(); faults != 0 {
		err = fmt.Errorf("IEC program: %s", why)
		return
	}

	if err := c.portImage.SampleOutputs(c.sampled); err != nil {
		return err
	}
	for i, slot := range c.outputSlots {
		c.outputs[i], err = encode(slot, c.sampled[i])
		if err != nil {
			return fmt.Errorf("output %s: %w", c.ports[slot].Signal, err)
		}
	}
	// Publish the complete output image after every value has been validated.
	// On failure the caller still has the buffer it supplied.
	for i, slot := range c.outputSlots {
		publish(slot, c.outputs[i])
	}
	return
}
func main() {}
