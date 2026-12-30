# Security Analysis of TestSandbox Sandboxing Setups

This document analyzes the security architecture and sandbox configurations of TestSandbox across Linux (AppArmor, SELinux, namespaces, Landlock, seccomp), macOS (Seatbelt), and Windows (AppContainers). It identifies structural weaknesses, design gaps, and bypass vectors in the setups ranked as secure in the README.

---

## Executive Summary

The core security premise of TestSandbox is privilege separation:
- **App:** Has network access, must not access wallet files or keys.
- **Signer:** Has access to wallet files and hardware devices, must have no network access.
- **Bluetooth:** Has access to Bluetooth services, no network or wallet access.
- **Launcher:** Unprivileged supervisor setting up sandboxes and passing IPC pipes.

While the defense-in-depth model (namespaces + MAC policy + Landlock + Seccomp) demonstrates good awareness of Linux primitives, several critical security boundaries remain porous or rely on assumptions that do not hold against sophisticated attackers.

---

## 1. Setup 1: Linux (Ubuntu / Fedora, Policy + Boxes, Wayland)

The README ranks this setup as **🥇 1 (Most Secure)**, stating *"What is left open: Nothing we tried"*. However, several architectural holes exist:

### 1.1 Unconfined Session D-Bus on Fedora (SELinux)
- **Mechanism:** In `policy/testsandbox.cil`, `testsandbox_desktop` (assigned to `testsandbox_app_t`) is granted permission to communicate with any unconfined D-Bus service:
  ```cil
  (allow testsandbox_desktop unconfined_dbusd_t (dbus (send_msg)))
  (allow testsandbox_desktop unconfined_t (dbus (send_msg)))
  (allow unconfined_t testsandbox_desktop (dbus (send_msg)))
  ```
- **Vulnerability:** Unlike AppArmor (which implements path/interface filtering), SELinux D-Bus mediation in targeted policy only verifies process context domains. On a typical Fedora desktop, almost all user-session daemons (`xdg-desktop-portal`, `gnome-shell`, background services, media engines) run as `unconfined_t`.
- **Impact:** An attacker who compromises `app` cannot start services via `systemd1` directly, but can interact with desktop portal interfaces (such as `org.freedesktop.portal.OpenURI`, `FileChooser`, or desktop session management) or other desktop services on the session bus, creating sandbox escape or command execution vectors.

### 1.2 AT-SPI Accessibility Bus Exposure on Ubuntu (AppArmor)
- **Mechanism:** In `policy/testsandbox.apparmor`, the `testsandbox-app` profile permits access to the accessibility bus:
  ```apparmor
  include <abstractions/dbus-accessibility>
  owner @{run}/user/*/at-spi/bus* rw,
  dbus send bus=session path=/org/a11y/bus peer=(name=org.a11y.Bus),
  ```
- **Vulnerability:** AT-SPI is designed for assistive technologies (screen readers, input tools) and intentionally bypasses Wayland's client-to-client isolation.
- **Impact:** Any client connected to AT-SPI can query the visual widget tree, read text from other GUI windows on the desktop, register global key event listeners (keylogging), and inject simulated input events. If the user runs other sensitive applications, or if any component connects to the accessibility bus, `app` can spy on or drive user interaction.

### 1.3 Wayland Socket Sharing Without Security Contexts (`wp_security_context_manager_v1`)
- **Mechanism:** In `src/launcher/boxes.rs`, the Wayland display socket is directly bind-mounted into the sandbox:
  ```rust
  let display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or("wayland-0".into());
  show(&r.join(display), false)?;
  ```
- **Vulnerability:** Wayland compositors (such as KDE KWin, wlroots, Sway) support protocols that are unprivileged by default unless restricted by Wayland security contexts (`wp_security_context_manager_v1`). Examples include:
  - `ext-foreign-toplevel-list` (listing all desktop windows and their state).
  - `wlr-virtual-keyboard` / `wlr-virtual-pointer` (synthetic input injection).
  - `wlr-screencopy` / `export-dmabuf` (screen capture).
  - Wayland clipboard data offers (`wl_data_device_manager`).
