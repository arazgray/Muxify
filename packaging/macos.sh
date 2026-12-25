#!/usr/bin/env bash
set -euo pipefail

version=$1
dist=$2
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
app="$tmp/Muxify.app"

mkdir -p "$dist" "$app/Contents/MacOS" "$app/Contents/Resources" "$tmp/Muxify.iconset"
lipo -create target/aarch64-apple-darwin/release/muxify target/x86_64-apple-darwin/release/muxify \
    -output "$app/Contents/MacOS/muxify"
chmod 755 "$app/Contents/MacOS/muxify"
lipo "$app/Contents/MacOS/muxify" -verify_arch arm64 x86_64

for size in 16 32 128 256 512; do
    sips -s format png -z "$size" "$size" assets/muxify.png \
        --out "$tmp/Muxify.iconset/icon_${size}x${size}.png" >/dev/null
    sips -s format png -z "$((size * 2))" "$((size * 2))" assets/muxify.png \
        --out "$tmp/Muxify.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil --convert icns "$tmp/Muxify.iconset" --output "$app/Contents/Resources/Muxify.icns"
cp README.md LICENSE assets/fonts/Vazirmatn-OFL.txt "$app/Contents/Resources/"
cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>muxify</string>
    <key>CFBundleIdentifier</key><string>com.arazgray.muxify</string>
    <key>CFBundleName</key><string>Muxify</string>
    <key>CFBundleDisplayName</key><string>Muxify</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleIconFile</key><string>Muxify.icns</string>
    <key>NSHumanReadableCopyright</key><string>Copyright (c) 2026 Araz Gray</string>
    <key>MuxifyAuthor</key><string>Araz Gray</string>
    <key>MuxifyWebsite</key><string>https://arazgray.com</string>
    <key>MuxifyLicense</key><string>MIT</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify "$app"
ditto -c -k --keepParent "$app" "$dist/Muxify-$version-macos-universal.zip"
