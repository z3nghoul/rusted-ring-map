#!/bin/bash
# Builds the Mac app: dist/rusted-ring-map-<version>-mac.zip, for Apple processors.
# It holds no game files and nothing made from them.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=12.0
export CARGO_PROFILE_RELEASE_STRIP=symbols
RUSTFLAGS="--remap-path-prefix=$PWD=src --remap-path-prefix=$HOME/.cargo=cargo" \
    cargo build --release --locked --target aarch64-apple-darwin -p rusted-ring-map

app="dist/Rusted Ring Map.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/aarch64-apple-darwin/release/rusted-ring-map "$app/Contents/MacOS/"
cp assets/icon.icns LICENSE "$app/Contents/Resources/"
python3 portable/licenses.py "$app/Contents/Resources/THIRD-PARTY-LICENSES.txt" aarch64-apple-darwin
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Rusted Ring Map</string>
    <key>CFBundleIdentifier</key><string>io.github.z3nghoul.rusted-ring-map</string>
    <key>CFBundleExecutable</key><string>rusted-ring-map</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
# No paid Apple signature, only a local one: without any the system calls the app damaged.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
# No user name or home folder may end up in the program.
if grep -aqF "$HOME" "$app/Contents/MacOS/rusted-ring-map"; then
    echo "private path found in the program" >&2
    exit 1
fi
ditto -c -k --keepParent "$app" "dist/rusted-ring-map-$version-mac.zip"
ls -l dist/*.zip
