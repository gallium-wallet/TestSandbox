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

64-bit Intel/AMD, in virtual machines: Debian 13, Fedora 45 and Ubuntu
26.04 (with the profile below), each on X11 (Xvfb) and Wayland (Weston).
Not tried yet: a real desktop, a real graphics card, ARM, USB devices and
card readers in the box.

|                          | App       | Signer    | Bluetooth |
|--------------------------|-----------|-----------|-----------|
| Internet                 | allowed   | blocked   | blocked   |
| Pretend wallet file      | not there | allowed   | not there |
| Your home folder         | not there | not there | not there |
| Writing a file elsewhere | not there | not there | not there |
| Starting a program       | blocked   | blocked   | blocked   |
| The launcher's memory    | not there | not there | not there |
| Seeing the launcher run  | not there | not there | not there |
| Making new namespaces    | blocked   | blocked   | blocked   |
| Session D-Bus            | allowed   | not there | not there |
| System D-Bus             | not there | not there | allowed   |
| Sockets without a file   | allowed   | not there | not there |

"Not there": the program's box does not have it. Each window also shows
the numbers of the namespaces its program is in, and whether each is its
own or the system's. The app shares only the network with the system; the
signer and Bluetooth share nothing.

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
- **Linux**: two layers. The launcher puts each program in a box of its
  own, made of namespaces, without root: its own files (only what it needs
  is put there), network, process numbers and shared memory. Then the
  program locks itself in, with Landlock (which files) and seccomp (which
  system calls), and does not run without those two. Linux 5.19 or newer
  is needed, with Landlock on.

Not every Linux lets an ordinary program make such boxes. Ubuntu 24.04 and
newer does so only with an AppArmor profile: `testsandbox.apparmor` is one,
and says how to install it. Without boxes the programs still run, with
Landlock and seccomp only, and the windows say "NOT AS PLANNED" where that
makes a difference: the signer then reaches D-Bus, and could ask a service
there to act for it. `TESTSANDBOX_NO_BOX=1` leaves the boxes out, to
compare.

What a box does not stop: the app can ask services on the session D-Bus,
and Bluetooth those on the system's, to act for them (all of them, not just
the one it needs). All three reach the window system; on X11 that lets a
program watch and control other windows.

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
- `src/launcher/boxes.rs`: the boxes on Linux.
- `src/lock/`: the macOS and Linux sandboxes, and trying out what is allowed.
- `src/wire.rs`: texts over a pipe; taking pipes from the launcher.
- `src/ui.rs`: the window.

## License

GPL-3.0-only, see `LICENSE`.
