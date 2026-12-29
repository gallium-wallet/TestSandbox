#![windows_subsystem = "windows"]

use testsandbox::{helper, lock::Role};

fn main() {
    helper::run(Role::Signer, "Test Signer", 1, (0x8a, 0x5a, 0x10));
}
