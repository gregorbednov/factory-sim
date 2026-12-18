#!/usr/bin/env bash
# Build internal test packages only. No upload, signing or release.
set -euo pipefail
if [[ $# -lt 2 ]]; then
    echo "Usage: $0 DWSIM_REPOSITORY OUTPUT_DIRECTORY [win-x64 win-arm64 osx-x64 osx-arm64 linux-x64 linux-arm64]" >&2
    exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$1" && pwd)
mkdir -p "$2"
out=$(cd "$2" && pwd)
shift 2
if [[ $# == 0 ]]; then set -- win-x64 win-arm64 osx-x64 osx-arm64 linux-x64 linux-arm64; fi
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
for rid in "$@"; do
    case "$rid" in win-x64|win-arm64|osx-x64|osx-arm64|linux-x64|linux-arm64) ;; *) echo "Unsupported RID: $rid" >&2; exit 2;; esac
    test ! -e "$out/factory-sim-dwsim-$rid.zip" || { echo "Archive exists: $rid" >&2; exit 1; }
done
source_archive=factory-sim-dwsim-source.tar.gz
test ! -e "$out/assembly-audit.json" || { echo "Audit report exists" >&2; exit 1; }
test ! -e "$out/$source_archive" || { echo "Source archive exists" >&2; exit 1; }
python3 "$here/worker_profile.py" "$repo" "$work/source"
native="$work/source/engine/DWSIM.Thermodynamics.CoolPropInterface/native"
if [[ -n "${COOLPROP_BUILDS:-}" ]]; then
    # Reuse outputs of the separate verified build job. Each RID is pinned outside the artifact.
    for rid in "$@"; do
        mkdir -p "$native/$rid"
        case "$rid" in win-*) lib=CoolProp.dll ;; osx-*) lib=libCoolProp.dylib ;; linux-*) lib=libCoolProp.so ;; esac
        cp "$COOLPROP_BUILDS/$rid/$lib" "$native/$rid/"
    done
else
    bash "$here/build-coolprop.sh" "${COOLPROP_CACHE:?Set COOLPROP_CACHE to the verified source cache}" "$native" "$@"
fi
cd "$work/source"
tar -czf "$work/$source_archive" .
export NUGET_PACKAGES="${NUGET_PACKAGES:-${DOTNET_CLI_HOME:-$HOME}/.nuget/packages}"
for rid in "$@"; do
    bash build-worker.sh "$rid" "$work/$rid"
    python3 "$here/package.py" "$rid" "$work/$rid" "$work/source" \
        "$NUGET_PACKAGES" "$work/factory-sim-dwsim-$rid.zip"
done
python3 "$here/audit-archives.py" "$work" "$@" >"$work/assembly-audit.json"
mv "$work/assembly-audit.json" "$work/$source_archive" "$work"/factory-sim-dwsim-*.zip "$out/"
