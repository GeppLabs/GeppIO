//! What the person is told of the plugins: each sentence in both languages, one entry for each
//! thing for as long as it is so, and the toast of what was not saved. What a disk that fails comes
//! to is tested where the files are (`geppio_plugin_host`, `geppio_app_core::plugins`).

use std::sync::Arc;
use std::time::Duration;

use geppio_app_core::notifications::{Action, MAX_NOTIFICATIONS};
use geppio_app_core::plugins::{Installed, RuntimeProblem};
use geppio_app_core::toasts::TOAST_MS;
use geppio_plugin_api::{PluginId, PluginRef, Publisher, manifest};
use geppio_plugin_host::{HostError, Installation};
use geppui::testing::ViewTest;
use gpui::TestAppContext;
use serde_json::json;

use super::*;
use crate::i18n::TextArg;
use crate::testkit;
use crate::workbench::Workbench;

fn id(n: u8) -> InstallationId {
    InstallationId::from_bytes([n; 16])
}

/// GeppIO with the plugins 1 and 2, named alike.
fn had() -> Had {
    had_of(2)
}

/// GeppIO with the plugins from 1 to `last`, named alike.
fn had_of(last: u8) -> Had {
    let one = |n: u8| {
        let name = format!("acme.notes-{n}");
        let text = json!({
            "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": name,
            "name": {"en": "Notes", "pt-BR": "Notas"}, "pluginVersion": "1.0.0",
            "entry": "main.js", "activation": "onDemand",
            "texts": {"en": "texts/en.json", "pt-BR": "texts/pt-br.json"},
            "capabilities": [], "exposes": [], "consumes": [], "contributes": {},
        });
        let plugin = PluginRef {
            publisher: Publisher::Local,
            id: PluginId::parse(&name).expect("an id of the tests"),
        };
        Installed {
            installation: Installation::new(plugin, id(n)),
            manifest: manifest::parse(text.to_string().as_bytes()).expect("a manifest"),
            code: Arc::default(),
            enabled: true,
        }
    };
    Had {
        installed: (1..=last).map(one).collect(),
        ..Had::default()
    }
}

/// How the files `which` stand now.
fn stand(which: &[(OwnFile, FileState)]) -> Report {
    Report {
        files: which.iter().copied().collect(),
        ..Report::default()
    }
}

fn over(over: Over) -> Report {
    Report {
        over: Some(over),
        ..Report::default()
    }
}

/// The list behind the bell and the toasts, and what is told in them.
struct Bell {
    bell: PluginsBell,
    list: Notifications,
    toasts: Toasts,
    locale: Locale,
    now: f64,
}

impl Bell {
    fn new(locale: Locale) -> Bell {
        Bell {
            bell: PluginsBell::of(&had()),
            list: Notifications::default(),
            toasts: Toasts::default(),
            locale,
            now: 0.0,
        }
    }

    /// Follows `report`, once no toast shows any more. What one says then.
    fn follow(&mut self, report: &Report) -> Option<String> {
        self.now += TOAST_MS;
        self.follow_now(report)
    }

    /// The same at once after the one before.
    fn follow_now(&mut self, report: &Report) -> Option<String> {
        assert!(PluginsBell::is_for(report));
        self.bell.follow(report, &mut self.list, self.locale, 7.0);
        self.says()
    }

    /// What a new toast says now.
    fn says(&mut self) -> Option<String> {
        if !self.bell.says(&mut self.toasts, self.locale, self.now) {
            return None;
        }
        let text = self.toasts.text(self.now, false).expect("it shows");
        Some(self.shown(text))
    }

    fn shown(&self, text: &Text) -> String {
        text.render(match self.locale {
            Locale::En => geppio_i18n::Locale::En,
            Locale::PtBr => geppio_i18n::Locale::PtBr,
        })
    }

    /// The subjects in the list, newest first.
    fn subjects(&self) -> Vec<String> {
        let items = self.list.items().iter();
        items.map(|item| item.subject.clone()).collect()
    }
}

const GRANTS: OwnFile = OwnFile::Grants;

fn data(n: u8) -> OwnFile {
    OwnFile::Data(id(n))
}

