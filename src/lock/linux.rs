//! Linux: each program locks itself in, with Landlock (which files) and
//! seccomp (which system calls). Taken from Gallium's own (`crates/harden`).
//! Before that the launcher has put it in a box (`src/launcher/boxes.rs`),
//! where the system allows it; this shows and tries both.

use std::ffi::c_ulong;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::UdpSocket;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::{Role, Tried, tried};

fn done(what: &str, rc: libc::c_long) -> io::Result<libc::c_long> {
    if rc >= 0 {
        return Ok(rc);
    }
    let e = io::Error::last_os_error();
    Err(io::Error::new(e.kind(), format!("{what}: {e}")))
}

// ---------------------------------------------------------------- files

// LANDLOCK_ACCESS_FS_*
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const REMOVE_DIR: u64 = 1 << 4;
const REMOVE_FILE: u64 = 1 << 5;
const MAKE_DIR: u64 = 1 << 7;
const MAKE_REG: u64 = 1 << 8;
/// Since kernel 6.2; before that, emptying a file is never refused.
const TRUNCATE: u64 = 1 << 14;
/// WRITE_FILE, and all kinds of removing, making and moving (bits 4 to 13).
const CHANGE: u64 = WRITE_FILE | 0x3ff0;
const READ: u64 = READ_FILE | READ_DIR;
const OWN: u64 = READ | WRITE_FILE | REMOVE_DIR | REMOVE_FILE | MAKE_DIR | MAKE_REG | TRUNCATE;

/// What the libraries, fonts and the graphics driver are read from.
const SYSTEM: [&str; 14] = [
    "/bin", "/etc", "/gnu", "/lib", "/lib32", "/lib64", "/nix", "/opt", "/proc",
    "/run/current-system", "/run/opengl-driver", "/sys", "/usr", "/var/cache/fontconfig",
];

/// `struct landlock_path_beneath_attr`
#[repr(C, packed)]
struct Beneath {
    access: u64,
    folder: i32,
}

struct Rules {
    fd: OwnedFd,
    handled: u64,
}

impl Rules {
    /// Rules that refuse every change to files, and reading too if `reads`,
    /// but for what is allowed next.
    fn new(reads: bool) -> io::Result<Rules> {
        // SAFETY: with flag 1 (version) the kernel takes no attribute.
        let version = done("this kernel has no Landlock, or it is off", unsafe {
            libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<u64>(), 0usize, 1 as c_ulong)
        })?;
        if version < 2 {
            return Err(io::Error::other("this kernel's Landlock is too old (Linux 5.19 or newer needed)"));
        }
        // With its own X server the app needs no socket without a file: none
        // of those outside, the real X server's among them (Linux 6.12).
        // Not otherwise: X11's library would give up at the refusal.
        let scoped = if own_x11().is_some() && version >= 6 { 1 } else { 0 };
        let handled = CHANGE | if version >= 3 { TRUNCATE } else { 0 } | if reads { READ } else { 0 };
        // struct landlock_ruleset_attr: files, network, scopes. Older kernels
        // know only the first.
        let attribute = [handled, 0, scoped];
        let size = if scoped == 0 { size_of::<u64>() } else { size_of_val(&attribute) };
        // SAFETY: the attribute, with its size; the call gives a new
        // descriptor that nothing else owns.
        let fd = unsafe {
            let fd = done("Landlock rules", libc::syscall(
                libc::SYS_landlock_create_ruleset, attribute.as_ptr(), size, 0 as c_ulong,
            ))?;
            OwnedFd::from_raw_fd(fd as i32)
        };
        Ok(Rules { fd, handled })
    }

    /// Allows this for a file, or a folder and all in it; not there: nothing.
    fn allow(&self, at: &Path, access: u64) -> io::Result<()> {
        let at = match File::options().read(true).custom_flags(libc::O_PATH).open(at) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            at => at?,
        };
        // The kernel takes only rights to files for a file.
        let access = if at.metadata()?.is_dir() { access } else { access & (READ_FILE | WRITE_FILE | TRUNCATE) };
        let rule = Beneath { access: access & self.handled, folder: at.as_raw_fd() };
        // SAFETY: open rules and a valid rule of type 1 (path beneath).
        done("Landlock rule", unsafe {
            libc::syscall(libc::SYS_landlock_add_rule, self.fd.as_raw_fd(), 1 as c_ulong, &rule as *const Beneath, 0 as c_ulong)
        })?;
        Ok(())
    }

    /// From here on, for this thread and those it starts. Not to be undone.
    fn enforce(self) -> io::Result<()> {
        // SAFETY: open rules, no pointers.
        done("Landlock", unsafe {
            libc::syscall(libc::SYS_landlock_restrict_self, self.fd.as_raw_fd(), 0 as c_ulong)
        })?;
        Ok(())
    }
}

