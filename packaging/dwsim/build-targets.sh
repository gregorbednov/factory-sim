#!/usr/bin/env bash
# Build internal test packages only. No upload, signing or release.
set -euo pipefail
if [[ $# -lt 2 ]]; then
    echo "Usage: $0 DWSIM_REPOSITORY OUTPUT_DIRECTORY [win-x64 osx-x64 osx-arm64 linux-x64]" >&2
    exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
revision=$(cat "$here/REVISION")
repo=$(cd "$1" && pwd)
mkdir -p "$2"
out=$(cd "$2" && pwd)
shift 2
if [[ $# == 0 ]]; then set -- win-x64 osx-x64 osx-arm64 linux-x64; fi
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
for rid in "$@"; do
    case "$rid" in win-x64|osx-x64|osx-arm64|linux-x64) ;; *) echo "Unsupported RID: $rid" >&2; exit 2;; esac
    test ! -e "$out/factory-sim-dwsim-$rid.zip" || { echo "Archive exists: $rid" >&2; exit 1; }
done
mkdir "$work/source" "$work/no-reaktoro"
git -C "$repo" archive "$revision" | tar -x -C "$work/source"
cd "$work/source"
export NUGET_PACKAGES="${NUGET_PACKAGES:-${DOTNET_CLI_HOME:-$HOME}/.nuget/packages}"
for rid in "$@"; do
    # No equilibrium reactor is exposed by the module. Avoid the separate upstream
    # Reaktoro native download. The packager rejects any unaccounted native file.
    dotnet publish -m:3 --disable-build-servers tools/DWSIM.WaterTankReference \
        -c Release -r "$rid" --no-self-contained -p:UseAppHost=false -p:RollForward=Major \
        -p:ReaktoroNativeDir="$work/no-reaktoro/" -p:ReaktoroRid="$rid" -p:CoolPropRid="$rid" \
        -o "$work/$rid"
    python3 "$here/package.py" "$rid" "$work/$rid" "$work/source" "$repo" \
        "$NUGET_PACKAGES" "$out/factory-sim-dwsim-$rid.zip"
done