- **Impact:** Without creating isolated Wayland proxy sockets or using `wp_security_context_manager_v1`, a compromised `app` may be able to monitor window focus, read clipboard data when active, or inject input depending on compositor implementation.

### 1.4 Overprivileged `/dev` Exposure in Linux Boxes
- **Mechanism:** In `src/launcher/boxes.rs`, line 146:
  ```rust
  show(Path::new("/dev"), true)?;
  ```
  And in `src/lock/linux.rs`:
  ```rust
  rules.allow(Path::new("/dev"), READ | WRITE_FILE | TRUNCATE)?;
  ```
- **Vulnerability:** `/dev` is recursively bind-mounted with write permissions into all sandbox boxes, and Landlock explicitly permits read/write to all of `/dev`.
- **Impact:**
  - If the launcher is invoked from an interactive terminal, the controlling pseudo-terminal (`/dev/pts/*`) is accessible inside `/dev`. Seccomp does not filter `ioctl`. On systems where `TIOCSTI` is not disabled (`legacy_tiocsti`), an attacker can use `ioctl(fd, TIOCSTI, ...)` to push commands into the user's terminal buffer, escaping the sandbox once the program exits.
  - Direct access to device nodes (DRM/KMS render nodes, shared memory devices, input subsystem interfaces) significantly widens kernel attack surface.

### 1.5 App Box Configured with Drive Access
- **Mechanism:** In `src/launcher/boxes.rs`:
  ```rust
  "app" => Plan { network: true, session_bus: true, drives: true, ..nothing },
  ```
- **Vulnerability:** The box plan grants `app` access to `/media`, `/run/media`, and `/mnt`.
- **Impact:** If the MAC policy is disabled or removed (or on distributions relying primarily on boxes, or if AppArmor rules are modified), a compromised `app` can directly read and exfiltrate wallet backups or private key files stored on removable USB drives.

---

## 2. Setup 2: Linux (Ubuntu / Fedora, Policy Only, No Boxes, Wayland)

Ranked as **🥈 2**, this setup omits namespaces and relies entirely on AppArmor/SELinux + Landlock + Seccomp.

### 2.1 Landlock Does Not Restrict File Reads for Signer
- **Mechanism:** In `src/lock/linux.rs`:
  ```rust
  let rules = Rules::new(role != Role::Signer)?;
  ```
  When `role == Role::Signer`, `reads = false` is passed to `Rules::new`.
- **Vulnerability:** In Landlock, if an access right (e.g., `LANDLOCK_ACCESS_FS_READ_FILE`, `LANDLOCK_ACCESS_FS_READ_DIR`) is omitted from the handled mask, Landlock **does not restrict that right at all**.
- **Impact:** Landlock imposes zero read restrictions on `signer`. Without mount namespaces, `signer` relies solely on AppArmor/SELinux to prevent reading other files on the system (e.g., in `/tmp` or user directories). In Fedora SELinux (`testsandbox.cil`), `user_tmp_t` read is permitted to all sandbox domains, allowing `signer` to read any user files located in `/tmp`.

### 2.2 Shared Process Space and Signals
- Without PID and mount namespaces, all three programs share the same host user UID and PID namespace. While Seccomp blocks `execve` and `prctl(PR_SET_DUMPABLE, 0)` is set after startup, any delay or window before `lock()` runs exposes process information and `/proc` entries to other user-level tools.

---

## 3. Setup 3: Linux (Ubuntu, Policy + Boxes, X11 with Separate Xephyr Servers)

Ranked as **🥉 3**, this setup launches nested Xephyr X servers for `app` and `bluetooth` to mitigate X11's lack of input/output isolation.

