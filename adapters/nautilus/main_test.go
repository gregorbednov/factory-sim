package main

import (
	"encoding/json"
	"fmt"
	"math"
	"os"
	"runtime"
	"runtime/cgo"
	"strings"
	"sync"
	"testing"
	"time"
	"weak"

	"github.com/joyautomation/nautilus/acceptance"
	nio "github.com/joyautomation/nautilus/io"
	rt "github.com/joyautomation/nautilus/runtime"
)

func TestParallelTimers(t *testing.T) {
	cfg := config{Period: 3, Program: `PROGRAM Main
VAR_EXTERNAL X : BOOL; Y : BOOL; END_VAR
VAR D : TON; END_VAR
D(IN:=X, PT:=T#10s); Y:=D.Q;
END_PROGRAM`, Bindings: []binding{{"X", "sensor", "bool"}, {"Y", "actuator", "bool"}}}
	var workers sync.WaitGroup
	for offset := range 8 {
		workers.Go(func() {
			for range 13 {
				plc, err := create(cfg)
				if err != nil {
					t.Error(err)
					return
				}
				image := make([]float64, 2)
				for scan := 1; scan <= 402+offset; scan++ {
					if scan > offset {
						image[0] = 1
					}
					if err = plc.scan(uint64(scan*3), image); err != nil {
						t.Error(err)
						return
					}
					if (image[1] == 1) != (scan >= 401+offset) {
						t.Errorf("unexpected TON at scan %d", scan)
						return
					}
				}
			}
		})
	}
	workers.Wait()
}

func TestSecondaryTaskBetweenMainScans(t *testing.T) {
	cfg := config{Period: 6, Program: "PROGRAM Main\nEND_PROGRAM",
		Tasks:    []task{{Name: "fast", Period: 3, Program: "PROGRAM Fast\nVAR_EXTERNAL X,Y : BOOL; END_VAR\nY:=X;\nEND_PROGRAM"}},
		Bindings: []binding{{"X", "sensor", "bool"}, {"Y", "actuator", "bool"}}}
	plc, err := create(cfg)
	if err != nil {
		t.Fatal(err)
	}
	for i := 1; i <= 10; i++ {
		image := []float64{float64(i % 2), 0}
		if err := plc.scan(uint64(3*i), image); err != nil {
			t.Fatal(err)
		}
		if image[1] != image[0] {
			t.Fatalf("secondary output at tick %d is %v", 3*i, image)
		}
	}
}

// Sample live heap after GC, including repeated handle allocation and deletion.
// go test -v -run TestLifecycleHeap prints the series in bytes.
func TestLifecycleHeap(t *testing.T) {
	cfg := config{Period: 3, Program: "PROGRAM Main\nEND_PROGRAM"}
	for batch := range 6 {
		for range 100 {
			plc, err := create(cfg)
			if err != nil {
				t.Fatal(err)
			}
			handle := cgo.NewHandle(plc)
			if err := plc.scan(3, nil); err != nil {
				t.Fatal(err)
			}
			handle.Delete()
		}
		runtime.GC()
		var stats runtime.MemStats
		runtime.ReadMemStats(&stats)
		t.Logf("instances=%d heap_alloc=%d heap_objects=%d", (batch+1)*100, stats.HeapAlloc, stats.HeapObjects)
	}
}

func TestInitialFrame(t *testing.T) {
	cfg := config{Period: 3, Program: "PROGRAM Main\nVAR N : DINT; END_VAR\nVAR_EXTERNAL OutMain : DINT; END_VAR\nN := N + 1; OutMain := N; END_PROGRAM",
		Tasks:    []task{{Name: "slow", Period: 6, Program: "PROGRAM Other\nVAR N : DINT; END_VAR\nVAR_EXTERNAL OutSlow : DINT; END_VAR\nOutSlow := N; END_PROGRAM"}},
		Bindings: []binding{{"OutMain", "actuator", "int"}, {"OutSlow", "actuator", "int"}},
		Initial:  map[string]json.RawMessage{"main::N": json.RawMessage("41"), "slow::N": json.RawMessage("7")}}
	for range 2 {
		plc, err := create(cfg)
		if err != nil {
			t.Fatal(err)
		}
		image := make([]float64, 2)
		if err = plc.scan(3, image); err != nil || image[0] != 42 {
			t.Fatalf("first scan %v: %v", image, err)
		}
		if err = plc.scan(6, image); err != nil || image[0] != 43 || image[1] != 7 {
			t.Fatalf("second scan %v: %v", image, err)
		}
	}
	cfg.Initial["main::Typo"] = json.RawMessage("1")
	if _, err := create(cfg); err == nil {
		t.Fatal("accepted unknown local")
	}
}

