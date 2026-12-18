#!/usr/bin/env bash
set -euo pipefail

binary=$1
output=$2
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/FactorySim.AppDir"
mkdir -p "$app/usr/bin"
install -m 755 "$binary" "$app/usr/bin/factory-sim"
mkdir -p "$app/usr/share/factory-sim"
install -m 644 LICENSE NOTICE THIRD_PARTY_LICENSES.txt "$app/usr/share/factory-sim/"
mkdir -p "$app/usr/share/factory-sim/industrial"
# The upstream license for the KR 6 R900 sixx meshes is unresolved.
for asset in equipment/industrial/*; do
    [[ ${asset##*/} == kuka-kr6r900sixx-1.0.0.equipment.factory ]] && continue
    cp -R "$asset" "$app/usr/share/factory-sim/industrial/"
done
cp -R equipment/experimental examples/robotics "$app/usr/share/factory-sim/"
python3 scripts/audit-robot-license-materials.py --verify-shipped docs/benchmarks/robot-license-materials.json --installed-root "$app/usr/share/factory-sim"
# Optional embedded-controller distribution. The adapter build produces the license tree beside the library.
if [[ -n "${3:-}" ]]; then
    library="$3"
    install -m 755 "$library" "$app/usr/bin/libfactory_nautilus.so"
    mkdir -p "$app/usr/share/factory-sim"
    cp -R "$(dirname "$library")/factory-nautilus-licenses" "$app/usr/share/factory-sim/"
    cp -R examples/commissioning "$app/usr/share/factory-sim/"
fi
ln -s usr/bin/factory-sim "$app/AppRun"
install -m 644 packaging/factory-sim.svg "$app/factory-sim.svg"
ln -s factory-sim.svg "$app/.DirIcon"
install -Dm644 packaging/application-x-factory.xml "$app/usr/share/mime/packages/application-x-factory.xml"
cat > "$app/factory-sim.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Factory Sim
Exec=factory-sim studio %f
MimeType=application/x-factory;
Icon=factory-sim
Terminal=false
Categories=Science;Engineering;
DESKTOP

arch=$(uname -m)
case "$arch" in
  x86_64)
    tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    ;;
  aarch64)
    tool_sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
    runtime_sha=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
  *) echo "Unsupported Linux architecture: $arch" >&2; exit 1 ;;
esac
curl --fail --silent --show-error --location --retry 3 -o "$work/appimagetool" "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage"
curl --fail --silent --show-error --location --retry 3 -o "$work/runtime" "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch"
(cd "$work" && printf '%s  %s\n' "$tool_sha" appimagetool "$runtime_sha" runtime | sha256sum --check)
chmod +x "$work/appimagetool"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$arch" "$work/appimagetool" --no-appstream --runtime-file "$work/runtime" "$app" "$output"
APPIMAGE_EXTRACT_AND_RUN=1 "$output" examples > /dev/null
if [[ -n "${3:-}" ]]; then
    # The pinned runtime is the prefix of the image; extract its SquashFS payload.
    offset=$(wc -c < "$work/runtime")
    unsquashfs -no-progress -offset "$offset" -dest "$work/extracted" "$output" > /dev/null
    for file in LICENSE NOTICE THIRD_PARTY_LICENSES.txt; do
        cmp "$file" "$work/extracted/usr/share/factory-sim/$file"
    done
    python3 packaging/test-nautilus.py "$work/extracted/usr/bin/factory-sim"       "$work/extracted/usr/share/factory-sim"
fi
