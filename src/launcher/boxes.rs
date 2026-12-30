//! Linux: a box for each program, made of namespaces, without root. The
//! program sees a file system with only what is put there, its own process
//! numbers and shared memory, and (but for the app) a network with nothing
//! in it. The program then locks itself in as well (`src/lock/linux.rs`).
//!
//! In a user namespace of its own an ordinary program may do this; some
//! systems do not allow it. Then the program starts without a box.

use std::ffi::{CString, c_int, c_ulong};
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the real file system is while the box is made.
const REAL: &str = "/.real";

struct Plan {
    network: bool,
    session_bus: bool,
    system_bus: bool,
    drives: bool,
    cards: bool,
    wallets: bool,
}

/// What the box of `programs/<name>` has besides the window system.
fn plan(name: &str) -> Plan {
    let nothing = Plan {
        network: false, session_bus: false, system_bus: false, drives: false, cards: false, wallets: false,
    };
    match name {
        "app" => Plan { network: true, session_bus: true, drives: true, ..nothing },
        "signer" => Plan { drives: true, cards: true, wallets: true, ..nothing },
        "bluetooth" => Plan { system_bus: true, ..nothing },
        _ => nothing,
    }
}

fn done(what: &str, rc: libc::c_long) -> io::Result<libc::c_long> {
    if rc >= 0 {
        return Ok(rc);
    }
    let e = io::Error::last_os_error();
    Err(io::Error::new(e.kind(), format!("{what}: {e}")))
}

fn text(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other)
}

fn mount(from: &Path, to: &Path, kind: &str, flags: c_ulong, options: &str) -> io::Result<()> {
    let (from_c, to_c) = (text(from)?, text(to)?);
    let (kind, options) = (CString::new(kind)?, CString::new(options)?);
    // SAFETY: four strings that outlive the call.
    let rc = unsafe {
        libc::mount(from_c.as_ptr(), to_c.as_ptr(), kind.as_ptr(), flags, options.as_ptr().cast())
    };
    done(&format!("mounting {}", to.display()), rc.into()).map(drop)
}

/// Read-only; `all`: with everything mounted below it.
fn read_only(at: &Path, all: bool) -> io::Result<()> {
    const AT_RECURSIVE: c_int = 0x8000;
    const RDONLY: u64 = 1;
    // struct mount_attr: set, clear, propagation, user namespace
    let attributes = [RDONLY, 0, 0, 0u64];
    let at_c = text(at)?;
    // SAFETY: a string and four numbers, with their size.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_mount_setattr, libc::AT_FDCWD, at_c.as_ptr(),
            if all { AT_RECURSIVE } else { 0 }, attributes.as_ptr(), size_of_val(&attributes),
        )
    };
    done(&format!("making {} read-only", at.display()), rc).map(drop)
}

/// Puts a file or folder of the real system into the box, at the same
/// place; not there: nothing.
fn show(at: &Path, write: bool) -> io::Result<()> {
    let real = Path::new(REAL).join(at.strip_prefix("/").map_err(io::Error::other)?);
    let Ok(m) = fs::symlink_metadata(&real) else { return Ok(()) };
    if let Some(p) = at.parent() {
        fs::create_dir_all(p)?;
    }
    if m.is_symlink() {
        // /bin -> usr/bin
        return symlink(fs::read_link(&real)?, at);
    }
    if m.is_dir() {
        fs::create_dir_all(at)?;
    } else {
        fs::File::create(at)?;
    }
    mount(&real, at, "", libc::MS_BIND | libc::MS_REC, "")?;
    if write { Ok(()) } else { read_only(at, true) }
}

fn empty(at: &str, mode: &str) -> io::Result<()> {
    fs::create_dir_all(at)?;
    mount(Path::new("tmpfs"), Path::new(at), "tmpfs", libc::MS_NOSUID | libc::MS_NODEV, mode)
}

