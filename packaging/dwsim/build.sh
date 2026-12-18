#!/usr/bin/env bash
# Build from the pinned tree even when the upstream checkout contains local changes.
set -euo pipefail
if [[ $# != 3 || $(uname -sm) != "Linux x86_64" ]]; then
    echo "Usage on Linux x86-64: $0 DWSIM_REPOSITORY FACTORY_SIM OUTPUT.tar.gz" >&2
    exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
repo=$(realpath "$1")
binary=$(realpath "$2")
output=$(realpath -m "$3")
[[ ! -e "$output" && ! -e "$output.source.tar.gz" ]] || { echo "Output already exists: $output" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
"$here/build-targets.sh" "$repo" "$work/packages" linux-x64
zip="$work/packages/factory-sim-dwsim-linux-x64.zip"
python3 "$here/check-target.py" "$binary" "$zip"
python3 -m zipfile -e "$zip" "$work"
tar -czf "$work/module.tar.gz" -C "$work" dwsim
mv -n "$work/packages/factory-sim-dwsim-source.tar.gz" "$output.source.tar.gz"
mv -n "$work/module.tar.gz" "$output"
sha256sum "$output" "$output.source.tar.gz"