/// Each thing that can be told, its words in English and in pt-BR, and whether a toast says it too.
#[test]
fn each_failure_has_its_sentence_in_both_languages() {
    let refused = Report {
        refused: vec![(id(1), HostError::OtherPlugin)],
        ..Report::default()
    };
    let unmade = Over::NoRuntime(RuntimeProblem("a cause".to_owned()));
    let start = (
        "Plugins could not start. GeppIO works without them.",
        "N\u{e3}o foi poss\u{ed}vel iniciar os plugins. O GeppIO funciona sem eles.",
    );
    let cases = [
        (over(unmade), start, false),
        (over(Over::WritesLate), start, false),
        (
            over(Over::Panicked),
            (
                "Plugins stopped because of an error in GeppIO. To start them, close GeppIO and \
                 open it again.",
                "Os plugins pararam por causa de um erro no GeppIO. Para inici\u{e1}-los, feche o \
                 GeppIO e abra de novo.",
            ),
            false,
        ),
        (
            refused,
            (
                "Notes: this plugin could not be read and did not start.",
                "Notas: n\u{e3}o foi poss\u{ed}vel ler este plugin, e ele n\u{e3}o iniciou.",
            ),
            false,
        ),
        (
            stand(&[(GRANTS, FileState::Unread)]),
            (
                "Plugin permissions could not be read. What you allowed before does not count, and \
                 new choices are not saved. The file was kept. To try again, close GeppIO and open \
                 it again.",
                "N\u{e3}o foi poss\u{ed}vel ler as permiss\u{f5}es dos plugins. O que voc\u{ea} \
                 j\u{e1} permitiu n\u{e3}o vale, e novas escolhas n\u{e3}o s\u{e3}o salvas. O \
                 arquivo foi mantido. Para tentar outra vez, feche o GeppIO e abra de novo.",
            ),
            false,
        ),
        (
            stand(&[(GRANTS, FileState::Unsaved)]),
            (
                "Plugin permissions could not be saved. What you last allowed or took away counts \
                 only until GeppIO closes.",
                "N\u{e3}o foi poss\u{ed}vel salvar as permiss\u{f5}es dos plugins. O que \
                 voc\u{ea} permitiu ou retirou por \u{fa}ltimo vale s\u{f3} at\u{e9} o GeppIO \
                 fechar.",
            ),
            true,
        ),
        (
            stand(&[(data(1), FileState::Unread)]),
            (
                "Notes: its saved data could not be read. The file was kept, and nothing new is \
                 saved. To try again, close GeppIO and open it again.",
                "Notas: n\u{e3}o foi poss\u{ed}vel ler os dados salvos. O arquivo foi mantido, e \
                 nada novo \u{e9} salvo. Para tentar outra vez, feche o GeppIO e abra de novo.",
            ),
            false,
        ),
        (
            stand(&[(data(1), FileState::Unsaved)]),
            (
                "Notes: its data could not be saved. If GeppIO closes now, what changed since the \
                 last save may be lost.",
                "Notas: n\u{e3}o foi poss\u{ed}vel salvar os dados. Se o GeppIO fechar agora, o \
                 que mudou desde o \u{fa}ltimo salvamento pode se perder.",
            ),
            true,
        ),
    ];
    for (report, (en, pt_br), toast) in cases {
        for (locale, says) in [(Locale::En, en), (Locale::PtBr, pt_br)] {
            let mut bell = Bell::new(locale);
            let toasts = bell.follow(&report);
            let [item] = bell.list.items() else {
                panic!("one entry: {:?}", bell.list.items());
            };
            let TextArg::Text(message) = &item.message else {
                panic!("a message of GeppIO: {:?}", item.message);
            };
            assert_eq!(bell.shown(message), says);
            assert_eq!(toasts.as_deref(), toast.then_some(says));
            assert_eq!(item.owner, Owner::Geppio);
            assert_eq!((item.level, item.at), (Level::Warning, 7.0));
            assert_eq!(item.title, Msg::PluginsTitle.into());
        }
    }
}