func TestMillisecondClock(t *testing.T) {
	cfg := config{ClockHz: 1000, Period: 10, Program: `PROGRAM Main
VAR_EXTERNAL Ready, Permit : BOOL; END_VAR
VAR Delay : TON; END_VAR
Delay(IN:=Ready, PT:=T#20ms); Permit:=Delay.Q;
END_PROGRAM`, Bindings: []binding{{"Ready", "sensor", "bool"}, {"Permit", "actuator", "bool"}}}
	c, err := create(cfg)
	if err != nil {
		t.Fatal(err)
	}
	for tick := uint64(10); tick <= 40; tick += 10 {
		image := []float64{1, 0}
		if err := c.scan(tick, image); err != nil {
			t.Fatal(err)
		}
		if c.clock.Elapsed() != time.Duration(tick)*time.Millisecond || (image[1] == 1) != (tick >= 30) {
			t.Fatalf("tick %d: elapsed %s, permit %v", tick, c.clock.Elapsed(), image[1])
		}
	}
}

func TestFractionalNanosecondGrid(t *testing.T) {
	cfg := config{Period: 1, Program: "PROGRAM Main\nVAR_EXTERNAL A : DINT; END_VAR\nA := A+1; END_PROGRAM",
		Tasks:    []task{{Name: "other", Period: 2, Program: "PROGRAM Other\nVAR_EXTERNAL B : DINT; END_VAR\nB := B+1; END_PROGRAM"}},
		Bindings: []binding{{"A", "actuator", "int"}, {"B", "actuator", "int"}}}
	c, err := create(cfg)
	if err != nil {
		t.Fatal(err)
	}
	image := make([]float64, 2)
	for tick := uint64(1); tick <= 1200; tick++ {
		if err := c.scan(tick, image); err != nil {
			t.Fatal(err)
		}
		if c.clock.Elapsed() != time.Duration(tick)*time.Second/120 || image[0] != float64(tick) || image[1] != float64(tick/2) {
			t.Fatalf("tick %d: %s, %v", tick, c.clock.Elapsed(), image)
		}
	}
}

const benchmarkTank = `PROGRAM Main
VAR_EXTERNAL Level, Heat : REAL; END_VAR
VAR Delay : TON; END_VAR
Delay(IN := Level > 50.0, PT := T#50ms);
IF Delay.Q THEN Heat := 35.0; ELSE Heat := 0.0; END_IF;
END_PROGRAM`

func BenchmarkTankCompileST(b *testing.B) {
	for b.Loop() {
		if _, err := rt.Compile(benchmarkTank); err != nil {
			b.Fatal(err)
		}
	}
}

func BenchmarkTankCreateBridge(b *testing.B) {
	cfg := config{ClockHz: 120, Period: 3, Program: benchmarkTank,
		Bindings: []binding{{"Level", "sensor", "float"}, {"Heat", "actuator", "float"}}}
	var before, after runtime.MemStats
	runtime.ReadMemStats(&before)
	for b.Loop() {
		if _, err := create(cfg); err != nil {
			b.Fatal(err)
		}
	}
	runtime.ReadMemStats(&after)
	b.ReportMetric(float64(after.PauseTotalNs-before.PauseTotalNs)/float64(b.N), "gc-pause-ns/op")
}

