#![windows_subsystem = "windows"]

use testsandbox::{helper, lock::Role};

fn main() {
    helper::run(Role::Bluetooth, "Test Bluetooth", 2, (0x20, 0x60, 0xc0));
}
