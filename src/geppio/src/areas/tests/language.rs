//! What a person reads in an area is in their language, also what was drawn before they changed it.

use super::*;

/// The texts of the plugin's tables and its name change with the language, and nothing of the
/// plugin starts, ends or draws again for it: its thread hears of the language once, for the runs
/// that start later.
#[gpui::test]
fn the_language_changes_the_tables_texts_and_restarts_nothing(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "three"]);
    held.drawn(
        "one",
        &column(&[text("t", "drawn"), control("button", "go")]),
    );
    let own = |held: &mut Held, widget: &str| {
        held.whole(widget);
        let id = held.area(widget, |area| area.id.clone());
        let mut all = held.app.elements().into_iter();
        let area = all.find(|shown| shown.id == id).expect("it is drawn");
        area.name.map(|name| name.to_string())
    };
    assert_eq!(held.says("one", "go").as_deref(), Some("Go"));
    let name = "Content of the plugin Notes";
    assert_eq!(own(&mut held, "one").as_deref(), Some(name));
    let (ran, said) = (held.ran.runs(), held.said());
    held.app.update(|_, _, cx| speaks(Preference::PtBr, cx));
    // Before the thread did anything.
    for (widget, button) in [("one", "go"), ("three", "send")] {
        assert_eq!(held.says(widget, button).as_deref(), Some("Ir"));
        let name = "Conte\u{fa}do do plugin Notas";
        assert_eq!(own(&mut held, widget).as_deref(), Some(name));
    }
    assert_eq!(held.says("one", "t").as_deref(), Some("drawn"));
    held.follow();
    assert_eq!((held.ran.runs(), held.said()), (ran, said + 1));
    assert_eq!(held.ran.stops(), 0);
    // The same language again is nothing new.
    held.app.update(|_, _, cx| speaks(Preference::PtBr, cx));
    assert!(!held.woken());
    assert_eq!(held.said(), said + 1);

    // A run that starts from here on is told it.
    held.host.host().runtime().inner().take_received();
    let stopped = held.plugins.send(Message::Stop(at("one").0));
    assert!(stopped.is_ok());
    held.wants(&[]);
    held.shows(&["one"]);
    let received = held.host.host().runtime().inner().take_received();
    let told = received.into_iter().filter_map(|(_, frame)| match frame {
        ToGuest::Init(init) => Some(init.locale),
        _ => None,
    });
    assert_eq!(told.collect::<Vec<_>>(), [Locale::PtBr]);
}

/// A tree that was being prepared as the language changed shows for a moment in the one before, and
/// is prepared again: what stays is in the new one.
#[gpui::test]
fn a_tree_prepared_in_the_language_before_is_prepared_again(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.draws("one", &control("button", "go"));
    held.looks();
    let report = held.plugins.take();
    held.app.update(|shell, window, cx| {
        shell.areas.update(cx, |areas, cx| {
            areas.follow(report, window, cx);
            assert!(areas.under.is_some());
        });
        speaks(Preference::PtBr, cx);
    });
    assert_eq!(held.says("one", "go").as_deref(), Some("Ir"));
}