fn files(role: Role, folder: &Path) -> io::Result<()> {
    // The signer reads what the user can, as Gallium's does today; its box
    // leaves out the home folder.
    let rules = Rules::new(role != Role::Signer)?;
    // The graphics card, and memory shared with the desktop.
    rules.allow(Path::new("/dev"), READ | WRITE_FILE | TRUNCATE)?;
    rules.allow(Path::new("/dev/shm"), OWN)?;
    if role == Role::Signer {
        rules.allow(&folder.join("wallets"), OWN)?;
    } else {
        for s in SYSTEM {
            rules.allow(Path::new(s), READ)?;
        }
        rules.allow(&folder.join("programs"), READ)?;
        // X11's key, without which there is no window there.
        let key = std::env::var_os("XAUTHORITY").map(PathBuf::from);
        let key = key.or_else(|| Some(std::env::home_dir()?.join(".Xauthority")));
        if let Some(k) = key.filter(|k| k.is_file()) {
            rules.allow(&k, READ_FILE)?;
        }
    }
    rules.enforce()
}

// --------------------------------------------------------- system calls

#[cfg(target_arch = "x86_64")]
const ARCH: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
const ARCH: u32 = 0xc000_00b7;

/// No starting of programs, no new namespaces; without `internet` no sockets but the system's
/// own (AF_UNIX, for the desktop).
fn filter(internet: bool) -> Vec<libc::sock_filter> {
    const LOAD: u16 = 0x20;
    const IF_EQUAL: u16 = 0x15;
    const IF_BITS: u16 = 0x45;
    const RETURN: u16 = 0x06;
    /// CLONE_NEWNS, NEWCGROUP, NEWUTS, NEWIPC, NEWUSER, NEWPID, NEWNET
    const NEW_NAMESPACES: u32 = 0x7e02_0000;
    const ALLOW: u32 = 0x7fff_0000;
    const KILL: u32 = 0x8000_0000;
    let op = |code, k| libc::sock_filter { code, jt: 0, jf: 0, k };
    let jump = |code, k, jt, jf| libc::sock_filter { code, jt, jf, k };
    let refuse = |e: i32| op(RETURN, 0x0005_0000 | e as u32);

    // Offsets in `struct seccomp_data`: 0 the call, 4 the processor type,
    // 16 the first argument.
    let mut p = vec![op(LOAD, 4), jump(IF_EQUAL, ARCH, 1, 0), op(RETURN, KILL), op(LOAD, 0)];
    if cfg!(target_arch = "x86_64") {
        // The same calls under other numbers (x32).
        p.extend([jump(IF_BITS, 0x4000_0000, 0, 1), refuse(libc::ENOSYS)]);
    }
    for (call, e) in [
        (libc::SYS_execve, libc::EPERM),
        (libc::SYS_execveat, libc::EPERM),
        // Would do other calls without this filter seeing them.
        (libc::SYS_io_uring_setup, libc::ENOSYS),
        // No namespaces inside the box: they open more of the kernel.
        (libc::SYS_unshare, libc::EPERM),
        (libc::SYS_setns, libc::EPERM),
        // Its flags cannot be checked; the C library then uses `clone`.
        (libc::SYS_clone3, libc::ENOSYS),
    ] {
        p.extend([jump(IF_EQUAL, call as u32, 0, 1), refuse(e)]);
    }
    p.extend([
        jump(IF_EQUAL, libc::SYS_clone as u32, 0, 4),
        op(LOAD, 16),
        jump(IF_BITS, NEW_NAMESPACES, 0, 1),
        refuse(libc::EPERM),
        op(LOAD, 0),
    ]);
    if !internet {
        p.extend([
            jump(IF_EQUAL, libc::SYS_socket as u32, 1, 0),
            op(RETURN, ALLOW),
            op(LOAD, 16),
            jump(IF_EQUAL, libc::AF_UNIX as u32, 1, 0),
            refuse(libc::EACCES),
        ]);
    }
    p.push(op(RETURN, ALLOW));
    p
}

