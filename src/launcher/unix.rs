//! macOS and Linux. The launcher starts the three programs, connects them with pipes, and
//! then only waits for one of them to end. It has no window, no network
//! code and reads nothing from the programs it starts. The one message it
//! answers is macOS's "opened again" (`reopen`): it brings the app forward.
//! Linux has no such message: opened again, it starts a second set.
//! It does not use the library (which has the window code), only libc.
//!
//!     app <== two pipes ==> signer
//!     app <== two pipes ==> bluetooth
//!
//! The app gets its pipe ends over a one-way socket (its stdin), so that
//! it can be given new ones when the signer or Bluetooth is replaced.

#[cfg(target_os = "linux")]
#[path = "boxes.rs"]
mod boxes;

use std::ffi::c_int;
#[cfg(target_os = "macos")]
use std::ffi::{CString, c_char, c_void};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn _NSGetEnviron() -> *mut *const *mut c_char;
    fn posix_spawn_file_actions_addinherit_np(
        actions: *mut libc::posix_spawn_file_actions_t,
        fd: c_int,
    ) -> c_int;
}

/// Only the descriptors named for it reach the new program.
#[cfg(target_os = "macos")]
const CLOEXEC_DEFAULT: libc::c_short = 0x4000;
/// More replacements than this within a minute: something is wrong.
const MAX_RESTARTS: usize = 5;

#[cfg(target_os = "macos")]
fn check(rc: c_int) -> io::Result<()> {
    match rc {
        0 => Ok(()),
        e => Err(io::Error::from_raw_os_error(e)),
    }
}

fn check_errno(rc: c_int) -> io::Result<()> {
    if rc < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn own(fds: [c_int; 2]) -> io::Result<(OwnedFd, OwnedFd)> {
    for fd in fds {
        // SAFETY: just opened, F_SETFD takes an int.
        check_errno(unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) })?;
    }
    // SAFETY: just opened and owned by nobody else.
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// (read end, write end)
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: room for two descriptors.
    check_errno(unsafe { libc::pipe(fds.as_mut_ptr()) })?;
    own(fds)
}

fn socketpair() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: room for two descriptors.
    check_errno(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) })?;
    own(fds)
}

/// Starts `exe` with the given stdin and stdout (none: ours), in a box of
/// its own if this system lets us. All our other descriptors are
/// close-on-exec.
#[cfg(target_os = "linux")]
fn spawn(exe: &Path, stdin: &OwnedFd, stdout: Option<&OwnedFd>) -> io::Result<libc::pid_t> {
    // Only to compare: TESTSANDBOX_NO_BOX=1 leaves the boxes out.
    if std::env::var_os("TESTSANDBOX_NO_BOX").is_none() {
        // Twice: a mere hiccup should not cost the box.
        for what in ["trying again", "going without"] {
            match boxes::spawn(exe, stdin, stdout) {
                Ok(pid) => return Ok(pid),
                Err(e) => eprintln!("launcher: no box for {}: {e}; {what}", exe.display()),
            }
        }
    }
    let mut command = std::process::Command::new(exe);
    command.stdin(stdin.try_clone()?);
    if let Some(o) = stdout {
        command.stdout(o.try_clone()?);
    }
    // Waited for by its number, with the others.
    Ok(command.spawn()?.id() as libc::pid_t)
}

