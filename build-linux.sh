#!/bin/sh
# Builds dist/linux/TestSandbox-<processor>.tar.gz (glibc 2.17 or newer) in
# Gallium's build container. ARCHS=x86_64: only that one.
set -eu
cd "$(dirname "$0")"
docker run --rm -e ARCHS="${ARCHS:-x86_64 aarch64}" -v "$PWD":/src -v testsandbox-target:/target \
  -v testsandbox-cargo:/usr/local/cargo/registry -w /src gallium-builder sh -eu -c '
for a in $ARCHS; do
  cargo +1.100.1 zigbuild --release --target $a-unknown-linux-gnu.2.17
  out=dist/linux/$a/TestSandbox
  bin=/target/$a-unknown-linux-gnu/release
  mkdir -p $out/programs
  cp $bin/launcher $out/TestSandbox
  cp $bin/app $bin/signer $bin/bluetooth $out/programs/
  mkdir -p $out/policy
  cp policy/* $out/policy/
  tar -C dist/linux/$a --owner=0 --group=0 --exclude=wallets -czf dist/linux/TestSandbox-$a.tar.gz TestSandbox
done
ls -l dist/linux/*.tar.gz'
