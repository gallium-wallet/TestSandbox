//! The signer and Bluetooth: the same small program in different
//! sandboxes. stdin and stdout are the pipes from and to the app.

use std::io;

use slint::ComponentHandle;

use crate::{lock, ui, wire};

pub fn run(role: lock::Role, name: &'static str, place: u8, tint: (u8, u8, u8)) {
    let tried = lock::lock_and_try(role);
    let w = ui::window(name, place, tint, &tried);
    w.on_typed(move |t| {
        if let Err(e) = wire::send(&mut io::stdout().lock(), &t) {
            eprintln!("{name}: {e}");
        }
    });
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let mut from_app = io::stdin().lock();
        while let Ok(t) = wire::receive(&mut from_app) {
            eprintln!("{name}: got \"{t}\"");
            let _ = weak.upgrade_in_event_loop(move |w| {
                // Only for the automatic test: answer as if typed here.
                let answer = std::env::var_os("TESTSANDBOX_TEST").is_some() && t == "from the app";
                w.set_text(t.into());
                if answer {
                    let t = format!("from {name}");
                    w.set_text(t.as_str().into());
                    w.invoke_typed(t.into());
                }
            });
        }
        // The app closed the pipe or ended: so do we.
        std::process::exit(0);
    });
    w.run().expect("the window");
}