/// Starts `exe` with the given stdin and stdout (none: ours).
#[cfg(target_os = "macos")]
fn spawn(exe: &Path, stdin: &OwnedFd, stdout: Option<&OwnedFd>) -> io::Result<libc::pid_t> {
    let path = CString::new(exe.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let argv = [path.as_ptr() as *mut c_char, std::ptr::null_mut()];
    let mut pid = 0;
    // SAFETY: both objects are initialised before use and destroyed after;
    // all pointers outlive the call.
    unsafe {
        let mut actions: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
        let mut attr: libc::posix_spawnattr_t = std::ptr::null_mut();
        check(libc::posix_spawn_file_actions_init(&mut actions))?;
        check(libc::posix_spawnattr_init(&mut attr))?;
        let r = (|| {
            check(libc::posix_spawn_file_actions_adddup2(&mut actions, stdin.as_raw_fd(), 0))?;
            match stdout {
                Some(o) => check(libc::posix_spawn_file_actions_adddup2(&mut actions, o.as_raw_fd(), 1))?,
                None => check(posix_spawn_file_actions_addinherit_np(&mut actions, 1))?,
            }
            check(posix_spawn_file_actions_addinherit_np(&mut actions, 2))?;
            check(libc::posix_spawnattr_setflags(&mut attr, CLOEXEC_DEFAULT))?;
            // macOS asks the user about permissions in the program's own
            // name, not in the launcher's (as Gallium does it).
            let f = libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_spawnattrs_setdisclaim".as_ptr());
            if !f.is_null() {
                let f: unsafe extern "C" fn(*mut libc::posix_spawnattr_t, c_int) -> c_int =
                    std::mem::transmute::<*mut c_void, _>(f);
                check(f(&mut attr, 1))?;
            }
            check(libc::posix_spawn(
                &mut pid, path.as_ptr(), &actions, &attr, argv.as_ptr(), *_NSGetEnviron(),
            ))
        })();
        libc::posix_spawnattr_destroy(&mut attr);
        libc::posix_spawn_file_actions_destroy(&mut actions);
        r?;
    }
    Ok(pid)
}

/// Gives the app two pipe ends, with one letter saying whose they are.
fn hand_over(app: &OwnedFd, tag: u8, read: &OwnedFd, write: &OwnedFd) -> io::Result<()> {
    let fds = [read.as_raw_fd(), write.as_raw_fd()];
    let mut tag = [tag];
    let mut control = [0u64; 8];
    let size = size_of_val(&fds) as u32;
    // SAFETY: `control` is aligned and larger than CMSG_SPACE of two
    // descriptors; every pointer outlives sendmsg.
    unsafe {
        let mut iov = libc::iovec { iov_base: tag.as_mut_ptr().cast(), iov_len: 1 };
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(size) as _;
        let c = libc::CMSG_FIRSTHDR(&msg);
        (*c).cmsg_level = libc::SOL_SOCKET;
        (*c).cmsg_type = libc::SCM_RIGHTS;
        (*c).cmsg_len = libc::CMSG_LEN(size) as _;
        std::ptr::copy_nonoverlapping(fds.as_ptr().cast::<u8>(), libc::CMSG_DATA(c), size as usize);
        check_errno(libc::sendmsg(app.as_raw_fd(), &msg, 0) as c_int)
    }
}

/// The signer or Bluetooth.
struct Helper {
    name: &'static str,
    tag: u8,
    exe: PathBuf,
    pid: Option<libc::pid_t>,
    starts: Vec<Instant>,
}

impl Helper {
    /// Two new pipes, one end of each to the program and one to the app.
    /// Our own copies close when this returns: the launcher cannot listen.
    fn start(&mut self, app: &OwnedFd) -> io::Result<()> {
        let (to_read, to_write) = pipe()?;
        let (from_read, from_write) = pipe()?;
        let pid = spawn(&self.exe, &to_read, Some(&from_write))?;
        self.pid = Some(pid);
        self.starts.push(Instant::now());
        eprintln!("launcher: {} started (pid {pid}), pipes handed to the app", self.name);
        hand_over(app, self.tag, &from_read, &to_write)
    }

    fn may_restart(&mut self) -> bool {
        self.starts.retain(|t| t.elapsed() < Duration::from_secs(60));
        self.starts.len() <= MAX_RESTARTS
    }
}

/// Being an application to macOS, as little as it takes: without it macOS
/// finds nobody who answers when the user opens TestSandbox again (error
/// -600). Written against the Objective-C runtime, to need no crates.
#[cfg(target_os = "macos")]
mod reopen {
    use std::ffi::{CStr, c_char, c_void};
    use std::mem::transmute;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicI32, Ordering};

    type Id = *mut c_void;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_allocateClassPair(parent: Id, name: *const c_char, extra: usize) -> Id;
        fn objc_registerClassPair(class: Id);
        fn class_addMethod(class: Id, name: Id, code: *const c_void, types: *const c_char) -> bool;
        fn objc_msgSend();
    }
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    /// The app's process, to bring forward.
    pub static APP: AtomicI32 = AtomicI32::new(0);

    /// Calls a method without arguments, or with one the size of a pointer.
    ///
    /// # Safety
    /// `name` must be a method of `to` taking such an argument (or none).
    unsafe fn call(to: Id, name: &CStr, arg: *mut c_void) -> Id {
        // SAFETY: objc_msgSend is called with the method's own signature.
        unsafe {
            let f: unsafe extern "C" fn(Id, Id, *mut c_void) -> Id = transmute(objc_msgSend as *const ());
            f(to, sel_registerName(name.as_ptr()), arg)
        }
    }

    extern "C" fn opened_again(_me: Id, _name: Id, application: Id, _visible: bool) -> bool {
        // SAFETY: AppKit's methods with their own argument types: a pid
        // (int), an application, a selector, options (an integer).
        unsafe {
            let class = objc_getClass(c"NSRunningApplication".as_ptr());
            let pid = APP.load(Ordering::Relaxed) as usize as *mut c_void;
            let app = call(class, c"runningApplicationWithProcessIdentifier:", pid);
            if !app.is_null() {
                // Since macOS 14 whoever is in front has to let another in.
                let let_in = c"yieldActivationToApplication:";
                let knows = call(application, c"respondsToSelector:", sel_registerName(let_in.as_ptr()));
                if knows as usize & 0xff != 0 {
                    call(application, let_in, app);
                }
                call(app, c"activateWithOptions:", 1 as *mut c_void); // all its windows
            }
        }
        false
    }

    /// Answers macOS for as long as the launcher runs (on the main thread).
    pub fn answer() {
        // SAFETY: names of AppKit's own classes and methods; the new class
        // gets one method, with the types AppKit declares for it.
        unsafe {
            let class = objc_allocateClassPair(objc_getClass(c"NSObject".as_ptr()), c"Launcher".as_ptr(), 0);
            class_addMethod(
                class,
                sel_registerName(c"applicationShouldHandleReopen:hasVisibleWindows:".as_ptr()),
                opened_again as *const c_void,
                c"B@:@B".as_ptr(),
            );
            objc_registerClassPair(class);
            let delegate = call(class, c"new", null_mut());
            let application = call(objc_getClass(c"NSApplication".as_ptr()), c"sharedApplication", null_mut());
            call(application, c"setDelegate:", delegate);
            call(application, c"run", null_mut());
        }
    }
}

