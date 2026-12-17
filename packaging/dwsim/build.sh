#!/usr/bin/env bash
# Build from the pinned tree even when the upstream checkout contains local changes.
set -euo pipefail
if [[ $# != 3 || $(uname -sm) != "Linux x86_64" ]]; then
    echo "Usage on Linux x86-64: $0 DWSIM_REPOSITORY FACTORY_SIM OUTPUT.tar.gz" >&2
    exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
revision=$(cat "$here/REVISION")
repo=$(realpath "$1")
binary=$(realpath "$2")
output=$(realpath -m "$3")
[[ ! -e "$output" ]] || { echo "Output already exists: $output" >&2; exit 1; }
git -C "$repo" cat-file -e "$revision^{commit}" || {
    echo "Fetch the pinned DWSIM worker commit $revision before building." >&2
    exit 1
}
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/source"
git -C "$repo" archive "$revision" | tar -x -C "$work/source"
module="$work/dwsim"
(
    cd "$work/source"
    dotnet publish tools/DWSIM.WaterTankReference -c Release -p:UseAppHost=false \
        -p:RollForward=Major -o "$module"
)
for file in DWSIM.WaterTankReference.{dll,deps.json,runtimeconfig.json} libCoolProp.so \
    runtimes/linux-x64/native/libSkiaSharp.so DWSIM.Thermodynamics.dll; do
    [[ -s "$module/$file" ]] || { echo "Missing module dependency: $file" >&2; exit 1; }
done
cp "$work/source/LICENSE" "$module/LICENSE-DWSIM"
cp "$here/REVISION" "$module/"
cp "$here/../../docs/dwsim-module.md" "$module/README.md"
git -C "$repo" format-patch -1 --stdout "$revision" > "$module/worker.patch"
(
    cd "$module"
    find . -type f ! -name SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > SHA256SUMS
)
tar -czf "$work/module.tar.gz" -C "$work" dwsim
mkdir "$work/check"
tar -xzf "$work/module.tar.gz" -C "$work/check"
(cd "$work/check/dwsim" && sha256sum --quiet -c SHA256SUMS)
python3 "$here/../../scripts/test-dwsim-optional.py" "$binary" --module "$work/check/dwsim"
mv -n "$work/module.tar.gz" "$output"
sha256sum "$output"