### 3.1 Unconfined Host Programs Can Hijack the Signer's Real X11 Window
- As acknowledged in the README, `signer` is placed on the host's real X11 display (`:0`).
- Any ordinary, unconfined desktop application (browser, chat client, utility) running under the user session can capture keys, inspect pixels, and inject keystrokes into `signer`'s window using standard X11 core protocol or XTEST extensions.

### 3.2 Xephyr Attack Surface
- Xephyr runs nested inside the user session, communicating with the host X server and DRI/Mesa drivers. Vulnerabilities in X server protocol parsing, shared memory extensions (`MIT-SHM`), or OpenGL drivers within the Xephyr boundary provide local privilege escalation and sandbox breakout paths.

---

## 4. Setup 4: macOS (Seatbelt / Sandbox)

Ranked **4th**, macOS uses in-process `sandbox_init` profiles.

### 4.1 Incomplete Read Denials in `APP` Seatbelt Profile
- **Mechanism:** In `src/lock/macos.rs`:
  ```scheme
  (deny file-read-data (subpath "@HOME@") (subpath "@WALLETS@"))
  ```
- **Vulnerability:** `file-read-data` only restricts reading raw file content. It does **not** deny:
  - `file-read-metadata` (checking file existence, timestamps, permissions, file sizes).
  - `file-read-xattr` (reading extended attributes, quarantine flags, metadata tags).
  - Directory enumeration via `file-read-metadata`.
- **Impact:** An attacker can perform reconnaissance on the user's home folder and wallet directories, identifying installed applications, wallet filenames, and usage patterns.

### 4.2 Firmlink / Path Canonicalization Inconsistencies
- macOS APFS uses firmlinks (e.g., `/Users` is a firmlink to `/System/Volumes/Data/Users`).
- Seatbelt `subpath` checks match path prefixes. If an application accesses files via `/System/Volumes/Data/...` or relative traversal, rules targeting `/Users/...` can fail to match unless the kernel resolves all firmlink aliases before policy enforcement.

### 4.3 Broad Write Permission to Temporary Directories
- In `APP`:
  ```scheme
  (allow file-write* (subpath "/private/var/folders") (subpath "/dev"))
  ```
- `/private/var/folders` is the system root for per-user temporary and cache folders (`$TMPDIR`).
- Because `app` has write access across `/private/var/folders`, any temporary files or sockets created by other components in `$TMPDIR` can be modified or overwritten by `app`.

### 4.4 Unrestricted Mach Lookup and WindowServer IPC
- The `APP` profile specifies `(allow default)`, meaning all Mach services and IPC mechanisms not explicitly denied remain open.
- Specifically, `app` can access pasteboard servers (`com.apple.pboard`), window server connections, distributed notifications, and other system daemons, enabling clipboard monitoring and cross-process data leakage.

---

## 5. Setup 5: Windows (AppContainers)

Ranked **5th**, Windows isolates programs via low-integrity AppContainer profiles and process creation attribute lists.

### 5.1 Same-Desktop Window Messaging and UI Attacks
- **Mechanism:** In `src/launcher/windows.rs`, `app.exe`, `signer.exe`, and `bluetooth.exe` are spawned in the current user's session and desktop (`winsta0\default`).
- **Vulnerability:** Windows User Interface Privilege Isolation (UIPI) isolates integrity levels (e.g., Low cannot send messages to Medium/High). However:
  - All three programs run at the **same Low integrity level** (`AppContainer`).
  - Processes at the same integrity level on the same desktop can locate each other's windows (`FindWindow`), send/post window messages, inspect window hierarchies, and access shared clipboard state.
- **Impact:** A compromised `app` process can interact with `signer`'s window messages or read sensitive transaction data/keys from the clipboard.

### 5.2 Medium-Integrity Processes Have Full Access to Signer Memory
- As demonstrated in `log.txt`:
  ```
  launcher: a program without a sandbox CAN open the signer's memory
  ```
