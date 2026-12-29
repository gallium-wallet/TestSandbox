//! Starts the other programs and connects them: see `src/launcher/`.
#![windows_subsystem = "windows"]

#[cfg(unix)]
#[path = "../launcher/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "../launcher/windows.rs"]
mod system;

fn main() {
    system::main();
}
