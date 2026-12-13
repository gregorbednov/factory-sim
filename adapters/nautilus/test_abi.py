"""Usage: python3 test_abi.py path/to/library (also supports go build -race)."""
import ctypes as c
import json
import math
import struct
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path

lib = c.CDLL(sys.argv[1])
u32, u64, char = c.c_uint32, c.c_uint64, c.c_char_p
lib.plc_version.argtypes = [char, u32]
lib.plc_create.argtypes = [char, u32, c.POINTER(u64), char, u32]
lib.plc_scan.argtypes = [u64, u64, c.POINTER(c.c_double), u32, char, u32]
lib.plc_destroy.argtypes = [u64, char, u32]
revision = c.create_string_buffer(40)
assert lib.plc_version(revision, 40) == 1
assert revision.raw.decode() == Path(__file__).with_name("REVISION").read_text().strip()
cfg = {
    "period_ticks": 3,
    "program": """PROGRAM Main
VAR_EXTERNAL X : BOOL; Y : BOOL; END_VAR
VAR Delay : TON; END_VAR
Delay(IN := X, PT := T#10s);
Y := Delay.Q;
END_PROGRAM""",
    "bindings": [
        {"signal": "X", "direction": "sensor", "value_type": "bool"},
        {"signal": "Y", "direction": "actuator", "value_type": "bool"},
    ],
}
src = json.dumps(cfg).encode()

def exercise(index):
    error = c.create_string_buffer(1024)
    handle = u64()
    assert lib.plc_create(src, len(src), c.byref(handle), error, 1024) == 0, error.value
    try:
        delay = index % 7
        image = (c.c_double * 2)()
        for scan in range(1, 403 + delay):
            image[0] = int(scan > delay)
            assert lib.plc_scan(handle, 3 * scan, image, 2, error, 1024) == 0, error.value
            assert image[1] == int(scan >= 401 + delay)
        assert lib.plc_scan(handle, 1, image, 2, error, 1024) != 0
    finally:
        assert lib.plc_destroy(handle, error, 1024) == 0
    assert lib.plc_destroy(handle, error, 1024) != 0

with ThreadPoolExecutor(max_workers=8) as pool:
    list(pool.map(exercise, range(100)))
print("Passed 100 independent TON lifecycles across 8 workers")


def verify_timer_boundaries(clock_hz, period_ticks, preset_ms):
    timer_cfg = {
        "clock_hz": clock_hz,
        "period_ticks": period_ticks,
        "program": f"""PROGRAM Main
VAR_EXTERNAL X, OnDelay, OffDelay, Pulse : BOOL; END_VAR
VAR OnTimer : TON; OffTimer : TOF; PulseTimer : TP; END_VAR
OnTimer(IN := X, PT := T#{preset_ms}ms);
OffTimer(IN := X, PT := T#{preset_ms}ms);
PulseTimer(IN := X, PT := T#{preset_ms}ms);
OnDelay := OnTimer.Q;
OffDelay := OffTimer.Q;
Pulse := PulseTimer.Q;
END_PROGRAM""",
        "bindings": [{"signal": "X", "direction": "sensor", "value_type": "bool"}] + [
            {"signal": name, "direction": "actuator", "value_type": "bool"}
            for name in ("OnDelay", "OffDelay", "Pulse")
        ],
    }
    assert period_ticks * 2000 == preset_ms * clock_hz
    # Record Q before and at PT, including a falling input during the pulse.
    trace = [
        (0, 0, 0, 0),
        (1, 0, 1, 1),
        (1, 0, 1, 1),
        (1, 1, 1, 0),
        (1, 1, 1, 0),
        (0, 0, 1, 0),
        (0, 0, 1, 0),
        (0, 0, 0, 0),
        (1, 0, 1, 1),
        (0, 0, 1, 1),
        (0, 0, 1, 0),
        (0, 0, 0, 0),
    ]
    source = json.dumps(timer_cfg).encode()
    error = c.create_string_buffer(1024)
    handle = u64()
    assert lib.plc_create(source, len(source), c.byref(handle), error, len(error)) == 0, error.value
    try:
        image = (c.c_double * 4)()
        for scan, (value, *expected) in enumerate(trace, start=1):
            image[0] = value
            assert lib.plc_scan(handle, scan * period_ticks, image, len(image), error, len(error)) == 0, error.value
            assert image[1:] == expected, (scan, "TON/TOF/TP", image[1:], expected)
    finally:
        assert lib.plc_destroy(handle, error, len(error)) == 0, error.value


