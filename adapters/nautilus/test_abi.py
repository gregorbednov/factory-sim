"""Usage: python3 test_abi.py path/to/library (also supports go build -race)."""
import ctypes as c
import json
import sys
from concurrent.futures import ThreadPoolExecutor

lib = c.CDLL(sys.argv[1])
u32, u64, char = c.c_uint32, c.c_uint64, c.c_char_p
lib.plc_version.argtypes = [char, u32]
lib.plc_create.argtypes = [char, u32, c.POINTER(u64), char, u32]
lib.plc_scan.argtypes = [u64, u64, c.POINTER(c.c_double), u32, char, u32]
lib.plc_destroy.argtypes = [u64, char, u32]
revision = c.create_string_buffer(40)
assert lib.plc_version(revision, 40) == 1
from pathlib import Path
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