func BenchmarkTankScanRuntime(b *testing.B) {
	clock := acceptance.NewClock()
	driver := nio.NewMemory()
	program, err := rt.New(rt.Options{Scan: 25 * time.Millisecond, Clock: clock, Driver: driver,
		Program: benchmarkTank, Inputs: []string{"Level"}, Outputs: []string{"Heat"},
		Seed: nio.Values{"Level": float64(0), "Heat": float64(0)}})
	if err != nil {
		b.Fatal(err)
	}
	scheduler := acceptance.NewScheduler(program, clock)
	input := nio.Values{"Level": float64(75)}
	if err := driver.WriteOutputs(input); err != nil {
		b.Fatal(err)
	}
	for range 3 {
		scheduler.Advance(25 * time.Millisecond)
	}
	for b.Loop() {
		if err := driver.WriteOutputs(input); err != nil {
			b.Fatal(err)
		}
		scheduler.Advance(25 * time.Millisecond)
		if faults, why := scheduler.LogicErrors(); faults != 0 {
			b.Fatal(why)
		}
		program.Tags().ReadPath("Heat")
	}
	output, _ := program.Tags().ReadPath("Heat")
	if output != float64(35) {
		b.Fatalf("expected Heat = 35 after virtual delay, got %v", output)
	}
}

func BenchmarkTankScanBridge(b *testing.B) {
	cfg := config{ClockHz: 120, Period: 3, Program: benchmarkTank,
		Bindings: []binding{{"Level", "sensor", "float"}, {"Heat", "actuator", "float"}}}
	plc, err := create(cfg)
	if err != nil {
		b.Fatal(err)
	}
	image := []float64{75, 0}
	var tick uint64
	for range 3 {
		tick += 3
		if err := plc.scan(tick, image); err != nil {
			b.Fatal(err)
		}
	}
	for b.Loop() {
		tick += 3
		if err := plc.scan(tick, image); err != nil {
			b.Fatal(err)
		}
	}
	if image[1] != 35 {
		b.Fatalf("expected Heat = 35 after virtual delay, got %v", image[1])
	}
}

func TestPreparedRuntimeHasPrivateCompositeAndTaskState(t *testing.T) {
	definition := &preparedDefinition{cfg: config{
		ClockHz: 120,
		Period:  3,
		Libraries: []string{`TYPE CellState : STRUCT Count : DINT := 10; END_STRUCT; END_TYPE
FUNCTION NextCount : DINT
VAR_INPUT Current : DINT; END_VAR
NextCount := Current+1;
END_FUNCTION`},
		Program: `PROGRAM Main
VAR_EXTERNAL Gate, Ready : BOOL; Total : DINT; END_VAR
VAR Data : ARRAY[1..2] OF CellState; Timer : TON; END_VAR
IF Gate THEN Data[1].Count := NextCount(Data[1].Count); END_IF;
Timer(IN := Gate, PT := T#50ms);
Ready := Timer.Q;
Total := Data[1].Count;
END_PROGRAM`,
		Tasks: []task{{Name: "aux", Period: 6, Program: `PROGRAM Aux
VAR_EXTERNAL AuxCount : DINT; END_VAR
VAR Count : DINT := 9; END_VAR
Count := Count+1;
AuxCount := Count;
END_PROGRAM`}},
		Bindings: []binding{{"Gate", "sensor", "bool"}, {"Ready", "actuator", "bool"},
			{"Total", "actuator", "int"}, {"AuxCount", "actuator", "int"}},
	}}
	for i := range 96 {
		t.Run(fmt.Sprint(i), func(t *testing.T) {
			t.Parallel()
			c, err := createWithCompiler(definition.cfg, definition.newProgram)
			if err != nil {
				t.Fatal(err)
			}
			image := make([]float64, 4)
			start := uint64(i%4 + 1)
			for step := uint64(1); step <= 9; step++ {
				if step >= start {
					image[0] = 1
				}
				if err := c.scan(step*3, image); err != nil {
					t.Fatal(err)
				}
				count := 10
				if step >= start {
					count += int(step - start + 1)
				}
				auxCount := 0
				if step >= 2 {
					auxCount = 9 + int(step/2)
				}
				if (image[1] == 1) != (step >= start+2) || image[2] != float64(count) || image[3] != float64(auxCount) {
					t.Fatalf("step %d: got %v, want timer=%t count=%d aux=%d", step, image, step >= start+2, count, auxCount)
				}
			}
		})
	}
	t.Cleanup(func() {
		count := 0
		definition.programs.Range(func(_, _ any) bool { count++; return true })
		if count != 2 {
			t.Errorf("got %d cached programs, want main and aux", count)
		}
	})
}

