#!/usr/bin/env bash
set -euo pipefail

binary=$1
output=$2
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/FactorySim.AppDir"
mkdir -p "$app/usr/bin"
install -m 755 "$binary" "$app/usr/bin/factory-sim"
ln -s usr/bin/factory-sim "$app/AppRun"
install -m 644 packaging/factory-sim.svg "$app/factory-sim.svg"
ln -s factory-sim.svg "$app/.DirIcon"
cat > "$app/factory-sim.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=Factory Sim
Exec=factory-sim
Icon=factory-sim
Terminal=false
Categories=Science;Engineering;
DESKTOP

curl --fail --location --retry 3 -o "$work/appimagetool" https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
curl --fail --location --retry 3 -o "$work/runtime" https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
(cd "$work" && sha256sum --check <<'SUMS'
ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  appimagetool
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime
SUMS
)
chmod +x "$work/appimagetool"
ARCH=x86_64 "$work/appimagetool" --appimage-extract-and-run --no-appstream --runtime-file "$work/runtime" "$app" "$output"
"$output" --appimage-extract-and-run examples > /dev/null
