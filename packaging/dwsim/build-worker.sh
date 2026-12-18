#!/usr/bin/env bash
# Run from the root of the extracted Factory Sim DWSIM source archive.
set -euo pipefail
rid=${1:?Pass the target RID and output directory}
case "$rid" in linux-x64|linux-arm64|win-x64|win-arm64|osx-x64|osx-arm64) ;; *) echo "Unsupported RID: $rid" >&2; exit 2;; esac
python3 - "$rid" <<'PYTHON'
from pathlib import Path
import hashlib, json, sys

rid = sys.argv[1]
pin = json.loads(Path("coolprop.json").read_text())["binaries"][rid]
folder = Path("engine/DWSIM.Thermodynamics.CoolPropInterface/native", rid)
if not folder.is_dir() or [p.name for p in folder.iterdir()] != [pin["filename"]]:
    raise SystemExit(f"Expected only {pin['filename']} in {folder}")
if hashlib.sha256((folder / pin["filename"]).read_bytes()).hexdigest() != pin["sha256"]:
    raise SystemExit(f"Unapproved CoolProp binary: {rid}")
PYTHON
# The SDK does not propagate RuntimeIdentifier to every project reference.
dotnet publish tools/DWSIM.WaterTankReference -m:1 --disable-build-servers \
    -c Release -r "$rid" --no-self-contained -p:UseAppHost=false -p:RollForward=Major \
    -p:CoolPropRid="$rid" -p:PathMap="$PWD=/_/dwsim" -o "${2:?Pass an output directory outside the source tree}"