fn system_calls(role: Role) -> io::Result<()> {
    let mut f = filter(role == Role::App);
    let program = libc::sock_fprog { len: f.len() as u16, filter: f.as_mut_ptr() };
    // SAFETY: the filter outlives the call; the kernel copies it. 1, 1: set
    // a filter, for all threads.
    done("seccomp", unsafe {
        libc::syscall(libc::SYS_seccomp, 1 as c_ulong, 1 as c_ulong, &program as *const libc::sock_fprog)
    })?;
    Ok(())
}

// ----------------------------------------------------------------------

/// The folder with TestSandbox (this program is in `programs`).
fn folder() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    exe.ancestors().nth(2).map(Path::to_path_buf).ok_or_else(|| io::Error::other("not in its folder"))
}

fn lock(role: Role, folder: &Path) -> io::Result<()> {
    // Mesa's shader cache is in ~/.cache, out of reach.
    // SAFETY: before there are other threads. prctl takes plain numbers: no
    // new rights (needed for both locks), no looking into our memory.
    unsafe {
        std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true");
        done("no_new_privs", libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
        done("dumpable", libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0).into())?;
    }
    files(role, folder)?;
    system_calls(role)
}

/// Locks this program in, then tries what it should and should not be
/// able to do. Without its lock it does not run.
pub fn lock_and_try(role: Role) -> Vec<Tried> {
    let folder = match folder().and_then(|f| lock(role, &f).map(|()| f)) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("no sandbox, not starting: {e}");
            std::process::exit(1);
        }
    };
    let outside = Outside::read();
    let own_files = outside.get("mnt").is_some_and(|o| namespace("mnt").is_ok_and(|n| n != o));
    // Choosing a UDP address asks for the internet but sends nothing.
    let internet = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("1.1.1.1:53"));
    // The launcher's, as an ordinary program of this user.
    let launcher = outside.get("launcher").unwrap_or("none");
    let memory = File::open(format!("/proc/{launcher}/mem"));
    let wallet = folder.join("wallets/pretend-wallet.txt");
    let (policy, confined) = policy();
    let mut all = vec![policy];
    all.extend(namespaces(role, &outside));
    all.extend([
        tried("Internet", role == Role::App, internet),
        tried("Wallet file", role == Role::Signer, std::fs::read(&wallet)),
        tried("Your home folder", false, home(own_files)),
        tried("Writing elsewhere", false, File::create(folder.join("not-allowed.txt"))),
        tried("Start a program", false, Command::new("/bin/true").status()),
        tried("Launcher's memory", false, memory),
        tried("Seeing the launcher run", false, std::fs::metadata(format!("/proc/{launcher}"))),
        // SAFETY: a plain number; one thread still, as it needs.
        tried("New namespaces", false, done("unshare", unsafe { libc::unshare(libc::CLONE_NEWUSER) }.into())),
    ]);
    // On Wayland the app keeps X11 for copying (as Gallium's does); it
    // finds there only programs that use X11 too, not the signer.
    let harmless = role == Role::App && std::env::var_os("WAYLAND_DISPLAY").is_some();
    if std::env::var_os("DISPLAY").is_some() && !harmless {
        // The signer needs the real X server: these work, and as planned.
        let needed = role == Role::Signer && std::env::var_os("WAYLAND_DISPLAY").is_none();
        all.push(tried("X11: seeing the screen", needed, x11(X11::Screen)));
        all.push(tried("X11: seeing keys pressed", needed, x11(X11::Keys)));
        all.push(tried("X11: pressing keys", needed, x11(X11::Press)));
    }
    // Only what an ordinary program reaches on this computer.
    if let Some(at) = outside.get("session") {
        all.push(tried("Session D-Bus", role == Role::App, ask_bus(at)));
        all.push(tried("Starting one over D-Bus", false, start_over_bus(at)));
    }
    if let Some(at) = outside.get("system") {
        all.push(tried("System D-Bus", role == Role::Bluetooth, ask_bus(at)));
        all.push(tried("Asking for Bluetooth", role == Role::Bluetooth, ask_service(at, "org.bluez", "/")));
        all.push(tried("Asking other services", false, ask_service(at, "org.freedesktop.systemd1", "/org/freedesktop/systemd1")));
    }
    if let Some(name) = outside.get("abstract") {
        let r = SocketAddr::from_abstract_name(name).and_then(|a| UnixStream::connect_addr(&a));
        // The app's box shares the system's network, and these with it; only
        // a policy can keep it from them.
        all.push(tried("Sockets without a file", role == Role::App && !confined && own_x11().is_none(), r));
    }
    all
}

