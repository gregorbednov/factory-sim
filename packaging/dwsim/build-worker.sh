#!/usr/bin/env bash
# Run from the root of the extracted Factory Sim DWSIM source archive.
set -euo pipefail
rid=${1:?Pass the target RID and output directory}
case "$rid" in linux-x64|win-x64|osx-x64|osx-arm64) ;; *) echo "Unsupported RID: $rid" >&2; exit 2;; esac
# The SDK does not propagate RuntimeIdentifier to every project reference.
dotnet publish tools/DWSIM.WaterTankReference -m:1 --disable-build-servers \
    -c Release -r "$rid" --no-self-contained -p:UseAppHost=false -p:RollForward=Major \
    -p:CoolPropRid="$rid" -p:PathMap="$PWD=/_/dwsim" -o "${2:?Pass an output directory outside the source tree}"
