package main

import (
	"encoding/json"
	"runtime"
	"runtime/cgo"
	"sync"
	"testing"
	"time"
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