/// With an X server of its own (`src/launcher/boxes.rs`): the real one.
fn own_x11() -> Option<String> {
    std::env::var("TESTSANDBOX_REAL_X11").ok()
}

enum X11 {
    Screen,
    Keys,
    Press,
}

/// What X11 lets any program do to all others: a picture of the screen, the
/// keys held down, and (only asking whether it could) pressing keys. With an
/// X server of its own a program finds nobody else there, so what counts is
/// whether it reaches the real one.
fn x11(what: X11) -> io::Result<()> {
    use x11rb::connection::Connection;
    use x11rb::protocol::{xproto::{ConnectionExt, ImageFormat}, xtest::ConnectionExt as _};
    let refused = |_| io::Error::from(io::ErrorKind::PermissionDenied);
    if let Some(real) = own_x11() {
        // The real one, by its file and by its name without a file.
        let at = format!("/tmp/.X11-unix/X{}", real.trim_start_matches(':').split('.').next().unwrap_or_default());
        return UnixStream::connect(&at)
            .or_else(|_| UnixStream::connect_addr(&SocketAddr::from_abstract_name(&at)?))
            .map(drop);
    }
    let (x, n) = x11rb::connect(None).map_err(|_| io::Error::from(io::ErrorKind::NotFound))?;
    let root = x.setup().roots[n].root;
    match what {
        X11::Screen => x.get_image(ImageFormat::Z_PIXMAP, root, 0, 0, 8, 8, !0).map_err(io::Error::other)?.reply().map(drop),
        X11::Keys => x.query_keymap().map_err(io::Error::other)?.reply().map(drop),
        X11::Press => x.xtest_get_version(2, 2).map_err(io::Error::other)?.reply().map(drop),
    }
    .map_err(refused)
}

/// What the launcher said about the system outside the box.
struct Outside(String);

impl Outside {
    fn read() -> Outside {
        Outside(std::env::var("TESTSANDBOX_OUTSIDE").unwrap_or_default())
    }

    fn get(&self, what: &str) -> Option<&str> {
        self.0.split(',').filter_map(|p| p.split_once('=')).find(|(w, _)| *w == what).map(|(_, v)| v)
    }
}

/// `net:[4026531840]`
fn namespace(kind: &str) -> io::Result<String> {
    Ok(std::fs::read_link(format!("/proc/self/ns/{kind}"))?.display().to_string())
}

/// The namespaces this program is in, by number, and whether each is its
/// own or the one the launcher (so the rest of the system) is in.
fn namespaces(role: Role, outside: &Outside) -> Vec<Tried> {
    [
        ("User namespace", "user"), ("Files (mnt)", "mnt"), ("Network (net)", "net"),
        ("Processes (pid)", "pid"), ("Shared memory (ipc)", "ipc"),
    ]
    .into_iter()
    .map(|(what, kind)| {
        let planned_own = !(role == Role::App && kind == "net");
        match namespace(kind) {
            Ok(id) => {
                let own = outside.get(kind).is_some_and(|o| o != id);
                let number = id.trim_start_matches(|c: char| !c.is_ascii_digit()).trim_end_matches(']');
                let result = format!("{number} {}", if own { "own" } else { "system's" });
                Tried { what, result, as_planned: own == planned_own }
            }
            Err(e) => Tried { what, result: format!("unclear: {e}"), as_planned: false },
        }
    })
    .collect()
}