#[cfg(target_os = "linux")]
pub fn main() {
    if let Err(e) = start_and_watch() {
        eprintln!("launcher: {e}");
        std::process::exit(1);
    }
}

#[cfg(target_os = "macos")]
pub fn main() {
    // Starting and waiting on a thread of its own: AppKit wants this one.
    std::thread::spawn(|| {
        let r = start_and_watch();
        if let Err(e) = &r {
            eprintln!("launcher: {e}");
        }
        std::process::exit(r.is_err().into());
    });
    reopen::answer();
}

/// The folder the wallets folder is in, and the app, signer and Bluetooth.
#[cfg(target_os = "macos")]
fn places() -> io::Result<(PathBuf, [PathBuf; 3])> {
    // TestSandbox.app/Contents/MacOS/launcher
    let exe = std::env::current_exe()?.canonicalize()?;
    let contents = exe.ancestors().nth(2).ok_or_else(|| io::Error::other("not in its bundle"))?;
    let beside = contents.ancestors().nth(2).ok_or_else(|| io::Error::other("not in its bundle"))?;
    let program = |app: &str, exe: &str| contents.join("Helpers").join(app).join("Contents/MacOS").join(exe);
    Ok((beside.into(), [
        program("Test App.app", "app"),
        program("Test Signer.app", "signer"),
        program("Test Bluetooth.app", "bluetooth"),
    ]))
}