/// In the new process: makes the box around it.
fn enclose(plan: &Plan, folder: &Path, uid: u32, gid: u32) -> io::Result<()> {
    // The same user as outside, and no other.
    fs::write("/proc/self/setgroups", "deny")?;
    fs::write("/proc/self/uid_map", format!("{uid} {uid} 1"))?;
    fs::write("/proc/self/gid_map", format!("{gid} {gid} 1"))?;

    // Drives plugged in later still arrive; nothing goes back out.
    mount(Path::new("none"), Path::new("/"), "", libc::MS_SLAVE | libc::MS_REC, "")?;
    // An empty file system becomes the root, with the real one in REAL.
    empty("/tmp", "mode=755")?;
    fs::create_dir(format!("/tmp{REAL}"))?;
    let (new, old) = (text(Path::new("/tmp"))?, text(Path::new(&format!("/tmp{REAL}")))?);
    // SAFETY: two strings.
    done("changing the root", unsafe { libc::syscall(libc::SYS_pivot_root, new.as_ptr(), old.as_ptr()) })?;
    std::env::set_current_dir("/")?;

    for s in [
        "/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc", "/opt", "/nix", "/gnu", "/sys",
        "/run/current-system", "/run/opengl-driver", "/run/udev", "/var/cache/fontconfig",
    ] {
        show(Path::new(s), false)?;
    }
    show(Path::new("/dev"), true)?;
    empty("/dev/shm", "mode=1777")?;
    fs::create_dir_all("/proc")?;
    mount(Path::new("proc"), Path::new("/proc"), "proc", libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, "")?;

    // The window system: X11's sockets and key, Wayland's socket.
    empty("/tmp", "mode=1777")?;
    show(Path::new("/tmp/.X11-unix"), false)?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    if let Some(r) = &runtime {
        let display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or("wayland-0".into());
        show(&r.join(display), false)?;
    }
    let key = std::env::var_os("XAUTHORITY").map(PathBuf::from);
    let key = key.or_else(|| Some(std::env::home_dir()?.join(".Xauthority")));
    if let Some(k) = key.filter(|k| k.is_absolute()) {
        show(&k, false)?;
    }

    if plan.network {
        // Where /etc/resolv.conf points to.
        for s in ["/run/systemd/resolve", "/run/NetworkManager"] {
            show(Path::new(s), false)?;
        }
    }
    if let Some(r) = runtime.filter(|_| plan.session_bus) {
        show(&r.join("bus"), false)?;
    }
    if plan.system_bus {
        show(Path::new("/run/dbus"), false)?;
    }
    if plan.cards {
        show(Path::new("/run/pcscd"), false)?;
    }
    if plan.drives {
        for s in ["/media", "/run/media", "/mnt"] {
            show(Path::new(s), true)?;
        }
    }
    show(&folder.join("programs"), false)?;
    if plan.wallets {
        show(&folder.join("wallets"), true)?;
    }

    let real = text(Path::new(REAL))?;
    // SAFETY: a string.
    done("letting go of the real files", unsafe { libc::umount2(real.as_ptr(), libc::MNT_DETACH) }.into())?;
    fs::remove_dir(REAL)?;
    read_only(Path::new("/"), false)
}

/// Starts a program in its box. An error: nothing was started.
pub fn spawn(exe: &Path, stdin: &OwnedFd, stdout: Option<&OwnedFd>) -> io::Result<libc::pid_t> {
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let folder = exe.ancestors().nth(2).ok_or_else(|| io::Error::other("in no folder"))?;
    let plan = plan(name);
    let mut command = Command::new(exe);
    command.stdin(stdin.try_clone()?);
    if let Some(o) = stdout {
        command.stdout(o.try_clone()?);
    }
    if !plan.session_bus {
        command.env_remove("DBUS_SESSION_BUS_ADDRESS");
    }

    let (mut says, mut say) = io::pipe()?;
    // SAFETY: plain numbers.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let mut flags = libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWPID | libc::CLONE_NEWIPC;
    if !plan.network {
        flags |= libc::CLONE_NEWNET;
    }
    // SAFETY: without a stack and without sharing memory this is fork. The
    // launcher has one thread on Linux, so the child may do anything.
    let pid = done("new namespaces", unsafe {
        libc::syscall(libc::SYS_clone, (flags | libc::SIGCHLD) as c_ulong, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong)
    })? as libc::pid_t;
    if pid == 0 {
        // exec closes `say`, so the launcher reads nothing if all is well.
        let e = match enclose(&plan, folder, uid, gid) {
            Ok(()) => command.exec(),
            Err(e) => e,
        };
        let _ = write!(say, "{e}");
        // SAFETY: ends the child at once, running nothing of the launcher's.
        unsafe { libc::_exit(1) }
    }
    drop(say);
    let mut error = String::new();
    says.read_to_string(&mut error)?;
    if error.is_empty() {
        return Ok(pid);
    }
    // SAFETY: our own child, which is ending.
    unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
    Err(io::Error::other(error))
}

/// Tells the programs what is outside, so that they can say what they no
/// longer see: the launcher's number and namespaces, and which services an
/// ordinary program reaches here.
pub fn describe_outside() {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

    let mut all = format!("launcher={}", std::process::id());
    for n in ["user", "mnt", "net", "pid", "ipc"] {
        if let Ok(id) = fs::read_link(format!("/proc/self/ns/{n}")) {
            all += &format!(",{n}={}", id.display());
        }
    }
    let session = std::env::var_os("XDG_RUNTIME_DIR").map(|r| PathBuf::from(r).join("bus"));
    let system = Some(PathBuf::from("/run/dbus/system_bus_socket"));
    for (what, at) in [("session", session), ("system", system)] {
        if let Some(at) = at.filter(|a| UnixStream::connect(a).is_ok()) {
            all += &format!(",{what}={}", at.display());
        }
    }
    // A socket with a name but no file, as some services have. Never
    // answered; it stays open as long as the launcher runs.
    let name = format!("testsandbox-{}", std::process::id());
    if let Ok(l) = SocketAddr::from_abstract_name(&name).and_then(|a| UnixListener::bind_addr(&a)) {
        std::mem::forget(l);
        all += &format!(",abstract={name}");
    }
    eprintln!("launcher: outside: {all}");
    // SAFETY: the launcher has one thread on Linux.
    unsafe { std::env::set_var("TESTSANDBOX_OUTSIDE", all) };
}