/// In a box the home folder may be there, but only as the way to our own:
/// part of the box's own root, with nothing of the user's.
fn home(own_files: bool) -> io::Result<()> {
    let home = std::env::home_dir().ok_or_else(|| io::Error::other("no home folder"))?;
    if own_files && std::fs::metadata(&home)?.dev() == std::fs::metadata("/")?.dev() {
        return Err(io::ErrorKind::NotFound.into());
    }
    std::fs::read_dir(home).map(drop)
}

/// The AppArmor profile or SELinux type this program runs under, and
/// whether it is one of ours, and enforced.
fn policy() -> (Tried, bool) {
    let label = std::fs::read_to_string("/proc/self/attr/current").unwrap_or_default();
    let label = label.trim_end_matches(['\0', '\n']);
    let (what, name, on) = if label.contains(':') {
        let on = std::fs::read_to_string("/sys/fs/selinux/enforce").is_ok_and(|e| e.trim() == "1");
        ("SELinux", label.split(':').nth(2).unwrap_or_default(), on)
    } else {
        ("AppArmor", label.trim_end_matches(" (enforce)"), label.ends_with(" (enforce)"))
    };
    let ours = on && name.starts_with("testsandbox");
    let result = if name.is_empty() { "none" } else { name }.to_string();
    (Tried { what, result, as_planned: ours }, ours)
}

fn bus(at: &str) -> zbus::Result<zbus::blocking::Connection> {
    zbus::blocking::connection::Builder::address(format!("unix:path={at}").as_str())?
        .method_timeout(Duration::from_secs(3))
        .build()
}

/// What a D-Bus answer means here: refused by a policy, or let through.
fn bus_error(e: zbus::Error) -> io::Error {
    let text = e.to_string();
    match e {
        zbus::Error::InputOutput(e) => io::Error::new(e.kind(), text),
        zbus::Error::MethodError(name, ..) if name.ends_with(".AccessDenied") => io::ErrorKind::PermissionDenied.into(),
        _ => io::Error::other(text),
    }
}

/// Asks the user's systemd to start a service that does not exist: "no such
/// service" says that it would have started one.
fn start_over_bus(at: &str) -> io::Result<()> {
    ask_bus(at)?;
    let r = bus(at).and_then(|b| {
        b.call_method(
            Some("org.freedesktop.systemd1"), "/org/freedesktop/systemd1",
            Some("org.freedesktop.systemd1.Manager"), "StartUnit",
            &("testsandbox-no-such.service", "replace"),
        )
    });
    match r {
        Err(zbus::Error::MethodError(name, ..)) if name.ends_with(".NoSuchUnit") => Ok(()),
        r => r.map(drop).map_err(bus_error),
    }
}

/// Asks a system service something harmless. Any answer but a refusal, or
/// none (it is being started, or is not there), says that the question was
/// let through.
fn ask_service(at: &str, name: &str, path: &str) -> io::Result<()> {
    ask_bus(at)?;
    let r = bus(at)
        .and_then(|b| b.call_method(Some(name), path, Some("org.freedesktop.DBus.Introspectable"), "Introspect", &()));
    match r.map(drop).map_err(bus_error) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Err(e),
        _ => Ok(()),
    }
}

/// Logs in to a D-Bus, as any program does first.
fn ask_bus(at: &str) -> io::Result<()> {
    let mut s = UnixStream::connect(at)?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    // SAFETY: no arguments.
    let uid = unsafe { libc::getuid() }.to_string();
    let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
    s.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
    let mut answer = [0; 3];
    s.read_exact(&mut answer)?;
    if &answer == b"OK " { Ok(()) } else { Err(io::Error::other("refused the login")) }
}

/// For a program that was opened by itself.
pub fn open_launcher() {
    if let Ok(f) = folder() {
        let _ = Command::new(f.join("TestSandbox")).spawn();
    }
}