#[cfg(target_os = "linux")]
fn places() -> io::Result<(PathBuf, [PathBuf; 3])> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let folder = exe.parent().ok_or_else(|| io::Error::other("in no folder"))?;
    Ok((folder.into(), ["app", "signer", "bluetooth"].map(|p| folder.join("programs").join(p))))
}

fn start_and_watch() -> io::Result<()> {
    let (beside, [app, signer, bluetooth]) = places()?;

    // Something to protect: a pretend wallet file next to the launcher or its bundle.
    let wallet = beside.join("wallets/pretend-wallet.txt");
    if !wallet.exists() {
        std::fs::create_dir_all(beside.join("wallets"))?;
        std::fs::write(&wallet, "Not a real wallet: only the signer may read this.\n")?;
    }

    #[cfg(target_os = "linux")]
    boxes::describe_outside();

    let (to_app, app_end) = socketpair()?;
    // One way only: the launcher never listens to the app.
    // SAFETY: our own socket.
    check_errno(unsafe { libc::shutdown(to_app.as_raw_fd(), libc::SHUT_RD) })?;
    let app = spawn(&app, &app_end, None)?;
    drop(app_end);
    #[cfg(target_os = "macos")]
    reopen::APP.store(app, std::sync::atomic::Ordering::Relaxed);
    eprintln!("launcher: app started (pid {app})");

    let helper = |name, tag, exe| Helper { name, tag, exe, pid: None, starts: Vec::new() };
    let mut helpers = [
        helper("signer", b'S', signer),
        helper("bluetooth", b'B', bluetooth),
    ];
    for h in &mut helpers {
        if let Err(e) = h.start(&to_app) {
            eprintln!("launcher: {}: {e}", h.name);
        }
    }

    loop {
        let mut status = 0;
        // SAFETY: waits for any child of ours.
        let pid = unsafe { libc::waitpid(-1, &mut status, 0) };
        if pid < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        #[cfg(target_os = "linux")]
        boxes::ended(pid);
        if pid == app {
            eprintln!("launcher: the app ended");
            break;
        }
        if let Some(h) = helpers.iter_mut().find(|h| h.pid == Some(pid)) {
            h.pid = None;
            eprintln!("launcher: {} ended", h.name);
            if !h.may_restart() {
                eprintln!("launcher: {} ended too often, not started again", h.name);
            } else if let Err(e) = h.start(&to_app) {
                eprintln!("launcher: {}: {e}", h.name);
            }
        }
    }

    // The app's pipes closed with it, so the others are ending by
    // themselves. What has not after two seconds is stopped.
    let since = Instant::now();
    while helpers.iter().any(|h| h.pid.is_some()) {
        let late = since.elapsed() > Duration::from_secs(2);
        for h in &mut helpers {
            let Some(pid) = h.pid else { continue };
            // SAFETY: our own child, not yet reaped.
            unsafe {
                if late {
                    libc::kill(pid, libc::SIGKILL);
                }
                if libc::waitpid(pid, std::ptr::null_mut(), if late { 0 } else { libc::WNOHANG }) == pid {
                    #[cfg(target_os = "linux")]
                    boxes::ended(pid);
                    eprintln!("launcher: {} ended{}", h.name, if late { " (stopped)" } else { "" });
                    h.pid = None;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    eprintln!("launcher: done");
    Ok(())
}