verify_timer_boundaries(clock_hz=120, period_ticks=3, preset_ms=50)
verify_timer_boundaries(clock_hz=1000, period_ticks=10, preset_ms=20)
print("Passed TON, TOF and TP at 25 ms and 10 ms scan boundaries")

@contextmanager
def controller(program, inputs, outputs, period_ticks=3, clock_hz=120, tasks=()):
    bindings = [
        {"signal": name, "direction": direction, "value_type": kind}
        for direction, ports in (("sensor", inputs), ("actuator", outputs))
        for name, kind in ports
    ]
    definition = json.dumps(dict(program=program, bindings=bindings, tasks=tasks,
                                 period_ticks=period_ticks, clock_hz=clock_hz)).encode()
    error = c.create_string_buffer(1024)
    handle = u64()
    assert lib.plc_create(definition, len(definition), c.byref(handle), error, len(error)) == 0, error.value
    try:
        yield handle, (c.c_double * len(bindings))(), error
    finally:
        assert lib.plc_destroy(handle, error, len(error)) == 0, error.value


def verify_fractional_timer_boundaries():
    program = """PROGRAM Main
VAR_EXTERNAL X, Y, OnDelay, OffDelay, Pulse : BOOL; END_VAR
VAR_EXTERNAL OnMs, OffMs, PulseMs : DINT; END_VAR
VAR OnTimer : TON; OffTimer : TOF; PulseTimer : TP; END_VAR
OnTimer(IN := X, PT := T#17ms);
OffTimer(IN := Y, PT := T#17ms);
PulseTimer(IN := X, PT := T#17ms);
OnDelay := OnTimer.Q;
OffDelay := OffTimer.Q;
Pulse := PulseTimer.Q;
OnMs := TIME_TO_DINT(OnTimer.ET);
OffMs := TIME_TO_DINT(OffTimer.ET);
PulseMs := TIME_TO_DINT(PulseTimer.ET);
END_PROGRAM"""
    outputs = [(name, "bool") for name in ("OnDelay", "OffDelay", "Pulse")]
    outputs += [(name, "int") for name in ("OnMs", "OffMs", "PulseMs")]
    expected = [
        [0, 1, 1, 0, 0, 0],
        [0, 1, 1, 8, 0, 8],
        [0, 1, 1, 16, 0, 16],
        [1, 1, 0, 17, 0, 17],
        [1, 1, 0, 17, 8, 17],
        [1, 1, 0, 17, 16, 17],
        [1, 0, 0, 17, 17, 17],
    ]
    for shift in range(3):
        with controller(program, [("X", "bool"), ("Y", "bool")], outputs,
                        period_ticks=1) as (handle, image, error):
            for tick in range(1, shift + len(expected) + 1):
                step = tick - shift
                image[:2] = [int(step > 0), int(0 < step < 4)]
                assert lib.plc_scan(handle, tick, image, len(image), error, len(error)) == 0, error.value
                values = expected[step - 1] if step > 0 else [0] * 6
                assert image[2:] == values, (shift, tick, "fractional TON/TOF/TP", image[2:], values)


verify_fractional_timer_boundaries()
print("Passed TON, TOF and TP at fractional 120 Hz scan boundaries")


