"""Compare two trusted Linux CoolProp libraries through their exported flat C API."""
import argparse
import ctypes as ct
import json
import math
from pathlib import Path

from package import COOLPROP, check_coolprop, digest, require


def measure(path):
    library = ct.CDLL(str(path.resolve()))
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
    parser.add_argument("original", type=Path)
    parser.add_argument("rebuilt", type=Path)
    args = parser.parse_args()
    check_coolprop("linux-x64", args.original.name, args.original.read_bytes())
    require(not args.original.samefile(args.rebuilt), "Pass two independent files")
    original, rebuilt = measure(args.original), measure(args.rebuilt)
    diff = max(abs(value - rebuilt["values"][key]) / max(abs(value), 1.0)
               for key, value in original["values"].items())
    print(json.dumps({"libraries": [original, rebuilt], "maxScaledDifference": diff}, indent=2))
    require(diff <= 1e-10, "Different CoolProp results")


if __name__ == "__main__":
    main()
