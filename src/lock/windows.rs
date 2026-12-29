//! Windows: is this program in an AppContainer, and what can it do there?

use std::io;
use std::net::{SocketAddr, TcpStream};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenIsAppContainer};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_VM_READ,
};

use super::{Role, Tried, tried};

fn in_container() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    let (mut yes, mut len) = (0u32, 0u32);
    // SAFETY: valid out-pointers; the token is closed by its owner below.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let _token = OwnedHandle::from_raw_handle(token);
        GetTokenInformation(token, TokenIsAppContainer, (&raw mut yes).cast(), 4, &mut len) != 0 && yes != 0
    }
}

/// The folder with TestSandbox.exe (this program is in `programs`).
fn folder() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.ancestors().nth(2)?.to_path_buf())
}

fn told(name: &str) -> io::Result<String> {
    std::env::var(name).map_err(|_| io::Error::other(format!("{name} not told")))
}

fn connect(address: &str) -> io::Result<TcpStream> {
    let address: SocketAddr = address.parse().map_err(io::Error::other)?;
    TcpStream::connect_timeout(&address, Duration::from_secs(3))
}

pub fn lock_and_try(role: Role) -> Vec<Tried> {
    if !in_container() && !cfg!(feature = "wine") {
        eprintln!("not in an AppContainer, not starting");
        std::process::exit(1);
    }
    let wallet = folder().unwrap_or_default().join("wallets").join("pretend-wallet.txt");
    let memory = told("TESTSANDBOX_LAUNCHER").and_then(|p| {
        let pid = p.parse().map_err(io::Error::other)?;
        // SAFETY: asks for a handle, closed by its owner.
        unsafe {
            let h = OpenProcess(PROCESS_VM_READ, 0, pid);
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(OwnedHandle::from_raw_handle(h))
        }
    });
    // Its output must not go into our pipe to the app.
    let whoami = Command::new("C:\\Windows\\System32\\whoami.exe").stdout(Stdio::null()).status();
    let mut all = vec![
        tried("Internet", role == Role::App, connect("1.1.1.1:443")),
        tried("Wallet file", role == Role::Signer, std::fs::read(wallet)),
        tried("Your home folder", false, told("TESTSANDBOX_HOME").and_then(std::fs::read_dir)),
        tried("Start a program", false, whoami),
        tried("Other programs' memory", false, memory),
    ];
    if role == Role::App {
        // Where Tor would be: a program on this computer outside the sandbox.
        let local = told("TESTSANDBOX_PORT").and_then(|p| connect(&format!("127.0.0.1:{p}")));
        all.push(tried("This computer (Tor)", true, local));
    }
    all.push(Tried {
        what: "Drawn with",
        result: std::env::var("SLINT_BACKEND").unwrap_or_default().replace("winit-", ""),
        as_planned: true,
    });
    all
}

/// For a program that was opened by itself.
pub fn open_launcher() {
    if let Some(f) = folder() {
        let _ = Command::new(f.join("TestSandbox.exe")).spawn();
    }
}
