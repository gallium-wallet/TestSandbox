# TestSandbox

A small experiment for the Bitcoin wallet Gallium: can a wallet be split
into programs that the operating system itself keeps apart, on macOS,
Windows and Linux, while the user just sees normal windows?

It is not a wallet. The wallet file in it is a pretend one, and the
"Bluetooth" program has no radio code.

## The idea

A wallet needs the internet, and it needs your keys. If one program has
both, whoever takes it over through the internet has your keys. So:

- the **app** has the internet, but cannot open the wallet file;
- the **signer** can open the wallet file, but has no internet;
- **Bluetooth** has neither;
- none of them can start other programs.

A small invisible **launcher** starts the three and connects them with
pipes. It keeps no end of those pipes, so it cannot listen in.

    +-----+  pipes  +--------+
    |     | <=====> | signer |      each box: a sandbox of its own
    | app |         +--------+
    |     |  pipes  +-----------+
    |     | <=====> | Bluetooth |
    +-----+         +-----------+

    launcher: started all three, has no window

The signer and Bluetooth are not connected to each other: what they say
goes through the app.

## What you see

Three small windows. Type in one and the others follow, over the pipes.
Each window lists what its program tried once it was locked in, and
whether the system allowed it:

### macOS

Apple silicon.

|                          | App     | Signer  | Bluetooth |
|--------------------------|---------|---------|-----------|
| Internet                 | allowed | blocked | blocked   |
| Pretend wallet file      | blocked | allowed | blocked   |
| Your home folder         | blocked | allowed | blocked   |
| Starting a program       | blocked | blocked | blocked   |

### Windows

A 64-bit Intel/AMD PC.

|                          | App     | Signer  | Bluetooth |
|--------------------------|---------|---------|-----------|
| Internet                 | allowed | blocked | blocked   |
| Pretend wallet file      | blocked | allowed | blocked   |
| Your home folder         | blocked | blocked | blocked   |
| Starting a program       | blocked | blocked | blocked   |
| Another program's memory | blocked | blocked | blocked   |
| A proxy on this computer | blocked | -       | -         |

The app should reach a proxy (Tor, for example): that is not solved yet.

### Linux

Linux 6.12, Debian 13 in a container, X11. Not tried yet: a real desktop,
Wayland, ARM.

|                          | App     | Signer  | Bluetooth |
|--------------------------|---------|---------|-----------|
| Internet                 | allowed | blocked | blocked   |
| Pretend wallet file      | blocked | allowed | blocked   |
| Your home folder         | blocked | allowed | blocked   |
| Writing a file elsewhere | blocked | blocked | blocked   |
| Starting a program       | blocked | blocked | blocked   |
| Another program's memory | blocked | blocked | blocked   |

## Replacing and closing

"Replace" in the app closes a pipe: that program ends, and the launcher
starts a new one with new pipes. Closing the app ends everything.

## How each system does it

- **macOS**: each program puts a Seatbelt sandbox on itself before it does
  anything else, and does not run without it.
- **Windows**: the launcher starts each program in an AppContainer of its
  own, without administrator rights. It lets the three read the folder
  `programs`, and the signer use the folder `wallets`. The AppContainers
  are removed at the end.
- **Linux**: each program locks itself in, with Landlock (which files) and
  seccomp (which system calls), and does not run without them. Linux 5.19
  or newer is needed, with Landlock on.

On Linux a program may still talk to the desktop's services (D-Bus, the
window system), and could ask one of them to act for it. Closing that
takes more than these two locks, such as an AppArmor or SELinux policy.

It does not protect against other programs you run: on Windows an
ordinary program can still open the signer's memory (`log.txt` says so).
On Windows the app cannot reach a proxy such as Tor on the same computer;
its window shows that as "NOT AS PLANNED".

On Windows each program tries to connect to `1.1.1.1:443` to see whether
the internet is blocked, and sends nothing. On macOS and Linux it does not
connect at all.

## Building

Needs Docker and the image `gallium-builder`, made from the Dockerfile in
Gallium's repository. The macOS build is signed on a Mac, for that Mac.

    sh build.sh             dist/TestSandbox.app (Apple silicon)
    sh build-windows.sh     dist/windows/TestSandbox-windows.zip (64-bit
                            Intel/AMD): unpack, run TestSandbox.exe

    sh build-linux.sh       dist/linux/TestSandbox-*.tar.gz (64-bit Intel/AMD
                            and ARM): unpack, run TestSandbox

A run that types and clicks by itself, with a log:

    TESTSANDBOX_TEST=1 dist/TestSandbox.app/Contents/MacOS/launcher

## The code

- `src/launcher/`: starts and connects the programs, replaces what ends.
- `src/bin/app.rs`: the app; passes on what is typed.
- `src/bin/signer.rs`, `src/bin/bluetooth.rs`: both are `src/helper.rs`,
  locked in differently.
- `src/lock/`: the macOS and Linux sandboxes, and trying out what is allowed.
- `src/wire.rs`: texts over a pipe; taking pipes from the launcher.
- `src/ui.rs`: the window.

## License

GPL-3.0-only, see `LICENSE`.
