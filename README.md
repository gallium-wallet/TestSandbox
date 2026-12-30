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
windows say "NOT AS PLANNED": see "How the systems compare".

Tried in virtual machines: GNOME on Wayland (all four), KDE on Wayland
(Arch), XFCE on X11 (Ubuntu). Not tried yet: a real graphics card, ARM, USB
devices, cameras and card readers in the box.

## How the systems compare

What could a program do here if someone took it over? From the most to the
least secure:

| Place | Setup | What is left open |
|---|---|---|
| 🥇 1 | **Ubuntu or Fedora, policy and boxes, Wayland** | Nothing we tried |
| 🥈 2 | Ubuntu or Fedora, policy, no boxes, Wayland | Nothing in the table, but one layer fewer |
| 🥉 3 | Ubuntu, policy and boxes, X11 with servers of their own | Nothing to the three, but other programs you run can work the signer's window |
| 4 | macOS | The signer reads your home folder; less was tried |
| 5 | Windows, AppContainers | Any ordinary program can read the signer's memory; less was tried |
| 6 | Debian or Arch, boxes, Wayland (policy or not); Fedora without the policy; Arch with the policy and no boxes | The app can start programs outside its sandbox |
| 7 | The same on X11 with servers of their own | The same, and as in 3 |
| 8 | No boxes, Wayland: Ubuntu, Fedora and Arch without the policy, Debian always | The app and the signer can both start programs outside |
| 9 | Ubuntu or Fedora, policy, plain X11 | The app can work the signer's window |
| 10 | Plain X11: Debian or Arch with boxes, Arch with only the policy, Fedora with only boxes | That, and starting programs outside |
| 11 | Plain X11, no boxes: Ubuntu, Fedora and Arch without the policy, Debian always | Everything in the table |

In short:

- **Wayland matters most.** On plain X11 a hacked app can type and click in
  the signer, so it could approve its own payment. No policy or box helps.
- **Then the policy**, but only Ubuntu's and Fedora's also stop the app from
  starting programs over D-Bus.
- **Then the boxes.** They work on all four, and keep the signer from D-Bus
  where the policy cannot. Ubuntu needs the policy to make them.

The order is a judgement: working the signer's window counts as worst, then
the signer getting out, then the app getting out. macOS and Windows are
placed with less certainty, as fewer things were tried there.

### Every combination

✅ closed, ❌ open, ? not tried, empty: does not apply. "Policy" is AppArmor or
SELinux (`policy/`), "Boxes" are the namespaces, "own servers" is an X server
for each of the app and Bluetooth.

| Place | System | Policy | Boxes | Screen | App starts programs outside | App works the signer's window | Signer reaches D-Bus | Signer reads your home folder | Bluetooth asks other services | Bluetooth works the signer's window |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Ubuntu 26.04 | yes | yes | Wayland | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| 1 | Fedora 45 | yes | yes | Wayland | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| 2 | Ubuntu 26.04 | yes | - | Wayland | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| 2 | Fedora 45 | yes | - | Wayland | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| 3 | Ubuntu 26.04 | yes | yes | X11, own servers | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| 4 | macOS | Seatbelt |  |  | ? | ? |  | ❌ | ? | ? |
| 5 | Windows | AppContainers |  |  | ? | ? |  | ✅ | ? | ? |
| 6 | Fedora 45 | - | yes | Wayland | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 6 | Debian 13 | yes | yes | Wayland | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 6 | Debian 13 | - | yes | Wayland | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 6 | Arch | yes | yes | Wayland | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 6 | Arch | yes | - | Wayland | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 6 | Arch | - | yes | Wayland | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 7 | Fedora 45 | - | yes | X11, own servers | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 7 | Debian 13 | yes | yes | X11, own servers | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 7 | Debian 13 | - | yes | X11, own servers | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 7 | Arch | yes | yes | X11, own servers | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 7 | Arch | - | yes | X11, own servers | ❌ | ✅ | ✅ | ✅ | ❌ | ✅ |
| 8 | Ubuntu 26.04 | - | - | Wayland | ❌ | ✅ | ❌ | ❌ | ❌ | ✅ |
| 8 | Fedora 45 | - | - | Wayland | ❌ | ✅ | ❌ | ❌ | ❌ | ✅ |
| 8 | Debian 13 | yes | - | Wayland | ❌ | ✅ | ❌ | ✅ | ❌ | ✅ |
| 8 | Debian 13 | - | - | Wayland | ❌ | ✅ | ❌ | ❌ | ❌ | ✅ |
| 8 | Arch | - | - | Wayland | ❌ | ✅ | ❌ | ❌ | ❌ | ✅ |
| 9 | Ubuntu 26.04 | yes | yes | X11 | ✅ | ❌ | ✅ | ✅ | ✅ | ❌ |
| 9 | Ubuntu 26.04 | yes | - | X11 | ✅ | ❌ | ✅ | ✅ | ✅ | ❌ |
| 9 | Fedora 45 | yes | yes | X11 | ✅ | ❌ | ✅ | ✅ | ✅ | ❌ |
| 9 | Fedora 45 | yes | - | X11 | ✅ | ❌ | ✅ | ✅ | ✅ | ❌ |
| 10 | Fedora 45 | - | yes | X11 | ❌ | ❌ | ✅ | ✅ | ❌ | ❌ |
| 10 | Debian 13 | yes | yes | X11 | ❌ | ❌ | ✅ | ✅ | ❌ | ❌ |
| 10 | Debian 13 | - | yes | X11 | ❌ | ❌ | ✅ | ✅ | ❌ | ❌ |
| 10 | Arch | yes | yes | X11 | ❌ | ❌ | ✅ | ✅ | ❌ | ❌ |
| 10 | Arch | yes | - | X11 | ❌ | ❌ | ✅ | ✅ | ❌ | ❌ |
| 10 | Arch | - | yes | X11 | ❌ | ❌ | ✅ | ✅ | ❌ | ❌ |
| 11 | Ubuntu 26.04 | - | - | X11 | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| 11 | Fedora 45 | - | - | X11 | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| 11 | Debian 13 | yes | - | X11 | ❌ | ❌ | ❌ | ✅ | ❌ | ❌ |
| 11 | Debian 13 | - | - | X11 | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |
| 11 | Arch | - | - | X11 | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ |

The same everywhere, macOS and Windows included: only the app has the
internet, only the signer opens the wallet file, and none of the three can
start a program itself.

How this was found: each Linux row is a run of the three programs, 40 in
all, in virtual machines without a desktop (Xvfb and Weston). Those that
come out the same are one row: on Ubuntu without the policy, boxes cannot be
made; on Fedora, the policy does not allow the X servers. "Starts programs"
means that the user's systemd accepted the request; the test asks for a
service that does not exist. "Works the window" means that the X server
lets it see the screen, read keys and press them.

What the table does not show: an app that gets out of its sandbox is an
ordinary program of yours, which can read the wallet file. Even in first
place the app may still talk to the desktop's own programs, over D-Bus on
Fedora and the accessibility bus on Ubuntu. All of Linux's layers rest on
one kernel. And nothing here protects against someone who has your password
or takes over the whole computer.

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
