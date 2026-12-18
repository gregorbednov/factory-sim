"""Check the native library on its target OS against a trusted reference or measured baseline."""
import argparse
import ctypes as ct
import json
import math
from pathlib import Path

from package import COOLPROP, TARGETS, check_coolprop, digest, require, verify_native


def measure(path):
    library = ct.CDLL(str(path.resolve()))
    for symbol in ("Props1SI", "set_debug_level", "get_fluid_param_string"):
        require(hasattr(library, symbol), f"Missing DWSIM entry point: {symbol}")
    record = {"sha256": digest(path).hexdigest(), "values": {}}
    get = library.get_global_param_string
    get.argtypes = [ct.c_char_p, ct.c_char_p, ct.c_int]
    get.restype = ct.c_long
    for key, expected in (("version", COOLPROP["version"]), ("gitrevision", COOLPROP["revision"])):
        value = ct.create_string_buffer(512)
        require(get(key.encode(), value, len(value)) == 1 and value.value.decode() == expected,
                f"{path}: unexpected {key} {value.value!r}")
        record[key] = expected
    props = library.PropsSI
    props.argtypes = [ct.c_char_p, ct.c_char_p, ct.c_double, ct.c_char_p, ct.c_double, ct.c_char_p]
    props.restype = ct.c_double
    for fluid in ("Water", "INCOMP::MEG-30%", "INCOMP::MCA-20%"):
        for temperature in (285, 295, 305):  # kelvin, within the range of all three fluids
            for prop in ("D", "C", "H", "V", "L"):
                key = f"{fluid} {temperature} {prop}"
                value = props(prop.encode(), b"T", temperature, b"P", 101325, fluid.encode())
                require(math.isfinite(value), f"{path}: invalid value for {key}")
                record["values"][key] = value
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rid", choices=TARGETS, default="linux-x64")
    parser.add_argument("--baseline", type=Path, help="Previous audited DWSIM measurement JSON")
    parser.add_argument("original", type=Path, nargs="?")
    parser.add_argument("rebuilt", type=Path)
    args = parser.parse_args()
    check_coolprop(args.rid, args.rebuilt.name, args.rebuilt.read_bytes())
    verify_native(args.rebuilt, args.rid)
    if bool(args.baseline) == bool(args.original):
        parser.error("Specify either the original library or --baseline")
    if args.baseline:
        original = json.loads(args.baseline.read_text())["nativeComparison"]["libraries"][0]
    else:
        require(not args.original.samefile(args.rebuilt), "Pass two independent files")
        original = measure(args.original)
    rebuilt = measure(args.rebuilt)
    require(original["gitrevision"] == rebuilt["gitrevision"] and original["version"] == rebuilt["version"],
            "Different CoolProp versions")
    require(original["values"].keys() == rebuilt["values"].keys() and
            all(math.isfinite(x) for x in original["values"].values()), "Invalid reference series")
    diff = max(abs(value - rebuilt["values"][key]) / max(abs(value), 1.0)
               for key, value in original["values"].items())
    print(json.dumps({"libraries": [original, rebuilt], "maxScaledDifference": diff}, indent=2))
    require(diff <= 1e-10, "Different CoolProp results")


if __name__ == "__main__":
    main()
