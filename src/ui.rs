//! The one window, used by all three programs.

use std::io::Write;
use std::rc::Rc;

use slint::ComponentHandle;

use crate::lock::Tried;

slint::slint! {
    #[edition = "1.19"]
    import { LineEdit, Button, VerticalBox, HorizontalBox } from "std-widgets.slint";

    export struct Line { what: string, result: string, as-planned: bool }

    export component TestWindow inherits Window {
        in property <string> name;
        in property <color> tint;
        in property <[Line]> lines;
        in property <bool> is-app;
        in property <string> signer: "waiting";
        in property <string> bluetooth: "waiting";
        in-out property <string> text;
        callback typed(string);
        callback replace-signer();
        callback replace-bluetooth();

        title: name;
        preferred-width: 380px;
        VerticalBox {
            Rectangle {
                height: 34px;
                border-radius: 6px;
                background: tint;
                Text { text: name; color: white; font-size: 16px; font-weight: 700; }
            }
            Text { text: "Type here, the others follow:"; }
            LineEdit { text <=> root.text; edited(t) => { root.typed(t); } }
            for l in lines: HorizontalLayout {
                Text { text: l.what; horizontal-stretch: 1; }
                Text { text: l.result + (l.as-planned ? "  ✓" : "  NOT AS PLANNED"); color: l.as-planned ? #2a9d4a : #d03030; }
            }
            if is-app: HorizontalLayout {
                spacing: 8px;
                Text { text: "Signer: " + signer; vertical-alignment: center; horizontal-stretch: 1; }
                Button { text: "Replace"; clicked => { root.replace-signer(); } }
            }
            if is-app: HorizontalLayout {
                spacing: 8px;
                Text { text: "Bluetooth: " + bluetooth; vertical-alignment: center; horizontal-stretch: 1; }
                Button { text: "Replace"; clicked => { root.replace-bluetooth(); } }
            }
        }
    }
}

/// `place`: 0 is the leftmost window.
pub fn window(name: &str, place: u8, tint: (u8, u8, u8), tried: &[Tried]) -> TestWindow {
    let w = TestWindow::new().expect("a window");
    w.set_name(name.into());
    w.set_tint(slint::Color::from_rgb_u8(tint.0, tint.1, tint.2));
    let lines: Vec<Line> = tried
        .iter()
        .map(|t| {
            let note = if t.as_planned { "" } else { " (NOT AS PLANNED)" };
            // In one piece: the programs share the log.
            let line = format!("{name}: {}: {}{note}\n", t.what, t.result);
            let _ = std::io::stderr().write_all(line.as_bytes());
            Line { what: t.what.into(), result: t.result.as_str().into(), as_planned: t.as_planned }
        })
        .collect();
    w.set_lines(Rc::new(slint::VecModel::from(lines)).into());
    #[cfg(target_os = "linux")]
    say_opened();
    if std::env::var_os("TESTSANDBOX_REAL_X11").is_some() {
        // The only window in an X server of its own.
        w.window().set_position(slint::LogicalPosition::new(0.0, 0.0));
        return w;
    }
    w.window().set_position(slint::LogicalPosition::new(60.0 + 400.0 * f32::from(place), 160.0));
    w
}

/// Tells the launcher, once the window is open, that the box works.
#[cfg(target_os = "linux")]
fn say_opened() {
    use std::os::fd::{FromRawFd, OwnedFd};
    let Some(fd) = std::env::var("TESTSANDBOX_OPENED").ok().and_then(|n| n.parse().ok()) else { return };
    // SAFETY: the launcher left this descriptor open for this, for us alone.
    let mut say = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    slint::Timer::single_shot(std::time::Duration::from_millis(50), move || {
        if std::env::var_os("TESTSANDBOX_REAL_X11").is_some() {
            // Not at once: the window may still be on its way.
            std::thread::spawn(|| {
                let taken = (0..50).any(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    take_keyboard().is_ok()
                });
                if !taken {
                    eprintln!("no keyboard in our own X server");
                }
            });
        }
        let _ = say.write_all(b"1");
    });
}

/// In an X server of its own there is no window manager to give the window
/// the keyboard.
#[cfg(target_os = "linux")]
fn take_keyboard() -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, InputFocus, MapState};
    let (x, n) = x11rb::connect(None)?;
    for w in x.query_tree(x.setup().roots[n].root)?.reply()?.children.into_iter().rev() {
        if x.get_window_attributes(w)?.reply()?.map_state == MapState::VIEWABLE {
            return Ok(x.set_input_focus(InputFocus::POINTER_ROOT, w, x11rb::CURRENT_TIME)?.check()?);
        }
    }
    Err("no window".into())
}