/// The end of the thread that the application asked for is no failure.
#[test]
fn the_end_of_the_application_tells_nothing() {
    let mut bell = Bell::new(Locale::En);
    assert_eq!(bell.follow(&over(Over::Ended)), None);
    assert!(bell.list.items().is_empty());
    assert!(!PluginsBell::is_for(&Report::default()));
}

/// The entry of a file says which it is, so that a person can put a copy back; the others name none.
#[test]
fn an_entry_of_a_file_says_where_it_is() {
    let mut bell = Bell::new(Locale::En);
    bell.follow(&stand(&[
        (GRANTS, FileState::Unread),
        (data(1), FileState::Unread),
        (data(2), FileState::Unsaved),
    ]));
    bell.follow(&over(Over::Panicked));
    let places = bell.list.items().iter().map(|item| item.detail.clone());
    let places: Vec<_> = places.collect();
    let of = |n: usize| {
        let file = data_file::file_name(&had().installed[n].installation).expect("a name");
        Some(format!("plugin-data/{}", file.as_str()))
    };
    let grants = Some("plugin-grants.json".to_owned());
    assert_eq!(places, [None, of(1), of(0), grants]);
}

/// An entry goes by itself once it is so no more, and only that one.
#[test]
fn an_entry_goes_when_what_it_tells_is_over() {
    let mut bell = Bell::new(Locale::En);
    bell.follow(&stand(&[
        (GRANTS, FileState::Unsaved),
        (data(1), FileState::Unsaved),
        (data(2), FileState::Unread),
    ]));
    assert_eq!(bell.list.items().len(), 3);
    bell.follow(&stand(&[(data(1), FileState::Well)]));
    let left = [format!("plugin-data-{}", id(2)), "plugin-grants".to_owned()];
    assert_eq!(bell.subjects(), left);
    bell.follow(&stand(&[
        (GRANTS, FileState::Well),
        (data(2), FileState::Well),
    ]));
    assert!(bell.list.items().is_empty());
}

/// However many plugins fail after it, in one report too, the entry of the permissions stays: nobody
/// would post it again.
#[test]
fn the_entry_of_the_permissions_is_pushed_out_by_no_plugins() {
    let last = u8::try_from(MAX_NOTIFICATIONS).expect("few");
    let mut bell = Bell::new(Locale::En);
    bell.bell = PluginsBell::of(&had_of(last));
    let files = std::iter::once(GRANTS).chain((1..=last).map(data));
    let files: Vec<_> = files.map(|file| (file, FileState::Unsaved)).collect();
    bell.follow(&stand(&files));
    let subjects = bell.subjects();
    assert_eq!((files.len(), subjects.len()), (21, 20));
    let kept = [format!("plugin-data-{}", id(2)), "plugin-grants".to_owned()];
    assert_eq!(subjects[18..], kept);
}

/// The permissions are said before any plugin's data and at once, over the toast of another too. The
/// data waits, and what is saved by then is said no more.
#[test]
fn the_permissions_are_said_first_and_what_waits_is_said_only_while_it_is_so() {
    let mut bell = Bell::new(Locale::En);
    let own = |n| (data(n), FileState::Unsaved);
    let data_says = bell
        .follow(&stand(&[own(1), own(2)]))
        .expect("the first one");
    let says = bell.follow_now(&stand(&[(GRANTS, FileState::Unsaved)]));
    let grants = Text::from(Msg::PluginsPermissionsUnsaved);
    assert_eq!(says, Some(bell.shown(&grants)));
    assert_ne!(says, Some(data_says));
    assert_eq!(bell.says(), None, "it shows still");
    bell.follow_now(&stand(&[(data(2), FileState::Well)]));
    bell.now += TOAST_MS;
    assert_eq!(bell.says(), None, "it is saved");
}