func BenchmarkTankCreatePreparedBridge(b *testing.B) {
	definition := &preparedDefinition{cfg: config{ClockHz: 120, Period: 3, Program: benchmarkTank,
		Bindings: []binding{{"Level", "sensor", "float"}, {"Heat", "actuator", "float"}}}}
	if _, err := createWithCompiler(definition.cfg, definition.newProgram); err != nil {
		b.Fatal(err)
	}
	var before, after runtime.MemStats
	runtime.ReadMemStats(&before)
	for b.Loop() {
		if _, err := createWithCompiler(definition.cfg, definition.newProgram); err != nil {
			b.Fatal(err)
		}
	}
	runtime.ReadMemStats(&after)
	b.ReportMetric(float64(after.PauseTotalNs-before.PauseTotalNs)/float64(b.N), "gc-pause-ns/op")
}

func TestBoundPortImageRejectsPartialInputDelivery(t *testing.T) {
	c, err := create(config{
		Period:   3,
		Program:  "PROGRAM Main VAR_EXTERNAL A, B : DINT; END_VAR END_PROGRAM",
		Bindings: []binding{{"A", "sensor", "int"}, {"B", "sensor", "int"}},
	})
	if err != nil {
		t.Fatal(err)
	}
	if err := c.portImage.PublishInputs([]any{int64(7), false}, true); err == nil {
		t.Fatal("accepted a wrong type in the input batch")
	}
	a, ok := c.runtime.Tags().ReadPath("A")
	if !ok || a != int64(0) {
		t.Fatalf("published part of an invalid batch: A=%v", a)
	}
	if err := c.portImage.PublishInputs([]any{int64(7), int64(9)}, true); err != nil {
		t.Fatal(err)
	}
	a, _ = c.runtime.Tags().ReadPath("A")
	b, _ := c.runtime.Tags().ReadPath("B")
	if a != int64(7) || b != int64(9) {
		t.Fatalf("valid batch did not arrive: A=%v B=%v", a, b)
	}
}

func TestRuntimeScheduleRejectsMismatchedTasks(t *testing.T) {
	cfg := config{ClockHz: 120, Period: 6, Tasks: []task{
		{Name: "fast", Period: 2},
		{Name: "slow", Period: 3},
	}}
	expected := []rt.TaskSchedule{
		{Name: rt.MainTaskName, Interval: 50 * time.Millisecond},
		{Name: "fast", Interval: 16_666_666 * time.Nanosecond},
		{Name: "slow", Interval: 25 * time.Millisecond},
	}
	if _, err := runtimeSchedule(cfg, expected); err != nil {
		t.Fatal(err)
	}
	cfg.Tasks[0].Name = ""
	defaultName := append([]rt.TaskSchedule(nil), expected...)
	defaultName[1].Name = "task1"
	if _, err := runtimeSchedule(cfg, defaultName); err != nil {
		t.Fatal(err)
	}
	cfg.Tasks[0].Name = "fast"
	for name, actual := range map[string][]rt.TaskSchedule{
		"missing": expected[:2],
		"order":   {expected[0], expected[2], expected[1]},
		"period":  {expected[0], {Name: "fast", Interval: 16_666_667 * time.Nanosecond}, expected[2]},
	} {
		if _, err := runtimeSchedule(cfg, actual); err == nil {
			t.Errorf("accepted mismatched %s", name)
		}
	}
}

func TestScanElapsedAtDurationBoundary(t *testing.T) {
	for _, test := range []struct {
		tick, hz uint64
		want     time.Duration
		ok       bool
	}{
		{1, 120, 8_333_333, true},
		{2, 120, 16_666_666, true},
		{3, 120, 25_000_000, true},
		{math.MaxInt64, 1_000_000_000, math.MaxInt64, true},
		{math.MaxInt64 + 1, 1_000_000_000, 0, false},
		{math.MaxUint64, 1, 0, false},
	} {
		got, ok := scanElapsed(test.tick, test.hz)
		if got != test.want || ok != test.ok {
			t.Errorf("tick %d at %d Hz: got (%v, %t), want (%v, %t)", test.tick, test.hz, got, ok, test.want, test.ok)
		}
	}
}

