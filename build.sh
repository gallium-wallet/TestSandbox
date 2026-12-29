#!/bin/sh
# Builds dist/TestSandbox.app in Gallium's build container (image
# gallium-builder), signs it for this Mac only.
set -eu
cd "$(dirname "$0")"
docker run --rm -v "$PWD":/src -v testsandbox-target:/target \
  -v testsandbox-cargo:/usr/local/cargo/registry -w /src gallium-builder \
  cargo +1.100.1 zigbuild --release --target aarch64-apple-darwin
docker run --rm -v "$PWD":/src -v testsandbox-target:/target gallium-builder sh -eu -c '
bundle() { # path, name, executable, extra plist lines
  mkdir -p "$1/Contents/MacOS"
  cp "/target/aarch64-apple-darwin/release/$3" "$1/Contents/MacOS/"
  cat >"$1/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>$2</string>
<key>CFBundleIdentifier</key><string>test.sandbox.$3</string>
<key>CFBundleExecutable</key><string>$3</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
${4:-}
</dict></plist>
P
}
out=/src/dist/TestSandbox.app
rm -rf "$out"
bundle "$out" "TestSandbox" launcher "<key>LSUIElement</key><true/>"
bundle "$out/Contents/Helpers/Test App.app" "Test App" app
bundle "$out/Contents/Helpers/Test Signer.app" "Test Signer" signer
bundle "$out/Contents/Helpers/Test Bluetooth.app" "Test Bluetooth" bluetooth
'
for a in "Contents/Helpers/Test App.app" "Contents/Helpers/Test Signer.app" "Contents/Helpers/Test Bluetooth.app" ""; do
  codesign -f -o runtime -s - "dist/TestSandbox.app/$a"
done
ls -l dist/TestSandbox.app/Contents/MacOS dist/TestSandbox.app/Contents/Helpers/*/Contents/MacOS