def verify_independent_timers():
    program = """PROGRAM Main
VAR_EXTERNAL InputA, InputB, OutputA, OutputB : BOOL; END_VAR
VAR TimerA, TimerB : TON; END_VAR
TimerA(IN := InputA, PT := T#50ms);
TimerB(IN := InputB, PT := T#50ms);
OutputA := TimerA.Q;
OutputB := TimerB.Q;
END_PROGRAM"""
    inputs = [("InputA", "bool"), ("InputB", "bool")]
    outputs = [("OutputA", "bool"), ("OutputB", "bool")]
    # Start and reset each timer while the other one is still timing or already true.
    trace = [(1, 0, 0, 0), (1, 1, 0, 0), (1, 1, 1, 0), (0, 1, 0, 1),
             (1, 1, 0, 1), (1, 0, 0, 0), (1, 1, 1, 0), (0, 1, 0, 0),
             (0, 1, 0, 1)]
    with controller(program, inputs, outputs) as (handle, image, error):
        for scan, (a, b, expected_a, expected_b) in enumerate(trace, start=1):
            image[:2] = [a, b]
            assert lib.plc_scan(handle, scan * 3, image, len(image), error, len(error)) == 0, error.value
            assert image[2:] == [expected_a, expected_b], (scan, image[2:])


def verify_edges_and_counters():
    program = """PROGRAM Main
VAR_EXTERNAL X, ResetCount, Reload, Rise, Fall, UpDone, DownDone : BOOL;
UpCount, DownCount : DINT; END_VAR
VAR Up : CTU; Down : CTD; Rising : R_TRIG; Falling : F_TRIG; END_VAR
Rising(CLK := X); Falling(CLK := X);
Up(CU := X, R := ResetCount, PV := 2);
Down(CD := X, LD := Reload, PV := 2);
Rise := Rising.Q; Fall := Falling.Q;
UpDone := Up.Q; DownDone := Down.Q;
UpCount := Up.CV; DownCount := Down.CV;
END_PROGRAM"""
    inputs = [(name, "bool") for name in ("X", "ResetCount", "Reload")]
    outputs = [(name, "bool") for name in ("Rise", "Fall", "UpDone", "DownDone")]
    outputs += [("UpCount", "int"), ("DownCount", "int")]
    # X, reset, load, rising pulse, falling pulse, up Q, down Q, up CV, down CV.
    trace = [
        (0, 0, 1, 0, 0, 0, 0, 0, 2),
        (1, 0, 0, 1, 0, 0, 0, 1, 1),
        (1, 0, 0, 0, 0, 0, 0, 1, 1),
        (0, 0, 0, 0, 1, 0, 0, 1, 1),
        (1, 0, 0, 1, 0, 1, 1, 2, 0),
        (0, 0, 0, 0, 1, 1, 1, 2, 0),
        (1, 1, 1, 1, 0, 0, 0, 0, 2),
        (1, 0, 0, 0, 0, 0, 0, 0, 2),
        (0, 0, 0, 0, 1, 0, 0, 0, 2),
        (1, 0, 0, 1, 0, 0, 0, 1, 1),
    ]
    # Recreate with a nonzero count and a held-high signal at the old endpoint.
    for _ in range(2):
        with controller(program, inputs, outputs) as (handle, image, error):
            for scan, frame in enumerate(trace, start=1):
                image[:3] = frame[:3]
                assert lib.plc_scan(handle, scan * 3, image, len(image), error, len(error)) == 0, error.value
                assert image[3:] == list(frame[3:]), (scan, image[3:], frame[3:])


