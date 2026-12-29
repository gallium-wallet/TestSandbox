//! The one window, used by all three programs.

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
            eprintln!("{name}: {}: {}{}", t.what, t.result, if t.as_planned { "" } else { " (NOT AS PLANNED)" });
            Line { what: t.what.into(), result: t.result.as_str().into(), as_planned: t.as_planned }
        })
        .collect();
    w.set_lines(Rc::new(slint::VecModel::from(lines)).into());
    w.window().set_position(slint::LogicalPosition::new(60.0 + 400.0 * f32::from(place), 160.0));
    w
}