func TestEmbeddedLogicErrorsMatchAcceptanceDiagnostics(t *testing.T) {
	for _, clockHz := range []uint32{120, 1000} {
		c, err := create(config{
			ClockHz: clockHz, Period: 2,
			Program: "PROGRAM Main VAR_EXTERNAL Output : DINT; END_VAR Output := MUX(3, 1, 2); END_PROGRAM",
			Tasks: []task{{
				Name: "aux", Period: 1,
				Program: "PROGRAM Aux VAR_EXTERNAL Output : DINT; END_VAR Output := MUX(4, 1, 2); END_PROGRAM",
			}},
			Bindings: []binding{{"Output", "actuator", "int"}},
		})
		if err != nil {
			t.Fatal(err)
		}
		if faults, message := c.runtime.FactoryLogicErrors(); faults != 0 || message != "" {
			t.Fatalf("%d Hz: unexpected diagnostics before the first scan: %d, %q", clockHz, faults, message)
		}
		oracle := acceptance.NewScheduler(c.runtime, c.clock)
		image := []float64{77}
		for i, count := range []uint64{1, 3, 4} {
			err := c.scan(uint64(i+1), image)
			wantCount, wantMessage := oracle.LogicErrors()
			gotCount, gotMessage := c.runtime.FactoryLogicErrors()
			if wantCount != count || gotCount != wantCount || gotMessage != wantMessage {
				t.Fatalf("%d Hz, tick %d: diagnostics got %d, %q; want %d, %q",
					clockHz, i+1, gotCount, gotMessage, wantCount, wantMessage)
			}
			if err == nil || err.Error() != "IEC program: "+wantMessage || image[0] != 77 {
				t.Fatalf("%d Hz, tick %d: output %v, error %v", clockHz, i+1, image, err)
			}
		}
	}
}

func TestPanickingScanPermanentlyFaultsOnlyItsInstance(t *testing.T) {
	definition := &preparedDefinition{cfg: config{
		Period:   3,
		Program:  "PROGRAM Main VAR_EXTERNAL Result : DINT; END_VAR Result := Result+1; END_PROGRAM",
		Bindings: []binding{{"Result", "actuator", "int"}},
	}}
	instance, err := createWithCompiler(definition.cfg, definition.newProgram)
	if err != nil {
		t.Fatal(err)
	}
	clock := instance.clock
	instance.clock = nil // Force a panic after the scan has entered the runtime path.
	image := []float64{77}
	failure := instance.scan(3, image)
	if failure == nil || !strings.Contains(failure.Error(), "Go adapter panic:") || image[0] != 77 {
		t.Fatalf("panic: image %v, error %v", image, failure)
	}
	instance.clock = clock
	if err := instance.scan(3, image); err != failure || image[0] != 77 {
		t.Fatalf("retry after panic: image %v, error %v", image, err)
	}
	if _, err := instance.inspect(); err != failure {
		t.Fatalf("inspection after panic: %v", err)
	}
	cold, err := createWithCompiler(definition.cfg, definition.newProgram)
	if err != nil {
		t.Fatal(err)
	}
	if err := cold.scan(3, image); err != nil || image[0] != 1 {
		t.Fatalf("fresh instance: image %v, error %v", image, err)
	}
}

type releasedPLC struct {
	controller weak.Pointer[controller]
	runtime    weak.Pointer[rt.Runtime]
}

