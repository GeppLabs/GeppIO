//! The frames that the timed scenarios count for the areas of plugins: the first one with what a
//! plugin answered, and the first one with its widgets back in view.

use super::*;
use crate::automation::Shown;

/// A plugin that draws in what comes into view, and for each press how many there were.
fn answers() -> Script {
    let presses = Cell::new(0);
    answering(move |event, guest| {
        match event.what {
            UiHappened::Visible { shown: true } => {}
            UiHappened::Activate { .. } => presses.set(presses.get() + 1),
            _ => return,
        }
        let says = text("drawn", &format!("Drawn {}", presses.get()));
        let own = column(&[says, control("button", "send")]);
        guest.request(render(event.surface.as_str(), &own));
    })()
}

impl Desk {
    /// An input of the channel is `does`, and what it does follows in the frames after it.
    fn input(&mut self, does: impl FnOnce(&mut Desk)) {
        self.app.read(|wb, _| wb.automation.paints.input());
        does(self);
        self.app.advance(Duration::from_millis(16));
    }

    /// Whether a frame since that input showed what a plugin drew, or its widgets back.
    fn timed(&self) -> bool {
        let since = self.app.read(|wb, _| wb.automation.paints.since_input());
        let since = since.expect("there was an input");
        since.shown.iter().any(|(what, _)| *what == Shown::Plugin)
    }
}

#[gpui::test]
fn a_frame_with_what_a_plugin_drew_is_told_from_the_others(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, answers));
    desk.placed();
    desk.input(|desk| desk.app.update(|_, window, _| window.refresh()));
    assert!(!desk.timed(), "nothing of a plugin moved");
    let [send, drawn] = ["send", "drawn"].map(|node| desk.node(node).expect("it is on screen"));
    desk.input(|desk| desk.app.click(&send));
    assert!(!desk.timed(), "the plugin has not answered yet");
    // The first frame that counts is the one which has the answer.
    for _ in 0..6 {
        desk.host.as_mut().expect("the thread is not over").settle();
        desk.app.advance(Duration::from_millis(16));
        if desk.timed() {
            break;
        }
        assert_eq!(desk.says(&drawn).as_deref(), Some("Drawn 0"));
    }
    assert!(desk.timed());
    assert_eq!(desk.says(&drawn).as_deref(), Some("Drawn 1"));
    // Neither the way to GeppIO Code nor a frame there shows a plugin; the first one back does, before
    // any plugin heard of it.
    let switches = |desk: &mut Desk, to: &str| {
        desk.app.click(&format!("app-{to}"));
        desk.app.advance(Duration::from_millis(SWITCH_DEFER_MS));
    };
    desk.input(|desk| switches(desk, "geppio-code"));
    desk.follow();
    assert!(!desk.timed() && desk.says(&drawn).is_none());
    desk.input(|desk| switches(desk, "workbench"));
    assert_eq!(
        desk.told(),
        Placement::Hidden,
        "its plugin was told nothing"
    );
    assert!(desk.timed());
    assert_eq!(desk.says(&drawn).as_deref(), Some("Drawn 1"));
}
