//! Each program's sandbox (Seatbelt), which it puts on itself before it
//! does anything else, and what it then can and cannot do, tried out.

use std::ffi::{CStr, CString, c_char, c_int};
use std::io;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};

use super::{Role, Tried, tried};

unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
}

/// For every one of them: no other programs, started or opened.
const NO_PROGRAMS: &str = r#"
(deny process-exec*)
(deny process-fork)
(deny lsopen)
(deny mach-lookup (global-name "com.apple.runningboard"))
(deny appleevent-send)
"#;

/// The app: the internet, but nothing in the user's home folder and no
/// writing except to the system's temporary folders.
const APP: &str = r#"
(version 1)
(allow default)
(deny file-write*)
(allow file-write* (subpath "/private/var/folders") (subpath "/dev"))
(deny file-read-data (subpath "@HOME@") (subpath "@WALLETS@"))
(allow file-read-data (subpath "@BUNDLE@"))
"#;

/// The signer: as Gallium's is today.
const SIGNER: &str = r#"
(version 1)
(allow default)
(deny network*)
"#;

/// Bluetooth: nothing but a window (no radio in this test).
const BLUETOOTH: &str = r#"
(version 1)
(deny default)
(import "system.sb")
(system-graphics)
(allow mach-lookup (global-name
  "com.apple.windowserver.active"
  "com.apple.windowmanager.server"
  "com.apple.coreservices.launchservicesd"))
(allow file-read* (subpath "@BUNDLE@"))
(deny network*)
"#;

/// The bundle the user opens (the outermost one this program is in).
fn bundle() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    exe.ancestors()
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .last()
        .map(Path::to_path_buf)
        .ok_or_else(|| io::Error::other("not in its bundle"))
}

/// From the user's account, not from the environment.
fn home() -> io::Result<PathBuf> {
    // SAFETY: called before there are other threads; copied right away.
    unsafe {
        let p = libc::getpwuid(libc::getuid());
        if p.is_null() {
            return Err(io::Error::other("no home folder"));
        }
        let dir = CStr::from_ptr((*p).pw_dir).to_str().map_err(io::Error::other)?;
        Path::new(dir).canonicalize()
    }
}

fn quoted(p: &Path) -> io::Result<String> {
    let s = p.to_str().ok_or_else(|| io::Error::other("path is not text"))?;
    Ok(s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn lock(role: Role, home: &Path, bundle: &Path, wallets: &Path) -> io::Result<()> {
    let profile = match role {
        Role::App => APP,
        Role::Signer => SIGNER,
        Role::Bluetooth => BLUETOOTH,
    };
    let text = format!("{profile}{NO_PROGRAMS}")
        .replace("@HOME@", &quoted(home)?)
        .replace("@WALLETS@", &quoted(wallets)?)
        .replace("@BUNDLE@", &quoted(bundle)?);
    let text = CString::new(text).map_err(io::Error::other)?;
    let mut error = std::ptr::null_mut();
    // SAFETY: a NUL-terminated profile and a valid out-pointer.
    if unsafe { sandbox_init(text.as_ptr(), 0, &mut error) } == 0 {
        return Ok(());
    }
    let why = if error.is_null() {
        "sandbox_init failed".into()
    } else {
        // SAFETY: on failure a NUL-terminated string.
        unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned()
    };
    Err(io::Error::other(why))
}

/// Locks this program in, then tries what it should and should not be
/// able to do. Without its lock it does not run.
pub fn lock_and_try(role: Role) -> Vec<Tried> {
    let locked = (|| {
        let (home, bundle) = (home()?, bundle()?);
        let wallets = bundle.with_file_name("wallets");
        lock(role, &home, &bundle, &wallets)?;
        Ok::<_, io::Error>((home, wallets))
    })();
    let (home, wallets) = match locked {
        Ok(p) => p,
        Err(e) => {
            eprintln!("no sandbox, not starting: {e}");
            std::process::exit(1);
        }
    };
    // Choosing a UDP address asks for the internet but sends nothing.
    let internet = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("1.1.1.1:53"));
    vec![
        tried("Internet", role == Role::App, internet),
        tried("Wallet file", role == Role::Signer, std::fs::read(wallets.join("pretend-wallet.txt"))),
        tried("Your home folder", role == Role::Signer, std::fs::read_dir(home)),
        tried("Start a program", false, std::process::Command::new("/usr/bin/true").status()),
    ]
}

/// For a program that was opened by itself.
pub fn open_launcher() {
    if let Ok(b) = bundle() {
        let _ = std::process::Command::new("/usr/bin/open").arg(b).status();
    }
}