func heapReplica(handles []cgo.Handle, released []releasedPLC, index int) error {
	instances := make([]cgo.Handle, 0, len(handles))
	defer func() {
		for _, handle := range instances {
			handle.Delete()
		}
	}()

	for ordinal, handle := range handles {
		definition := handle.Value().(*preparedDefinition)
		plc, err := createWithCompiler(definition.cfg, definition.newProgram)
		if err != nil {
			return err
		}
		instances = append(instances, cgo.NewHandle(plc))
		released[ordinal] = releasedPLC{weak.Make(plc), weak.Make(plc.runtime)}
	}
	for tick := uint64(3); tick <= 24; tick += 3 {
		for ordinal, handle := range instances {
			high := (index+ordinal)%2 == 0
			image := [2]float64{25, 0}
			if high {
				image[0] = 75
			}
			if err := handle.Value().(*controller).scan(tick, image[:]); err != nil {
				return fmt.Errorf("replication %d, PLC %d at tick %d: %w", index, ordinal, tick, err)
			}
			want := 0.0
			if high && tick >= 9 {
				want = 35
			}
			if image[1] != want {
				return fmt.Errorf("replication %d, PLC %d at tick %d: output %g, want %g", index, ordinal, tick, image[1], want)
			}
		}
	}
	return nil
}

func preparedHeapBatch(replications, controllers, workers int) ([]releasedPLC, []weak.Pointer[preparedDefinition], []weak.Pointer[rt.PreparedPLC], error) {
	cfg := config{ClockHz: 120, Period: 3, Program: benchmarkTank,
		Bindings: []binding{{"Level", "sensor", "float"}, {"Heat", "actuator", "float"}}}
	handles := make([]cgo.Handle, 0, controllers)
	defer func() {
		for _, handle := range handles {
			handle.Delete()
		}
	}()
	definitions := make([]weak.Pointer[preparedDefinition], 0, controllers)
	for range controllers {
		def := &preparedDefinition{cfg: cfg}
		handles = append(handles, cgo.NewHandle(def))
		definitions = append(definitions, weak.Make(def))
	}

	released := make([]releasedPLC, replications*controllers)
	workerErrors := make([]error, workers)
	var group sync.WaitGroup
	for worker := range workers {
		group.Go(func() {
			for replica := worker; replica < replications; replica += workers {
				if err := heapReplica(handles, released[replica*controllers:(replica+1)*controllers], replica); err != nil {
					workerErrors[worker] = err
					return
				}
			}
		})
	}
	group.Wait()
	for _, err := range workerErrors {
		if err != nil {
			return nil, nil, nil, err
		}
	}

	programs := make([]weak.Pointer[rt.PreparedPLC], 0, controllers)
	for _, handle := range handles {
		definition := handle.Value().(*preparedDefinition)
		definition.programs.Range(func(_, entry any) bool {
			program, _ := entry.(func() (*rt.PreparedPLC, error))()
			programs = append(programs, weak.Make(program))
			return true
		})
	}
	return released, definitions, programs, nil
}

func verifyHeapBatch(t *testing.T, replications, controllers, workers int) {
	t.Helper()
	instances, definitions, programs, err := preparedHeapBatch(replications, controllers, workers)
	if err != nil {
		t.Fatal(err)
	}
	if len(programs) != controllers || len(definitions) != controllers {
		t.Fatalf("tracked %d definitions and %d programs, want %d each", len(definitions), len(programs), controllers)
	}

	runtime.GC()
	for index, instance := range instances {
		if instance.controller.Value() != nil || instance.runtime.Value() != nil {
			t.Fatalf("released instance %d still reachable", index)
		}
	}
	for index, definition := range definitions {
		if definition.Value() != nil || programs[index].Value() != nil {
			t.Fatalf("released definition or compiled program %d still reachable", index)
		}
	}
}

func TestPreparedLifecycleHeap(t *testing.T) {
	batches, replications, controllers, workers := 2, 12, 12, 4
	if os.Getenv("FACTORY_NAUTILUS_HEAP_STUDY") == "1" {
		batches, replications, controllers, workers = 6, 100, 100, 8
	}
	for series := 1; series <= batches; series++ {
		verifyHeapBatch(t, replications, controllers, workers)
		runtime.GC()
		var stats runtime.MemStats
		runtime.ReadMemStats(&stats)
		t.Logf("series=%d replications=%d controllers=%d workers=%d heap_alloc=%d heap_objects=%d",
			series, replications, controllers, workers, stats.HeapAlloc, stats.HeapObjects)
	}
}
