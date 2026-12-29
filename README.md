# TestSandbox

A tiny trial of a launcher that starts three programs, each in its own
sandbox, and connects them with pipes, on macOS and Windows. Nothing real
in it: the wallet file is a pretend one, and Bluetooth has no radio code.
Made to try out a design for the Bitcoin wallet Gallium.

    sh build.sh                    builds dist/TestSandbox.app (needs Docker
                                   and the image gallium-builder, made
                                   from Gallium's Dockerfile)
    open dist/TestSandbox.app
    TESTSANDBOX_TEST=1 dist/TestSandbox.app/Contents/MacOS/launcher
                                   uses itself for 12 seconds and logs it

    sh build-windows.sh            builds dist/windows/TestSandbox-windows.zip:
                                   unpack, run TestSandbox.exe, read log.txt

On Windows the launcher makes an AppContainer for each program (removed
again at the end), lets them read `programs`, and the signer use `wallets`.
Its test connects to 1.1.1.1:443, sending nothing.

- `src/launcher/`: starts, connects, replaces what ends. No window.
- `src/bin/app.rs`: the only one with the internet; passes texts on.
- `src/bin/signer.rs`, `src/bin/bluetooth.rs`: `src/helper.rs`, locked in
  differently.
- `src/lock/`: the sandboxes, and trying out what they allow.
- `src/wire.rs`: texts over a pipe; taking pipes from the launcher.