def verify_pid_clock(period_ticks, clock_hz):
    program = """PROGRAM Main
VAR_EXTERNAL Integral : REAL; END_VAR
VAR Loop : PID; END_VAR
Loop(AUTO := TRUE, PV := 0.0, SP := 10.0, KP := 1.0, KI := 1.0);
Integral := Loop.I_TERM;
END_PROGRAM"""
    traces = []
    for pause in (0, 0.08):
        with controller(program, [], [("Integral", "float")], period_ticks, clock_hz) as (handle, image, error):
            trace = []
            for scan in range(1, 7):
                if scan == 3 and pause:
                    time.sleep(pause)
                assert lib.plc_scan(handle, scan * period_ticks, image, len(image), error, len(error)) == 0, error.value
                expected = 10 * (scan - 1) * period_ticks / clock_hz
                assert math.isclose(image[0], expected, rel_tol=1e-6, abs_tol=1e-9), (scan, image[0], expected)
                trace.append(image[0])
            traces.append(trace)
    assert traces[0] == traces[1]


def verify_signal_boundaries():
    program = """PROGRAM Main
VAR_EXTERNAL FlagIn, FlagOut : BOOL; CountIn, CountOut : DINT; LevelIn, LevelOut : REAL; END_VAR
FlagOut := FlagIn; CountOut := CountIn; LevelOut := LevelIn;
END_PROGRAM"""
    inputs = [("FlagIn", "bool"), ("CountIn", "int"), ("LevelIn", "float")]
    outputs = [("FlagOut", "bool"), ("CountOut", "int"), ("LevelOut", "float")]
    max_real = float.fromhex("0x1.fffffep127")
    with controller(program, inputs, outputs) as (handle, image, error):
        for index, invalid in [(0, 2), (0, 0.5), (1, -(2**31) - 1), (1, 2**31),
                               (1, 1.5), (2, max_real * 2), (2, float("inf")), (2, float("nan"))]:
            image[:3] = [0, 0, 0]
            image[index] = invalid
            assert lib.plc_scan(handle, 3, image, len(image), error, len(error)) != 0, (index, invalid)
            assert b"invalid" in error.value, error.value
        for scan, valid in enumerate([(0, -(2**31), -max_real), (1, 2**31 - 1, max_real)], start=1):
            image[:3] = valid
            assert lib.plc_scan(handle, scan * 3, image, len(image), error, len(error)) == 0, error.value
            assert image[3:] == list(valid), (image[3:], valid)


class TaskScheduleV1(c.Structure):
    _fields_ = [("task_id", u32), ("period_ticks", u32), ("interval_ns", u64)]


lib.plc_get_schedule_v1.argtypes = [
    u64, c.POINTER(TaskScheduleV1), u32, c.POINTER(u32), c.POINTER(u32), char, u32
]


