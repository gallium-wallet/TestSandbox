//! Linux: a box for each program, made of namespaces, without root. The
//! program sees a file system with only what is put there, its own process
//! numbers and shared memory, and (but for the app) a network with nothing
//! in it. The program then locks itself in as well (`src/lock/linux.rs`).
//!
//! In a user namespace of its own an ordinary program may do this; some
//! systems do not allow it. Then the program starts without a box. So it
//! does if its window does not open in the box (`opened`): something there
//! is missing. That counts only before the program is connected to
//! anything, and only if its box has never worked: nobody who takes a
//! program over can crash it out of its box.

use std::ffi::{CString, c_int, c_ulong};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

/// Where the real file system is while the box is made.
const REAL: &str = "/.real";
/// How long a window may take to open, in milliseconds.
const PATIENCE: c_int = 15_000;
/// The X servers of the programs' own: a program and its server.
static SERVERS: Mutex<Vec<(libc::pid_t, Child, PathBuf)>> = Mutex::new(Vec::new());
/// The programs whose box has worked.
static WORKED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

struct Plan {
    network: bool,
    session_bus: bool,
    system_bus: bool,
    drives: bool,
    cards: bool,
    wallets: bool,
    /// Only to test: a box without the window system.
    broken: bool,
}

/// What the box of `programs/<name>` has besides the window system.
fn plan(name: &str) -> Plan {
    let nothing = Plan {
        network: false, session_bus: false, system_bus: false, drives: false, cards: false, wallets: false,
        broken: std::env::var("TESTSANDBOX_BREAK").is_ok_and(|b| b == name),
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
fn enclose(plan: &Plan, folder: &Path, uid: u32, gid: u32, own: Option<&OwnX11>) -> io::Result<()> {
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
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    // On Wayland only the app gets X11, for copying: X11 programs can watch
    // and control each other.
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let x11 = !plan.broken && (!wayland || plan.session_bus);
    if let Some(o) = own {
        show(&PathBuf::from(format!("/tmp/.X11-unix/X{}", o.number)), true)?;
    } else if x11 {
        show(Path::new("/tmp/.X11-unix"), false)?;
    }
    if let Some(r) = runtime.as_ref().filter(|_| !plan.broken) {
        let display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or("wayland-0".into());
        show(&r.join(display), false)?;
    }
    let key = std::env::var_os("XAUTHORITY").map(PathBuf::from);
    let key = key.or_else(|| Some(std::env::home_dir()?.join(".Xauthority")));
    if let Some(k) = key.filter(|k| x11 && k.is_absolute()) {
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

/// An X server just for one program, shown as a window of the real one. On
/// X11 all programs can watch and control each other; in here there is
/// nobody else. The signer stays on the real one, out of the others' reach.
struct OwnX11 {
    server: Child,
    number: String,
    key: PathBuf,
}

/// A number no X server uses. Left to choose, Xephyr takes one in use, and
/// its socket's place: "-nolisten local" keeps it from noticing.
fn free_number() -> io::Result<u32> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixStream};
    let used = |n: &u32| {
        let socket = format!("/tmp/.X11-unix/X{n}");
        fs::symlink_metadata(&socket).is_ok()
            || fs::symlink_metadata(format!("/tmp/.X{n}-lock")).is_ok()
            || SocketAddr::from_abstract_name(&socket).and_then(|a| UnixStream::connect_addr(&a)).is_ok()
    };
    (90..200).find(|n| !used(n)).ok_or_else(|| io::Error::other("no free number"))
}

/// Only on X11, and if Xephyr is installed; TESTSANDBOX_NO_OWN_X11=1 leaves
/// it out, to compare.
fn own_x11(name: &str) -> io::Result<Option<OwnX11>> {
    let set = |v: &str| std::env::var_os(v).is_some();
    let xephyr = Path::new("/usr/bin/Xephyr");
    if name == "signer" || !set("DISPLAY") || set("WAYLAND_DISPLAY") || set("TESTSANDBOX_NO_OWN_X11") || !xephyr.exists() {
        return Ok(None);
    }
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else { return Ok(None) };

    // The key to it, in the format of .Xauthority: for any address and number.
    let mut secret = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut secret)?;
    let mut entry = vec![0xff, 0xff, 0, 0, 0, 0];
    for part in [&b"MIT-MAGIC-COOKIE-1"[..], &secret[..]] {
        entry.extend((part.len() as u16).to_be_bytes());
        entry.extend(part);
    }
    let key = PathBuf::from(runtime).join(format!("testsandbox-x11-{}-{name}", std::process::id()));
    let _ = fs::remove_file(&key);
    fs::File::options().write(true).create_new(true).mode(0o600).open(&key)?.write_all(&entry)?;

    let (says, say) = io::pipe()?;
    // No socket without a file, which any box with the network could reach.
    let number = free_number()?;
    let server = Command::new(xephyr)
        .arg(format!(":{number}"))
        .args(["-displayfd", "1", "-screen", "380x790", "-noreset", "-nolisten", "tcp", "-nolisten", "local"])
        .args(["-title", if name == "app" { "Test App" } else { "Test Bluetooth" }, "-auth"])
        .arg(&key)
        .stdin(Stdio::null())
        .stdout(say)
        .spawn()?;
    let mut own = OwnX11 { server, number: String::new(), key };
    // It writes its number once it is ready, or ends.
    let mut p = libc::pollfd { fd: says.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one descriptor to wait for.
    if unsafe { libc::poll(&mut p, 1, PATIENCE) } == 1 {
        let mut line = String::new();
        BufReader::new(says).read_line(&mut line)?;
        own.number = line.trim().into();
    }
    if own.number != number.to_string() {
        own.end();
        return Err(io::Error::other("Xephyr did not start"));
    }
    Ok(Some(own))
}

impl OwnX11 {
    fn end(mut self) {
        end_server(&mut self.server, &self.key);
    }
}

fn end_server(server: &mut Child, key: &Path) {
    // Asked to end, it removes its socket; after two seconds it has to.
    // SAFETY: our own child, not yet reaped.
    unsafe { libc::kill(server.id() as libc::pid_t, libc::SIGTERM) };
    for _ in 0..100 {
        if !matches!(server.try_wait(), Ok(None)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = server.kill();
    let _ = server.wait();
    let _ = fs::remove_file(key);
}

/// A program has ended: its X server too.
pub fn ended(pid: libc::pid_t) {
    if let Ok(mut all) = SERVERS.lock() {
        all.retain_mut(|(program, server, key)| {
            if *program == pid {
                end_server(server, key);
            }
            *program != pid
        });
    }
}

/// Starts a program in its box and waits for its window. An error: it is
/// not running, and may be started without a box.
pub fn spawn(exe: &Path, stdin: &OwnedFd, stdout: Option<&OwnedFd>) -> io::Result<libc::pid_t> {
    let (says, say) = io::pipe()?;
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let own = own_x11(name).unwrap_or_else(|e| {
        eprintln!("launcher: no X server of its own for {name}: {e}");
        None
    });
    let pid = match start(exe, stdin, stdout, &say, own.as_ref()) {
        Ok(pid) => pid,
        Err(e) => {
            if let Some(o) = own {
                o.end();
            }
            return Err(e);
        }
    };
    if let (Some(o), Ok(mut all)) = (own, SERVERS.lock()) {
        eprintln!("launcher: {name} has an X server of its own, :{}", o.number);
        all.push((pid, o.server, o.key));
    }
    drop(say);
    let mut worked = WORKED.lock().map_err(|_| io::Error::other("lock"))?;
    if opened(&says) {
        if !worked.iter().any(|w| w == exe) {
            worked.push(exe.into());
        }
    } else if !worked.iter().any(|w| w == exe) {
        // SAFETY: our own child, not yet reaped.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            libc::waitpid(pid, std::ptr::null_mut(), 0);
        }
        ended(pid);
        return Err(io::Error::other("its window did not open in it"));
    }
    Ok(pid)
}

/// Waits for the one byte a program sends when its window is open. The
/// launcher reads nothing else of the programs'.
fn opened(says: &io::PipeReader) -> bool {
    let mut p = libc::pollfd { fd: says.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one descriptor to wait for.
    let ready = unsafe { libc::poll(&mut p, 1, PATIENCE) } == 1;
    let mut byte = [0];
    let mut says = says;
    ready && says.read(&mut byte).is_ok_and(|n| n == 1)
}

fn start(exe: &Path, stdin: &OwnedFd, stdout: Option<&OwnedFd>, opened: &io::PipeWriter, own: Option<&OwnX11>) -> io::Result<libc::pid_t> {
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

    command.env("TESTSANDBOX_OPENED", opened.as_raw_fd().to_string());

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
        if let Some(o) = own {
            // SAFETY: one thread; and the program starts with these.
            unsafe {
                std::env::set_var("TESTSANDBOX_REAL_X11", std::env::var_os("DISPLAY").unwrap_or_default());
                std::env::set_var("DISPLAY", format!(":{}", o.number));
                std::env::set_var("XAUTHORITY", &o.key);
            }
        }
        let e = match enclose(&plan, folder, uid, gid, own) {
            Ok(()) => {
                // SAFETY: an open descriptor, to stay open in the program.
                unsafe { libc::fcntl(opened.as_raw_fd(), libc::F_SETFD, 0) };
                command.exec()
            }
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
