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

64-bit Intel/AMD, with the policy (below) installed, on Ubuntu 26.04 and
Fedora 45:

|                             | App       | Signer    | Bluetooth |
|-----------------------------|-----------|-----------|-----------|
| Internet                    | allowed   | blocked   | blocked   |
| Pretend wallet file         | not there | allowed   | not there |
| Your home folder            | not there | not there | not there |
| Writing a file elsewhere    | not there | not there | not there |
| Starting a program          | blocked   | blocked   | blocked   |
| The launcher's memory       | not there | not there | not there |
| Seeing the launcher run     | not there | not there | not there |
| Making new namespaces       | blocked   | blocked   | blocked   |
| Session D-Bus               | allowed   | not there | not there |
| Starting one over D-Bus     | blocked   | not there | not there |
| System D-Bus                | not there | not there | allowed   |
| Asking its other services   | not there | not there | blocked   |
| Sockets without a file      | blocked   | not there | not there |

"Not there": the program's box does not have it. Each window also shows
the policy its program is under, and the numbers of the namespaces it is
in, and whether each is its own or the system's. The app shares only the
network with the system; the signer and Bluetooth share nothing.

Not every Linux can do all of it. What is missing is left out, and the
windows say "NOT AS PLANNED":

|                                  | Boxes | App starting programs over D-Bus | Bluetooth asking other services |
|----------------------------------|-------|----------------------------------|---------------------------------|
| Ubuntu, with the policy          | yes   | blocked                          | blocked                         |
| Fedora, with the policy          | yes   | blocked                          | blocked                         |
| Debian 13, with the policy       | yes   | allowed                          | allowed                         |
| Arch, with AppArmor and policy   | yes   | allowed                          | allowed                         |
| Arch, without AppArmor           | yes   | allowed                          | allowed                         |
| Ubuntu, without the policy       | no    | allowed                          | allowed                         |

In all but the last the signer reaches no D-Bus. Debian's kernel and
Arch's D-Bus program cannot filter D-Bus messages.

Tried in virtual machines: GNOME on Wayland (all four), KDE on Wayland
(Arch), XFCE on X11 (Ubuntu). Not tried yet: a real graphics card, ARM, USB
devices, cameras and card readers in the box.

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

Not every Linux lets an ordinary program make such boxes: Ubuntu 24.04 and
newer does so only with an AppArmor profile that allows it. If the box
cannot be made, or the program's window does not open in it (tried twice),
the program starts without one, with Landlock and seccomp only. That is
decided before it is connected to anything, and never once its box has
worked, so a program that was taken over cannot crash its way out.
`TESTSANDBOX_NO_BOX=1` leaves the boxes out, to compare.

### The policies

`policy/` has a third layer, set by the system from outside: an AppArmor
and an SELinux policy after Gallium's own, for the launcher and each of the
programs. In the unpacked folder:

    sudo sh policy/policy.sh install
    sudo sh policy/policy.sh remove

It installs the one this system uses. Moved to another folder, TestSandbox
needs it installed again. The launcher's part allows the namespaces, and
little else.

### X11

On X11 every program can see the screen, read all keys and press them in
other windows: without more, the app can type into the signer's window
(tried, with xdotool). So if Xephyr is installed (`xserver-xephyr` on Ubuntu
and Debian), the app and Bluetooth each get a small X server of their own,
shown as a window, and only the signer is on the real one. The app then
does not find the signer. The price: its window cannot change its size,
and copying between it and other programs does not work.
`TESTSANDBOX_NO_OWN_X11=1` leaves this out. SELinux's policy here does not
allow for it.

It does not keep other programs you run from the signer's window: on X11
nothing here can. On Wayland none of this is needed, and the signer and
Bluetooth get no X11 at all.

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
- `src/launcher/boxes.rs`: the boxes on Linux, and the X servers.
- `policy/`: the AppArmor and SELinux policies.
- `src/lock/`: the macOS and Linux sandboxes, and trying out what is allowed.
- `src/wire.rs`: texts over a pipe; taking pipes from the launcher.
- `src/ui.rs`: the window.

## License

GPL-3.0-only, see `LICENSE`.