def verify_schedule(handle, clock_hz, error):
    used, hz = u32(), u32()

    def read(target, capacity):
        return lib.plc_get_schedule_v1(handle, target, capacity, c.byref(used), c.byref(hz),
                                       error, len(error))

    assert read(None, 0) == 0, error.value
    assert (used.value, hz.value) == (3, clock_hz)
    assert read(None, 1) != 0 and b"null schedule buffer" in error.value
    schedule = (TaskScheduleV1 * 4)(*(TaskScheduleV1(999, 888, 777) for _ in range(4)))
    sentinel = bytes(schedule)
    assert read(schedule, 2) == 0 and used.value == 3
    assert bytes(schedule) == sentinel
    assert read(schedule, len(schedule)) == 0, error.value
    assert [(row.task_id, row.period_ticks, row.interval_ns) for row in schedule[:3]] == [
        (i, period, period * 1_000_000_000 // clock_hz)
        for i, period in enumerate((6, 2, 3))
    ]
    assert bytes(schedule[3]) == sentinel[-c.sizeof(TaskScheduleV1):]


def verify_task_order(clock_hz):
    def task_program(name, digit):
        return f"""PROGRAM {name}
VAR_EXTERNAL Sequence : DINT; END_VAR
Sequence := Sequence * 10 + {digit};
END_PROGRAM"""

    tasks = [{"name": name, "period_ticks": period, "program": task_program(name, digit)}
             for name, period, digit in (("Fast", 2, 2), ("Slow", 3, 3))]
    with controller(task_program("Main", 1), [], [("Sequence", "int")],
                    period_ticks=6, clock_hz=clock_hz, tasks=tasks) as (handle, image, error):
        verify_schedule(handle, clock_hz, error)
        for tick, expected in [(2, 2), (3, 23), (4, 232), (6, 232123)]:
            assert lib.plc_scan(handle, tick, image, len(image), error, len(error)) == 0, error.value
            assert image[0] == expected, (clock_hz, tick, image[0], expected)


def verify_bound_inputs(clock_hz):
    program = """PROGRAM Main
VAR_EXTERNAL Sample : DINT; END_VAR
Sample := Sample + 10;
END_PROGRAM"""
    tasks = [{
        "name": "Fast", "period_ticks": 2,
        "program": """PROGRAM Fast
VAR_EXTERNAL Sample, Seen : DINT; END_VAR
Seen := Sample * 10 + 2;
END_PROGRAM""",
    }]
    with controller(program, [("Sample", "int")], [("Seen", "int")],
                    period_ticks=6, clock_hz=clock_hz, tasks=tasks) as (handle, image, error):
        for tick, sample, seen in [(2, 5, 52), (4, 1, 12), (6, 7, 172), (8, 3, 32)]:
            image[0] = sample
            assert lib.plc_scan(handle, tick, image, len(image), error, len(error)) == 0, error.value
            assert image[1] == seen, (clock_hz, tick, image[1], seen)


verify_independent_timers()
verify_edges_and_counters()
verify_pid_clock(period_ticks=3, clock_hz=120)
verify_pid_clock(period_ticks=10, clock_hz=1000)
verify_signal_boundaries()
verify_task_order(clock_hz=120)
verify_task_order(clock_hz=1000)
verify_bound_inputs(clock_hz=120)
verify_bound_inputs(clock_hz=1000)
print("Passed IEC FB isolation, counters, edge pulses, cold restart, PID virtual time, numeric limits, task order and runtime schedule metadata")


def verify_prepared_lifecycle():
    lib.plc_prepare.argtypes = lib.plc_create.argtypes
    lib.plc_create_prepared.argtypes = [u64, c.POINTER(u64), char, u32]
    prepared = u64()
    error = c.create_string_buffer(1024)
    assert lib.plc_prepare(src, len(src), c.byref(prepared), error, len(error)) == 0, error.value
    handles = []
    try:
        for _ in range(2):
            handle = u64()
            assert lib.plc_create_prepared(prepared, c.byref(handle), error, len(error)) == 0, error.value
            handles.append(handle)
    finally:
        assert lib.plc_destroy(prepared, error, len(error)) == 0, error.value
    try:
        assert lib.plc_create_prepared(prepared, c.byref(u64()), error, len(error)) != 0
        images = [(c.c_double * 2)(1, 0), (c.c_double * 2)(0, 0)]
        for scan in range(1, 403):
            for handle, image in zip(handles, images):
                assert lib.plc_scan(handle, 3 * scan, image, len(image), error, len(error)) == 0, error.value
            assert images[0][1] == int(scan >= 401)
            assert images[1][1] == 0
    finally:
        for handle in handles:
            assert lib.plc_destroy(handle, error, len(error)) == 0, error.value


verify_prepared_lifecycle()
print("Passed prepared definition release with two independent live instances")


def verify_local_watch():
    lib.plc_inspect.argtypes = [u64, char, u32, c.POINTER(u32), char, u32]
    tasks = [{"name": "aux", "period_ticks": 6, "program": """PROGRAM Aux
VAR Count : DINT := 50; END_VAR
Count := Count + 2;
END_PROGRAM"""}]
    program = """PROGRAM Main
VAR Count : DINT := 3; Timer : TON;
    Exact : LINT := 9007199254740993;
    Wide : LREAL := 0.10000000000000002;
    Bits : LWORD;
END_VAR
VAR_TEMP Scratch : DINT; END_VAR
Count := Count + 1;
Bits := LINT_TO_LWORD(-1);
Timer(IN := TRUE, PT := T#50ms);
END_PROGRAM"""
    with controller(program, [], [], tasks=tasks) as (handle, image, error):
        def snapshot():
            used = u32()
            small = c.create_string_buffer(b"test")
            assert lib.plc_inspect(handle, small, 4, c.byref(used), error, len(error)) == 0, error.value
            assert used.value > 4 and small.value == b"test"
            data = c.create_string_buffer(used.value)
            assert lib.plc_inspect(handle, data, len(data), c.byref(used), error, len(error)) == 0, error.value
            return json.loads(data.raw[:used.value])

        for tick, task_tick, main_count, aux_count in [(0, 0, 3, 50), (3, 0, 4, 50),
                                                       (6, 6, 5, 52), (9, 6, 6, 52)]:
            if tick:
                assert lib.plc_scan(handle, tick, image, 0, error, len(error)) == 0, error.value
            watch = snapshot()
            assert watch["tick"] == tick
            main, aux = watch["tasks"]
            assert (main["name"], main["tick"], aux["name"], aux["tick"]) == ("main", tick, "aux", task_tick)
            values = {row["name"]: (row["kind"], row["value"]) for row in main["variables"]}
            assert values["Count"] == ("DINT", str(main_count))
            assert values["Exact"] == ("LINT", "9007199254740993")
            assert values["Wide"] == ("LREAL", "0.10000000000000002")
            assert values["Bits"] == ("LWORD", "18446744073709551615" if tick else "0")
            assert values["Timer.Q"] == ("BOOL", "TRUE" if tick == 9 else "FALSE")
            assert values["Timer.ET"] == ("TIME", f"{max(0, tick-3)*25//3} ms")
            assert "Scratch" not in values
            assert {"name": "Count", "kind": "DINT", "value": str(aux_count)} in aux["variables"]
            assert snapshot() == watch, "reading variables must not change the runtime"
    assert lib.plc_inspect(handle, None, 0, c.byref(u32()), error, len(error)) != 0


verify_local_watch()
print("Passed read-only local watch, task clocks, timer pins, and exact LINT/LWORD/LREAL values")


def verify_output_buffer_is_atomic():
    program = """PROGRAM Main
VAR_EXTERNAL Normal : DINT; TooWide : LREAL; END_VAR
Normal := 7;
TooWide := 1.0e40;
END_PROGRAM"""
    with controller(program, [], [("Normal", "int"), ("TooWide", "float")]) as (handle, image, error):
        image[:] = [17, 23]
        assert lib.plc_scan(handle, 3, image, len(image), error, len(error)) != 0
        assert b"invalid float" in error.value, error.value
        assert image[:] == [17, 23], image[:]


verify_output_buffer_is_atomic()
print("Passed atomic output buffer on a failed scan")



class SignalValueV1(c.Structure):
    _fields_ = [("kind", u32), ("reserved", u32), ("bits", u64)]


lib.plc_scan_typed_v1.argtypes = [u64, u64, c.POINTER(SignalValueV1), u32, char, u32]


def real_bits(value, width):
    return int.from_bytes(struct.pack({32: "<f", 64: "<d"}[width], value), "little")


class SignalSpecV1(c.Structure):
    _fields_ = [(name, u32) for name in (
        "signal_id", "direction", "wire_kind", "iec_kind", "name_offset", "name_length"
    )]


lib.plc_get_schema_v1.argtypes = [
    u64, c.POINTER(SignalSpecV1), u32, char, u32, c.POINTER(u32), c.POINTER(u32), char, u32
]


def verify_schema(handle, error, ports):
    used, names_used = u32(), u32()

    def read(records, count, names, capacity):
        return lib.plc_get_schema_v1(handle, records, count, names, capacity, c.byref(used),
                                     c.byref(names_used), error, len(error))

    assert read(None, 0, None, 0) == 0, error.value
    assert used.value == len(ports)
    assert names_used.value == sum(len(name.encode()) for name, *_ in ports)
    assert read(None, 1, None, 0) != 0 and b"null signal schema buffer" in error.value
    if not ports:
        return
    records = (SignalSpecV1 * (len(ports) + 1))(
        *(SignalSpecV1(99, 99, 99, 99, 99, 99) for _ in range(len(ports) + 1))
    )
    names = c.create_string_buffer(b"*" * (names_used.value + 1))
    previous = bytes(records), names.raw
    assert read(records, len(ports) - 1, names, len(names)) == 0
    assert (bytes(records), names.raw) == previous
    assert read(records, len(records), names, names_used.value - 1) == 0
    assert (bytes(records), names.raw) == previous
    assert read(records, len(records), names, len(names)) == 0, error.value
    offset = 0
    for index, (name, direction, wire_kind, iec_kind) in enumerate(ports):
        row = records[index]
        name = name.encode()
        assert (row.signal_id, row.direction, row.wire_kind, row.iec_kind) == (
            index, direction, wire_kind, iec_kind
        )
        assert (row.name_offset, row.name_length) == (offset, len(name))
        assert names.raw[offset:offset + len(name)] == name
        offset += len(name)
    assert (bytes(records[-1]), names.raw[offset:]) == (
        previous[0][-c.sizeof(SignalSpecV1):], previous[1][offset:]
    )


def verify_rejected_schema():
    program = "PROGRAM Main VAR_EXTERNAL Flag : BOOL; END_VAR END_PROGRAM"
    error = c.create_string_buffer(1024)
    sensor = {"signal": "Flag", "direction": "sensor", "value_type": "bool"}
    for bindings, diagnostic in (
        ([dict(sensor, value_type="int")], b"ST declaration is BOOL"),
        ([sensor, dict(sensor, direction="actuator")], b"wrong direction"),
    ):
        source = json.dumps(dict(program=program, period_ticks=3, bindings=bindings)).encode()
        handle = u64(999)
        assert lib.plc_create(source, len(source), c.byref(handle), error, len(error)) != 0
        assert handle.value == 999 and diagnostic in error.value, error.value


def verify_legacy_real_schema():
    program = """PROGRAM Main
VAR_EXTERNAL InputVal, OutputVal : LREAL; END_VAR
OutputVal := InputVal;
END_PROGRAM"""
    with controller(program, [("InputVal", "float")], [("OutputVal", "float")]) as (handle, _, error):
        verify_schema(handle, error, [("InputVal", 1, 8, 9), ("OutputVal", 2, 8, 9)])
    with controller("PROGRAM Main END_PROGRAM", [], []) as (handle, _, error):
        verify_schema(handle, error, [])


def verify_typed_exchange():
    def signed_bits(value):
        return c.c_uint64(value).value

    scalars = [
        ("BOOL", "bool", 1),
        ("INT", "i16", signed_bits(-32768)),
        ("DINT", "i32", signed_bits(-2147483648)),
        ("LINT", "i64", signed_bits(-9223372036854775807)),
        ("UINT", "u16", 65535),
        ("UDINT", "u32", 4294967295),
        ("ULINT", "u64", (1 << 63) - 1),
        ("REAL", "f32", real_bits(-0.125, 32)),
        ("LREAL", "f64", real_bits(1 + 2 ** -52, 64)),
        ("TIME", "time", 123_000_000),
    ]
    ports = [(f"Input{i}", kind) for i, (_, kind, _) in enumerate(scalars)]
    results = [(f"Result{i}", kind) for i, (_, kind, _) in enumerate(scalars)]
    declarations = " ".join(f"Input{i}, Result{i}: {iec};" for i, (iec, _, _) in enumerate(scalars))
    assignments = " ".join(f"Result{i} := Input{i};" for i in range(len(scalars)))
    program = f"PROGRAM Main VAR_EXTERNAL {declarations} END_VAR {assignments} END_PROGRAM"
    input_count = len(ports)
    image = (SignalValueV1 * (input_count * 2))(
        *(SignalValueV1(i, 0, bits) for i, (_, _, bits) in enumerate(scalars, 1))
    )
    with controller(program, ports, results) as (handle, legacy, error):
        verify_schema(handle, error, [
            (name, direction, kind, kind)
            for direction, signals in ((1, ports), (2, results))
            for kind, (name, _) in enumerate(signals, 1)
        ])
        assert lib.plc_scan(handle, 3, legacy, len(legacy), error, len(error)) != 0
        assert b"requires the typed scan" in error.value

        def expect_bad_scan():
            before = bytes(image)
            assert lib.plc_scan_typed_v1(handle, 3, image, len(image), error, len(error)) != 0
            assert bytes(image) == before

        assert lib.plc_scan_typed_v1(handle, 3, None, len(image), error, len(error)) != 0
        assert lib.plc_scan_typed_v1(handle, 3, image, len(image) - 1, error, len(error)) != 0
        image[0].reserved = 1
        expect_bad_scan()
        image[0].reserved = 0
        image[3].kind = 9
        expect_bad_scan()
        image[3].kind = 4
        for index, invalid in ((0, 2), (1, 32768), (5, 1 << 32), (6, 1 << 63),
                               (7, real_bits(float("inf"), 32)), (9, 123_000_001)):
            saved = image[index].bits
            image[index].bits = invalid
            expect_bad_scan()
            image[index].bits = saved
        assert lib.plc_scan_typed_v1(handle, 3, image, len(image), error, len(error)) == 0, error.value
        assert [(s.kind, s.reserved, s.bits) for s in image[input_count:]] == [
            (i, 0, bits) for i, (_, _, bits) in enumerate(scalars, 1)
        ], [(s.kind, s.bits) for s in image[input_count:]]


def verify_typed_output_rollback():
    program = """PROGRAM Main
VAR_EXTERNAL Good : BOOL; Bad : TIME; END_VAR
Good := TRUE;
Bad := T#1ms - T#2ms;
END_PROGRAM"""
    with controller(program, [], [("Good", "bool"), ("Bad", "time")]) as (handle, _, error):
        image = (SignalValueV1 * 2)(SignalValueV1(100, 1, 500), SignalValueV1(200, 2, 600))
        before = bytes(image)
        assert lib.plc_scan_typed_v1(handle, 3, image, len(image), error, len(error)) != 0
        assert b"outside wire range" in error.value, error.value
        assert bytes(image) == before


verify_typed_exchange()
verify_typed_output_rollback()
verify_legacy_real_schema()
verify_rejected_schema()
print("Passed typed ABI scalar round trips, signal schema, invalid image rejection and output rollback")


lib.plc_go_max_procs.argtypes = [u32, c.POINTER(u32), char, u32]
error = c.create_string_buffer(1024)
actual = u32()
assert lib.plc_go_max_procs(0, c.byref(actual), error, len(error)) == 0 and actual.value >= 1
assert lib.plc_go_max_procs(1, c.byref(actual), error, len(error)) == 0 and actual.value == 1
assert lib.plc_go_max_procs(0, c.byref(actual), error, len(error)) == 0 and actual.value == 1
assert lib.plc_go_max_procs(2 ** 32 - 1, c.byref(actual), error, len(error)) != 0
assert b"logical CPUs available to Nautilus" in error.value
assert lib.plc_go_max_procs(0, c.byref(actual), error, len(error)) == 0 and actual.value == 1
assert lib.plc_go_max_procs(0, None, error, len(error)) != 0
print("Passed Go CPU budget set, query and invalid request rejection")