- AppContainers protect the system from the sandboxed process; they do not protect the sandboxed process from other unconfined user processes. Any standard non-sandboxed malware on the PC can call `OpenProcess(PROCESS_VM_READ | PROCESS_VM_WRITE, ...)` and extract private keys directly from `signer.exe`.

### 5.3 Permanent DACL Modification on Wallets Directory
- In `Container::allow`:
  ```rust
  SetEntriesInAclW(1, &entry, old, &mut new);
  SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, ...);
  ```
- While `p.container.forget()` calls `DeleteAppContainerProfile`, it does **not** remove the explicit ACE added to the `wallets` folder DACL. Over time, residual DACL permissions persist on disk.

---

## 6. IPC and Operational Protocol Vulnerabilities

### 6.1 DoS via Process Restart Budget Depletion
- **Mechanism:** In `src/launcher/unix.rs` and `src/launcher/windows.rs`:
  ```rust
  const MAX_RESTARTS: usize = 5;
  ```
  If a helper process ends more than 5 times within 60 seconds, `may_restart()` returns `false` and the launcher permanently refuses to restart it.
- **Vulnerability:** In `src/bin/app.rs`:
  ```rust
  w.on_replace_signer(move || get(&s).to[SIGNER] = None);
  ```
  When `app` drops the write pipe, `signer` encounters EOF and exits (`std::process::exit(0)`).
- **Impact:** A compromised `app` can drop the pipe 6 times in rapid succession, permanently disabling `signer` and triggering a persistent denial of service without requiring user interaction.

### 6.2 Lack of Transaction Verification and UI Binding
- The IPC wire protocol (`src/wire.rs`) passes unauthenticated UTF-8 frames between `app` and `signer`.
- In a production Bitcoin wallet, if the signer relies on user approval displayed in its own window, but the attacker controls the IPC feed from `app`, the attacker can supply deceptive transaction data (e.g., spoofed fee rates, destination address swaps) unless the signer independently parses, validates, and renders all transaction details in a trusted UI path.

---

## Summary Table of Key Findings

| Platform / Setup | Component | Vulnerability / Weakness | Impact |
|---|---|---|---|
| **Linux (Setup 1 & 2)** | Fedora SELinux | Unconfined D-Bus method calls permitted to `unconfined_t` | Desktop portal manipulation, sandbox escape vectors |
| **Linux (Setup 1 & 2)** | Ubuntu AppArmor | AT-SPI Accessibility Bus access granted to App | Keylogging and input injection across desktop windows |
| **Linux (Setup 1)** | Boxes / Namespaces | Host `/dev` recursively bind-mounted with write access | `TIOCSTI` terminal injection, GPU/kernel attack surface |
| **Linux (Setup 1)** | Boxes / Namespaces | Direct bind mount of `$XDG_RUNTIME_DIR/wayland-0` | Potential input injection/snooping on compositors lacking security context |
| **Linux (Setup 2)** | Landlock | `Signer` ruleset handles only `CHANGE`, omitting `READ` | Landlock does not restrict file reading for Signer |
| **Linux (Setup 1)** | Boxes / Namespaces | `app` plan configured with `drives: true` | Access to `/media`, `/mnt` if MAC policy is inactive |
| **macOS (Setup 4)** | Seatbelt | `APP` profile uses `file-read-data` instead of `file-read*` | Metadata leakage and directory enumeration of Home/Wallets |
| **macOS (Setup 4)** | Seatbelt | `APP` has `(allow default)` with write access to `/private/var/folders` | Cross-process temp file tampering, Mach lookup, clipboard access |
| **Windows (Setup 5)** | AppContainer | All processes share `winsta0\default` desktop at Low integrity | Potential cross-window message attacks and clipboard access |
| **Windows (Setup 5)** | AppContainer | Unconfined user processes retain `PROCESS_VM_READ` on Signer | Any user process can read Signer memory and extract keys |
| **All Platforms** | Launcher IPC | `MAX_RESTARTS = 5` per minute rate limit | Malicious App can force Signer restart 6 times to permanently DoS it |