/// Dismissed, an entry stays away until the same begins again. The toast comes once for a file.
#[test]
fn a_dismissed_entry_comes_back_only_when_it_begins_again() {
    let mut bell = Bell::new(Locale::En);
    let unsaved = stand(&[(GRANTS, FileState::Unsaved)]);
    assert!(bell.follow(&unsaved).is_some());
    let number = bell.list.items()[0].number;
    bell.list.act(Action::Dismiss(number));
    // Another thing is told, and nothing of this one.
    bell.follow(&stand(&[(data(1), FileState::Unread)]));
    assert_eq!(bell.subjects(), [format!("plugin-data-{}", id(1))]);
    bell.follow(&stand(&[(GRANTS, FileState::Well)]));
    assert_eq!(bell.follow(&unsaved), None, "it was said");
    assert_eq!(bell.subjects()[0], "plugin-grants");
    // Another file has a toast of its own.
    let other = stand(&[(data(1), FileState::Unsaved)]);
    assert!(bell.follow(&other).is_some());
    assert_eq!(bell.list.items().len(), 2, "in the place of the first one");
}

/// What the host tells of a plugin that GeppIO did not have as it opened has no name to be told by.
#[test]
fn a_plugin_that_has_no_name_here_is_not_told_of() {
    let mut bell = Bell::new(Locale::En);
    let mut report = stand(&[(data(9), FileState::Unread)]);
    report.refused = vec![(id(9), HostError::Unknown)];
    assert_eq!(bell.follow(&report), None);
    assert!(bell.list.items().is_empty());
}

/// In the window: two files in one report, and one toast at a time. The second waits for a report
/// after the first is over, and only then counts as said; two plugins of one name are two.
#[gpui::test]
fn two_files_of_one_report_are_said_one_after_the_other(cx: &mut TestAppContext) {
    let data_says = Text::with(Msg::PluginsDataUnsaved, ["Notas"]);
    let grants_say = Text::from(Msg::PluginsPermissionsUnsaved);
    let cases = [
        ([GRANTS, data(1)], [grants_say, data_says.clone()]),
        ([data(1), data(2)], [data_says.clone(), data_says]),
    ];
    for (files, [first, second]) in cases {
        let mut app: ViewTest<Workbench> = testkit::open(cx);
        let tells = |app: &mut ViewTest<Workbench>, report: Report| {
            app.update(|wb, _, cx| wb.tell_of_plugins(&report, cx));
        };
        let toast = |app: &ViewTest<Workbench>| {
            app.read(|wb, cx| wb.toasts.text(geppui::now(cx), false).cloned())
        };
        app.update(|wb, _, _| wb.have_plugins(&had()));
        tells(
            &mut app,
            stand(&files.map(|file| (file, FileState::Unsaved))),
        );
        assert_eq!(app.read(|wb, _| wb.panels.notifications.unread()), 2);
        assert_eq!(toast(&app), Some(first.clone()));
        // The next report may come a frame later.
        tells(&mut app, Report::default());
        assert_eq!(toast(&app), Some(first), "it has its time");
        let over = Duration::from_millis(TOAST_MS as u64);
        app.advance(over);
        assert_eq!(toast(&app), None);
        tells(&mut app, Report::default());
        assert_eq!(toast(&app), Some(second));
        app.advance(over);
        tells(&mut app, Report::default());
        assert_eq!(toast(&app), None, "each once");
    }
}

/// In the window: the bell has its mark, nothing opens by itself, and the entry and the toast say it.
#[gpui::test]
fn the_window_marks_the_bell_and_opens_nothing(cx: &mut TestAppContext) {
    let mut app: ViewTest<Workbench> = testkit::open(cx);
    app.update(|wb, _, cx| {
        wb.have_plugins(&had());
        wb.tell_of_plugins(&stand(&[(data(1), FileState::Unsaved)]), cx);
    });
    let says = Text::with(Msg::PluginsDataUnsaved, ["Notas"]);
    app.read(|wb, cx| {
        assert_eq!(wb.panels.notifications.unread(), 1);
        assert_eq!(wb.toasts.text(geppui::now(cx), false), Some(&says));
        assert!(wb.menu.is_none());
    });
    assert!(!app.exists("notification-1"), "nothing opened by itself");
    app.click("bell");
    assert!(app.exists("notification-1"));
    // It is solved while the list is open.
    app.update(|wb, _, cx| wb.tell_of_plugins(&stand(&[(data(1), FileState::Well)]), cx));
    assert!(!app.exists("notification-1"));
}
