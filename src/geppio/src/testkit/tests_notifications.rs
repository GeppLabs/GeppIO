//! The panel behind the bell: the entries of GeppIO and of a plugin, and what its controls do, by
//! their ids. The list's own rules are tested in `geppio_app_core::notifications`.
use geppio_app_core::notifications::{Level, Notification};
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_explorer::element;
use super::tests_said::Voice;
use crate::i18n::{Locale, Msg, Preference, Text, Tr};
use crate::workbench::Workbench;

/// The name of the plugin that posts, the same in every language.
const PLUGIN: &str = "Agenda 24";

/// How many the person has not read, as the bell shows.
fn unread(app: &ViewTest<Workbench>) -> usize {
    app.read(|wb, _| wb.panels.notifications.unread())
}

/// The entries on screen among the three that the test posts, by their numbers.
fn shown(app: &mut ViewTest<Workbench>) -> Vec<u64> {
    let there = |number: &u64| app.exists(&format!("notification-{number}"));
    (1..=3).filter(there).collect()
}

#[gpui::test]
fn the_panel_behind_the_bell_reads_and_takes_away(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    let mut voice = Voice::of(app);
    app.update(|wb, _, cx| {
        let list = &mut wb.panels.notifications;
        let text = Text::new(Msg::EditSaveFailed);
        let own = Notification::own("test", Level::Error, Msg::CommonNotes, text, 0.0);
        list.post(own);
        for subject in ["one", "two"] {
            let theirs =
                Notification::of_plugin("test", PLUGIN, subject, Level::Info, "Saved", 0.0);
            list.post(theirs);
        }
        cx.notify();
    });
    app.settle();
    assert_eq!(voice.said(app), [], "the list says nothing aloud");
    app.click("bell");
    assert_eq!((shown(app), unread(app)), (vec![1, 2, 3], 3));

    // GeppIO's words are those of the person's language, and a plugin's stay as they are.
    for (language, locale) in [
        (Preference::En, Locale::En),
        (Preference::PtBr, Locale::PtBr),
    ] {
        app.update(|wb, _, cx| wb.set_language(language, cx));
        let tr = Tr(locale);
        let own = tr.t(Msg::CommonNotes);
        for (id, title) in [("notification-1", &*own), ("notification-2", PLUGIN)] {
            let named = tr.f(Msg::NotificationsMarkReadNamed, &[title]);
            assert_eq!(element(app, id).name, Some(named), "{id} in {locale:?}");
        }
    }

    app.click("notification-1");
    assert_eq!((shown(app), unread(app)), (vec![1, 2, 3], 2));
    app.click("notification-dismiss-2");
    assert_eq!((shown(app), unread(app)), (vec![1, 3], 1));
    app.click("notifications-read-all");
    assert_eq!((shown(app), unread(app)), (vec![1, 3], 0));
    app.click("notifications-clear");
    assert_eq!((shown(app), unread(app)), (vec![], 0));
}
