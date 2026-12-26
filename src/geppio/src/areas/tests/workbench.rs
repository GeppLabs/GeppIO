//! The areas behind the application's own window: it follows the plugins' thread for them, and every
//! press and key in it is an act of the person, wherever it is.

use geppio_app_core::surfaces::{Factory, Surface as Contributed, Surfaces};

use super::*;
use crate::testkit::{self, tests_rest::MEMORY_TICK};
use crate::workbench::Workbench;

/// The application's window once it has areas for plugins that nothing here starts.
fn opened(cx: &mut TestAppContext) -> ViewTest<Workbench> {
    let mut app = testkit::open(cx);
    app.update(|wb, window, cx| {
        let read = reads(&Views::default());
        wb.show_plugins(read, window, cx);
        cx.notify();
    });
    app
}

fn acts_of(app: &ViewTest<Workbench>) -> u64 {
    app.read(|_, cx| acts::last(cx))
}

/// A press counts once wherever it is in the window, also in what opens over it and keeps it, and
/// so does a key, whether or not something is bound to it.
#[gpui::test]
fn every_press_and_key_of_the_window_is_counted(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    assert_eq!(acts_of(&app), 0);
    app.click("plugins");
    assert_eq!(acts_of(&app), 1);
    // In what it opened, on nothing that acts.
    app.click("plugins-empty");
    assert_eq!(acts_of(&app), 2);
    app.press("escape");
    assert!(!app.exists("plugins-empty"), "the key closed it");
    assert_eq!(acts_of(&app), 3);
    app.press("f9");
    assert_eq!(acts_of(&app), 4);
    app.hover("rail-settings");
    assert_eq!(acts_of(&app), 4, "to point at something is no act");
}

/// The window is drawn again for what it reads as it draws. What marks its frames reads nothing of
/// the areas, so that a test build draws again where a release does, and nowhere else: whoever shows
/// an area reads it.
#[gpui::test]
fn areas_that_the_window_does_not_show_draw_no_frame(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    let areas = app.read(|wb, _| wb.plugins.areas.clone());
    let areas = areas.expect("it shows plugins");
    let frames = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.automation.renders);
    let before = frames(&app);
    app.update(|_, _, cx| areas.update(cx, |_, cx| cx.notify()));
    assert_eq!(frames(&app), before);
    app.update(|_, _, cx| cx.notify());
    assert_eq!(frames(&app), before + 1);
}

/// Without a plugin there is nothing to count for, and the window draws nothing more.
#[gpui::test]
fn without_plugins_nothing_is_counted(cx: &mut TestAppContext) {
    let mut app = testkit::open(cx);
    app.click("rail-settings");
    app.press("escape");
    assert_eq!(acts_of(&app), 0);
    assert!(app.read(|wb, _| wb.plugins.areas.is_none()));
}

/// It is caught from the first thing that the window draws: a widget is drawn long before the last
/// of its elements.
#[gpui::test]
#[should_panic(expected = "while a frame is drawn")]
fn nothing_is_said_while_the_window_draws_a_widget(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    app.update(|wb, _, cx| {
        let mut surfaces = Surfaces::default();
        for entry in crate::surfaces::entries() {
            let factory: Factory<Workbench> = Rc::new(|wb, _, _, cx| {
                let areas = wb.plugins.areas.as_ref().expect("it shows plugins");
                let _ = areas.update(cx, |areas, _| {
                    areas.speaker.say(Message::Locale(Locale::En))
                });
                div().into_any_element()
            });
            let entry = Contributed { factory, ..entry };
            surfaces.register(entry).expect("an id of its own");
        }
        wb.surfaces = surfaces;
        cx.notify();
    });
    app.click("edit-layout");
    app.click("catalog-tile-host-file-editor");
    app.click("catalog-place-main");
}

/// The window's own task has the areas follow what the thread tells, a frame apart, and lets them
/// know that it is over. At rest it asks for nothing.
#[gpui::test]
fn the_window_follows_the_plugins_for_its_areas(cx: &mut TestAppContext) {
    let mut app = opened(cx);
    let plugins = app.read(|wb, _| wb.plugins.held.thread.clone());
    let clock = ManualClock::new(now());
    let runtime = MemoryRuntime::with_clock(clock.clone());
    let (mut host, _) = hosted(&plugins, runtime, &clock);
    app.update(|wb, window, cx| wb.follow_plugins(window, cx));
    let known = |app: &ViewTest<Workbench>| {
        app.read(|wb, cx| {
            let areas = wb.plugins.areas.as_ref().expect("it shows plugins");
            areas.read(cx).owners.len()
        })
    };
    // What its start told is taken, and a frame is over since.
    app.advance(Duration::from_millis(16));
    assert_eq!(known(&app), 0);
    host.settle();
    app.settle();
    assert_eq!(known(&app), PLUGINS.len());
    let given = app.read(|wb, cx| {
        let areas = wb.plugins.areas.as_ref().expect("it shows plugins");
        let mut owners = areas.read(cx).owners.values();
        owners.all(|owner| owner.texts == record::Given::Sent)
    });
    assert!(given, "their files are read, and the thread has the tables");
    // Once the frame after the last report is over, nothing waits but what the window has anyway.
    app.fire_timers();
    app.assert_quiet_except_timers(&MEMORY_TICK);
    host.end(geppio_app_core::plugins::Over::Ended);
    app.advance(Duration::from_millis(16));
    assert_eq!(known(&app), 0, "no area is wanted");
}
