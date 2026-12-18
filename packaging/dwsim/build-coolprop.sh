#!/usr/bin/env bash
# From the extracted dependencies directory. Use a fresh work directory outside any Git checkout.
set -euo pipefail
mkdir "${1:?Pass a new build directory}"
work=$(cd "$1" && pwd)
if git -C "$work" rev-parse --is-inside-work-tree &>/dev/null; then
    echo "Use a directory outside Git so generate_headers.py records the CoolProp revision." >&2
    exit 2
fi
python3 - "$work" <<'PY'
from pathlib import Path
import hashlib, json, sys, tarfile

work = Path(sys.argv[1])
for name, pin in json.loads(Path("sources.json").read_text())["native"].items():
    path = Path("native", name + ".tar.gz")
    if hashlib.sha256(path.read_bytes()).hexdigest() != pin["sha256"]:
        raise ValueError(f"Source mismatch: {name}")
    with tarfile.open(path) as archive:
        folder = archive.next().name
        if Path(folder).name != folder or folder in (".", "..", ""):
            raise ValueError("Invalid source root")
        archive.extractall(work, filter="data")
        (work / folder).rename(work / name)
    if name == "CoolProp":
        (work / name / "dev/gitrevision.txt").write_text(pin["revision"] + "\n")
PY
args=()
for archive in native/*.tar.gz; do
    name=$(basename "$archive" .tar.gz)
    if [[ "$name" != CoolProp ]]; then args+=("-DCPM_${name}_SOURCE=$work/$name"); fi
done
cd "$work"
cmake -S CoolProp -B build -DCOOLPROP_SHARED_LIBRARY=ON -DCMAKE_BUILD_TYPE=Release "${args[@]}" "${@:2}"
cmake --build build --config Release --parallel "${JOBS:-2}"
