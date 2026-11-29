#!/usr/bin/env bash
set -euo pipefail

binary=$1
output=$2
version=$3
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
app="$work/image/Factory Sim.app"
mkdir -p "$app/Contents/MacOS"
install -m 755 "$binary" "$app/Contents/MacOS/factory-sim"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>io.github.gregorbednov.factory-sim</string>
<key>CFBundleExecutable</key><string>factory-sim</string>
<key>CFBundleName</key><string>Factory Sim</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ln -s /Applications "$work/image/Applications"
hdiutil create -volname 'Factory Sim' -srcfolder "$work/image" -format UDZO "$output"
hdiutil verify "$output"
hdiutil attach -readonly -nobrowse -mountpoint "$work/mounted" "$output"
trap 'hdiutil detach "$work/mounted"; rm -rf -- "$work"' EXIT
"$work/mounted/Factory Sim.app/Contents/MacOS/factory-sim" examples > /dev/null
