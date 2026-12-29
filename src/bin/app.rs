//! The app: holds a pair of pipes to the signer and one to Bluetooth, and
//! passes on what is typed. It gets the pipes from the launcher.

#![windows_subsystem = "windows"]

use std::fs::File;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use slint::{ComponentHandle, Weak};
use testsandbox::lock::{self, Role};
use testsandbox::ui::{self, TestWindow};
use testsandbox::wire;

const SIGNER: usize = 0;
const BLUETOOTH: usize = 1;

#[derive(Default)]
struct Shared {
    text: String,
    /// Pipes to the signer and to Bluetooth. Closing one ends its program.
    to: [Option<File>; 2],
    /// Which pair of pipes is the current one.
    count: [u32; 2],
}

impl Shared {
    /// A new text for everyone but where it came from.
    fn spread(&mut self, text: &str, from: Option<usize>) {
        self.text = text.into();
        for (i, to) in self.to.iter_mut().enumerate() {
            if Some(i) != from && to.as_mut().is_some_and(|p| wire::send(p, text).is_err()) {
                *to = None;
            }
        }
    }
}

type State = Arc<Mutex<Shared>>;

fn get(s: &State) -> MutexGuard<'_, Shared> {
    s.lock().expect("no thread panics (panic = abort)")
}

fn say(w: &Weak<TestWindow>, who: usize, text: String) {
    eprintln!("Test App: {}: {text}", ["signer", "bluetooth"][who]);
    let _ = w.upgrade_in_event_loop(move |w| match who {
        SIGNER => w.set_signer(text.into()),
        _ => w.set_bluetooth(text.into()),
    });
}

/// Reads one program's texts until its pipe closes.
fn listen(who: usize, number: u32, mut from: File, state: State, w: Weak<TestWindow>) {
    while let Ok(t) = wire::receive(&mut from) {
        eprintln!("Test App: got \"{t}\"");
        get(&state).spread(&t, Some(who));
        let _ = w.upgrade_in_event_loop(move |w| w.set_text(t.into()));
    }
    if get(&state).count[who] == number {
        say(&w, who, "ended".into());
    }
}

/// Takes new pipes from the launcher for as long as there is one.
fn connect(state: State, w: Weak<TestWindow>) {
    while let Ok(Some((tag, from, mut to))) = wire::take_pipes() {
        let who = match tag {
            b'S' => SIGNER,
            b'B' => BLUETOOTH,
            _ => continue,
        };
        let number = {
            let mut s = get(&state);
            let _ = wire::send(&mut to, &s.text);
            s.to[who] = Some(to);
            s.count[who] += 1;
            s.count[who]
        };
        say(&w, who, format!("connected (pipes no. {number})"));
        let (state, w) = (state.clone(), w.clone());
        std::thread::spawn(move || listen(who, number, from, state, w));
    }
    eprintln!("Test App: the launcher is gone");
}

fn main() {
    // Opened by itself (from the Dock, say): open the launcher instead.
    if !wire::from_launcher() {
        lock::open_launcher();
        return;
    }
    let tried = lock::lock_and_try(Role::App);
    let w = ui::window("Test App", 0, (0x30, 0x80, 0x50), &tried);
    w.set_is_app(true);

    let state = State::default();
    let s = state.clone();
    w.on_typed(move |t| get(&s).spread(&t, None));
    let s = state.clone();
    w.on_replace_signer(move || get(&s).to[SIGNER] = None);
    let s = state.clone();
    w.on_replace_bluetooth(move || get(&s).to[BLUETOOTH] = None);

    let (s, weak) = (state.clone(), w.as_weak());
    std::thread::spawn(move || connect(s, weak));
    if std::env::var_os("TESTSANDBOX_TEST").is_some() {
        test(w.as_weak());
    }
    w.run().expect("the window");
}

/// Uses the window by itself: types, replaces the signer, types, ends.
fn test(w: Weak<TestWindow>) {
    std::thread::spawn(move || {
        let step = |f: fn(TestWindow)| {
            std::thread::sleep(Duration::from_secs(3));
            let _ = w.upgrade_in_event_loop(f);
        };
        step(|w| w.invoke_typed("from the app".into()));
        step(|w| w.invoke_replace_signer());
        step(|w| w.invoke_typed("after the replacement".into()));
        step(|w| w.hide().expect("hide"));
    });
}
