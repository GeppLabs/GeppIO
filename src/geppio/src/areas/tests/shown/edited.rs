//! Editing the layout starts no plugin: one that was at work goes on, and one whose run ends
//! meanwhile, however that came, is back as Edit ends, or later when the person stopped it.

use geppio_core::workbench::model::UserBar;
use geppio_plugin_host::broker::IDLE_MS;

use super::*;

impl Desk {
    /// Whether the plugin of [`WIDGET`] has a run now.
    fn runs(&self) -> bool {
        self.ran.starts() > self.ran.stops()
    }

    /// How many elements on screen are the node `key` of [`WIDGET`].
    fn count(&mut self, key: &str) -> usize {
        self.app.update(|_, window, _| window.refresh());
        let node = self.node(key);
        let all = self.app.elements().into_iter();
        all.filter(|own| Some(own.id.as_ref()) == node.as_deref())
            .count()
    }

    fn click_on(&mut self, id: &str) {
        self.app.click(id);
        self.follow();
    }
}

/// The run ends in Edit in each way that brings the next one at once anywhere else.
#[gpui::test]
fn a_run_that_ends_in_edit_is_back_as_edit_ends(cx: &mut TestAppContext) {
    type Way = fn(&mut Desk);
    let ways: [(&str, Way); 4] = [
        ("updated", |desk| desk.updates(|_| {})),
        ("stopped, and let go on", |desk| {
            let of = id(owner(WIDGET));
            desk.control().stop(of).expect("it is there");
            desk.follow();
            desk.control().resume(of).expect("it is there");
        }),
        // It is in the layout all the time.
        ("asleep behind a minimised window", |desk| {
            for visibility in [WindowVisibility::Hidden, WindowVisibility::Visible] {
                desk.app.cx().simulate_visibility_change(visibility);
                desk.pass(IDLE_MS);
            }
        }),
        ("asleep after it was removed", |desk| {
            let view = desk.view();
            desk.app.click(&format!("remove-{view}"));
            desk.click_on("remove-confirm");
            assert_eq!(desk.told(), Placement::Closed);
            desk.pass(IDLE_MS);
            desk.click_on("edit-undo");
        }),
    ];
    for (way, ends) in ways {
        let mut desk = Desk::alone(cx, |_| {});
        desk.placed();
        desk.click_on("edit-layout");
        assert_eq!((desk.told(), desk.ran.starts()), (Placement::Kept, 1));
        ends(&mut desk);
        desk.pass(60_000);
        assert!(!desk.runs(), "{way}");
        assert_eq!(desk.ran.starts(), 1, "{way}: nothing starts in Edit");
        desk.click_on("edit-cancel");
        assert_eq!((desk.told(), desk.ran.starts()), (Placement::Shown, 2));
        assert!(desk.runs() && desk.shows("drawn"), "{way}: Edit is over");
    }
}

/// A Stop holds when Edit ends too: what the person does in the widget then starts its plugin.
#[gpui::test]
fn one_that_is_stopped_in_edit_waits_for_the_person(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    desk.click_on("edit-layout");
    let of = id(owner(WIDGET));
    desk.control().stop(of).expect("it is there");
    desk.follow();
    desk.click_on("edit-cancel");
    desk.pass(60_000);
    assert_eq!((desk.told(), desk.ran.starts()), (Placement::Shown, 1));
    assert!(!desk.runs() && desk.shows("file"), "it has its view file");
    desk.click("send");
    assert!(desk.runs() && desk.shows("drawn"));
    assert_eq!(desk.ran.starts(), 2);
}

/// Editing opens the Sidebar on screen, with a widget that was out of view until then: it is locked
/// as any other.
#[gpui::test]
fn a_widget_of_a_closed_region_is_locked_in_edit(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.places_in("sidebar");
    desk.click_on("edit-conclude");
    desk.app.update(|wb, _, cx| wb.toggle_sidebar(cx));
    desk.follow();
    assert_eq!(desk.told(), Placement::Hidden);
    desk.click_on("edit-layout");
    assert_eq!(desk.told(), Placement::Hidden);
    let said = desk.said();
    desk.click("send");
    assert_eq!(desk.said(), said);
}

/// What the person tried and did not keep never ran, and the host has it closed.
#[gpui::test]
fn a_widget_that_was_only_tried_starts_nothing(cx: &mut TestAppContext) {
    for gives_up in [["edit-cancel"].as_slice(), &["edit-undo", "edit-conclude"]] {
        let mut desk = Desk::alone(cx, |_| {});
        desk.places();
        assert_eq!(desk.told(), Placement::Hidden);
        for id in gives_up {
            desk.click_on(id);
        }
        desk.pass(60_000);
        let after = (desk.told(), desk.ran.starts());
        assert_eq!(after, (Placement::Closed, 0), "{gives_up:?}");
        assert_eq!(desk.count("file"), 0, "{gives_up:?}");
    }
}

/// Two bars have the widget and a third does not: with each switch it is where the bar in use has
/// it, once on screen, and its plugin goes on.
#[gpui::test]
fn a_widget_of_two_bars_is_on_screen_once(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.places_in("sidebar");
    for (own, members) in [("with", vec![type_of(WIDGET)]), ("without", Vec::new())] {
        let bar = UserBar {
            id: format!("bar:{own}"),
            name: own.into(),
            user_named: true,
            icon: "widgets".into(),
            archived: false,
            members,
            positions: Default::default(),
        };
        desk.app.update(|wb, _, cx| {
            let store = &mut wb.store.waited();
            let saved = wb.session.save_bar(&bar, &wb.ports.surfaces, store);
            saved.expect("the bar in the draft");
            cx.notify();
        });
    }
    desk.click_on("edit-conclude");
    // The one that was made last is in use.
    assert_eq!((desk.told(), desk.ran.starts()), (Placement::Closed, 0));
    let steps = [
        ("rail-home", 1),
        ("rail-bar-bar-with", 1),
        ("rail-bar-bar-without", 0),
        ("rail-bar-bar-with", 1),
        ("rail-home", 1),
    ];
    for (bar, times) in steps {
        desk.click_on(bar);
        assert_eq!(desk.count("drawn"), times, "{bar}");
        let at = [Placement::Closed, Placement::Shown][times];
        assert_eq!(desk.told(), at, "{bar}");
    }
    assert_eq!(desk.ran.starts(), 1);
}

/// While the Sidebar is peeked it is twice in the frame, and the area is in the one that answers.
#[gpui::test]
fn a_peeked_sidebar_has_one_area_which_answers(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.places_in("sidebar");
    desk.click_on("edit-conclude");
    desk.app.update(|wb, _, cx| {
        wb.regions.floating = true;
        wb.regions.peek = true;
        cx.notify();
    });
    desk.follow();
    let view = desk.view();
    for place in ["", "floating-"] {
        let name = format!("widget-plugin-{place}{view}");
        assert!(desk.app.exists(&name), "the Sidebar is there twice");
    }
    assert_eq!((desk.count("drawn"), desk.told()), (1, Placement::Shown));
    let said = desk.said();
    desk.click("send");
    assert_eq!(desk.said(), said + 1);
    assert_eq!(desk.ran.starts(), 1);
}
