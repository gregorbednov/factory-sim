// Factory-Sim in-process adapter. All buffers are borrowed for one call.
package main

/*
#include <stdint.h>
*/
import "C"
import (
	"encoding/json"
	"fmt"
	"math"
	"runtime/cgo"
	"strings"
	"sync"
	"time"
	"unsafe"

	"github.com/joyautomation/nautilus/acceptance"
	nio "github.com/joyautomation/nautilus/io"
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
type controller struct {
	runtime *rt.Runtime
	periods []uint64
	sync.Mutex
	scheduler  *acceptance.Scheduler
	clock      *acceptance.VirtualClock
	taskNames  []string
	fractional bool
	driver     *nio.Memory
	ports      []binding
	period     uint64
	clockHz    uint64
	tick       uint64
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
func create(cfg config) (*controller, error) {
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
	driver := nio.NewMemory()
	opts := rt.Options{Scan: time.Duration(ns / hz), Driver: driver, Program: cfg.Program, Libraries: cfg.Libraries, Seed: nio.Values{}}
	periods := []uint64{uint64(cfg.Period)}
	var names []string
	fractional := ns%hz != 0
	for _, t := range cfg.Tasks {
		ns := int64(t.Period) * 1000000000
		if ns == 0 {
			return nil, fmt.Errorf("task %s period must be positive", t.Name)
		}
		fractional = fractional || ns%hz != 0
		names = append(names, t.Name)
		opts.Tasks = append(opts.Tasks, rt.Task{Name: t.Name, Program: t.Program, Scan: time.Duration(ns / hz), Libraries: cfg.Libraries})
		periods = append(periods, uint64(t.Period))
	}
	for _, p := range cfg.Bindings {
		if p.Direction == "sensor" {
			opts.Inputs = append(opts.Inputs, p.Signal)
		} else if p.Direction == "actuator" {
			opts.Outputs = append(opts.Outputs, p.Signal)
		} else {
			return nil, fmt.Errorf("invalid direction")
		}
		zero, err := convert(0, p.Type)
		if err != nil {
			return nil, err
		}
		opts.Seed[p.Signal] = zero
	}
	for key, raw := range cfg.Initial {
		var value any
		if err := json.Unmarshal(raw, &value); err != nil {
			return nil, err
		}
		if !strings.Contains(key, "::") {
			opts.Seed[key] = value
		}
	}
	clock := acceptance.NewClock()
	opts.Clock = clock
	runtime, err := rt.New(opts)
	if err != nil {
		return nil, err
	}
	types := runtime.TagTypes()
	for key, raw := range cfg.Initial {

		var value any
		if err := json.Unmarshal(raw, &value); err != nil {
			return nil, err
		}
		if task, name, local := strings.Cut(key, "::"); local {
			prog := runtime.TaskProgram(task)
			if task == "" || prog == nil {
				return nil, fmt.Errorf("unknown initial variable task %q", task)
			}
			if err := prog.InitializeLocal(name, value); err != nil {
				return nil, fmt.Errorf("initial %s: %w", key, err)
			}
			continue
		}
		kind := types[key].String()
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
	for _, p := range cfg.Bindings {
		kind := types[p.Signal].String()
		valid := (p.Type == "int" && kind == "DINT") || (p.Type == "bool" && kind == "BOOL") || (p.Type == "float" && (kind == "REAL" || kind == "LREAL"))
		if !valid {
			return nil, fmt.Errorf("port %s expects %s, ST declaration is %s", p.Signal, p.Type, kind)
		}
	}
	return &controller{runtime: runtime, clockHz: uint64(hz), periods: periods, driver: driver, scheduler: acceptance.NewScheduler(runtime, clock), clock: clock, fractional: fractional, taskNames: names, ports: cfg.Bindings, period: uint64(cfg.Period)}, nil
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

func (c *controller) scan(tick uint64, vals []float64) (err error) {
	c.Lock()
	defer c.Unlock()
	next := uint64(math.MaxUint64)
	for _, period := range c.periods {
		next = min(next, c.tick+(period-c.tick%period))
	}
	if tick != next || tick/c.clockHz > math.MaxInt64/1000000000-1 {
		return fmt.Errorf("invalid scan boundary %d", tick)
	}
	inputs := nio.Values{}
	for i, p := range c.ports {
		if p.Direction == "sensor" {
			inputs[p.Signal], err = convert(float64(vals[i]), p.Type)
			if err != nil {
				return
			}
		}
	}
	err = c.driver.WriteOutputs(inputs)
	if err != nil {
		return
	}
	if tick%c.period != 0 {
		// Only the main runtime task invokes the driver. Secondary-only
		// boundaries still sample the current input image before ScanTask.
		for _, p := range c.ports {
			if p.Direction == "sensor" {
				c.runtime.Tags().Set(p.Signal, inputs[p.Signal])
			}
		}
	}
	if c.fractional {
		// Project a fractional tick duration onto the clock at each absolute boundary.
		elapsed := time.Duration(tick/c.clockHz)*time.Second + time.Duration(tick%c.clockHz)*time.Second/time.Duration(c.clockHz)
		c.clock.Set(acceptance.Epoch.Add(elapsed))
		if tick%c.period == 0 {
			c.runtime.Scan()
		}
		for i, name := range c.taskNames {
			if tick%c.periods[i+1] == 0 {
				if err := c.runtime.ScanTask(name); err != nil {
					return err
				}
			}
		}
	} else {
		c.scheduler.Advance(time.Duration((tick - c.tick) * 1000000000 / c.clockHz))
	}
	c.tick = uint64(tick)
	if faults, why := c.scheduler.LogicErrors(); faults != 0 {
		err = fmt.Errorf("IEC program: %s", why)
		return
	}

	for i, p := range c.ports {
		if p.Direction == "actuator" {
			var v float64
			output, _ := c.runtime.Tags().ReadPath(p.Signal)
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
				err = fmt.Errorf("bad runtime output %s (%T)", p.Signal, x)
				return
			}
			if _, err = convert(v, p.Type); err != nil {
				return
			}
			vals[i] = v
		}
	}
	return
}
func main() {}
