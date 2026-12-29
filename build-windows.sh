#!/bin/sh
# Builds dist/windows/TestSandbox and a zip of it (64-bit Intel/AMD) in
# Gallium's build container.
set -eu
cd "$(dirname "$0")"
docker run --rm -v "$PWD":/src -v testsandbox-target:/target \
  -v testsandbox-cargo:/usr/local/cargo/registry -w /src gallium-builder sh -eu -c '
cargo +1.100.1 zigbuild --release --target x86_64-pc-windows-gnu
out=dist/windows/TestSandbox
mkdir -p $out/programs
bin=/target/x86_64-pc-windows-gnu/release
cp $bin/launcher.exe $out/TestSandbox.exe
cp $bin/app.exe $bin/signer.exe $bin/bluetooth.exe $out/programs/'
cd dist/windows
/bin/rm -f TestSandbox-windows.zip
ditto -c -k --norsrc --keepParent TestSandbox TestSandbox-windows.zip
ls -lR TestSandbox TestSandbox-windows.zip
