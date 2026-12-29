//! Starts the other programs and connects them: see `src/launcher/`.
#![windows_subsystem = "windows"]

#[cfg(target_os = "macos")]
#[path = "../launcher/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "../launcher/windows.rs"]
mod system;

fn main() {
    system::main();
}
