//! Linux: each program locks itself in, with Landlock (which files) and
//! seccomp (which system calls). Taken from Gallium's own (`crates/harden`).

use std::ffi::c_ulong;
use std::fs::File;
use std::io;
use std::net::UdpSocket;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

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
        let handled = CHANGE | if version >= 3 { TRUNCATE } else { 0 } | if reads { READ } else { 0 };
        // SAFETY: the attribute's first field, with its size; the call gives
        // a new descriptor that nothing else owns.
        let fd = unsafe {
            let fd = done("Landlock rules", libc::syscall(
                libc::SYS_landlock_create_ruleset, &handled as *const u64, size_of::<u64>(), 0 as c_ulong,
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
    // The signer reads what the user can, as Gallium's does today.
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

/// No starting of programs; without `internet` no sockets but the system's
/// own (AF_UNIX, for the desktop).
fn filter(internet: bool) -> Vec<libc::sock_filter> {
    const LOAD: u16 = 0x20;
    const IF_EQUAL: u16 = 0x15;
    const IF_BITS: u16 = 0x45;
    const RETURN: u16 = 0x06;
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
    ] {
        p.extend([jump(IF_EQUAL, call as u32, 0, 1), refuse(e)]);
    }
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
    // Choosing a UDP address asks for the internet but sends nothing.
    let internet = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("1.1.1.1:53"));
    let home = std::env::home_dir().ok_or_else(|| io::Error::other("no home folder"));
    // The launcher's, as an ordinary program of this user.
    let memory = File::open(format!("/proc/{}/mem", std::os::unix::process::parent_id()));
    let wallet = folder.join("wallets/pretend-wallet.txt");
    vec![
        tried("Internet", role == Role::App, internet),
        tried("Wallet file", role == Role::Signer, std::fs::read(&wallet)),
        tried("Your home folder", role == Role::Signer, home.and_then(std::fs::read_dir)),
        tried("Writing elsewhere", false, File::create(folder.join("not-allowed.txt"))),
        tried("Start a program", false, Command::new("/bin/true").status()),
        tried("Other programs' memory", false, memory),
    ]
}

/// For a program that was opened by itself.
pub fn open_launcher() {
    if let Ok(f) = folder() {
        let _ = Command::new(f.join("TestSandbox")).spawn();
    }
}
