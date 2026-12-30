//! What each program may do, and trying it out. On macOS a program locks
//! itself in, and so it does on Linux; on Windows the launcher starts it inside its AppContainer.

use std::io::{self, ErrorKind};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{lock_and_try, open_launcher};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{lock_and_try, open_launcher};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{lock_and_try, open_launcher};

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    App,
    Signer,
    Bluetooth,
}

pub struct Tried {
    pub what: &'static str,
    pub result: String,
    pub as_planned: bool,
}

fn tried<T>(what: &'static str, should_work: bool, r: io::Result<T>) -> Tried {
    let (result, as_planned) = match r {
        Ok(_) => ("allowed".to_string(), should_work),
        Err(e) if e.kind() == ErrorKind::PermissionDenied || is_child_blocked(&e) => ("blocked".to_string(), !should_work),
        Err(e) if not_in_box(&e) => ("not there".to_string(), !should_work),
        Err(e) => (format!("unclear: {e}"), false),
    };
    Tried { what, result, as_planned }
}

/// Windows' own error for a process that may not start others
/// (ERROR_CHILD_PROCESS_BLOCKED).
fn is_child_blocked(e: &io::Error) -> bool {
    cfg!(windows) && e.raw_os_error() == Some(367)
}

/// Linux: what the box does not have cannot be found; its root is read-only.
fn not_in_box(e: &io::Error) -> bool {
    cfg!(target_os = "linux")
        && matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused | ErrorKind::ReadOnlyFilesystem)
}
