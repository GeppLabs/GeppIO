//! What the window does of the plugins' thread: the pace at which it takes what it tells, and what
//! it notes of it.

use std::cell::Cell;
use std::path::Path;
use std::pin::pin;
use std::sync::mpsc::{Receiver, channel};
use std::task::{Context as Task, Waker};

use geppio_app_core::plugins::{Installed, Known, listed_as};
use geppio_plugin_api::Locale;
use geppio_plugin_engine::EngineError;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::*;
use crate::i18n::{Msg, Text, TextArg};
use crate::options::Options;
use crate::plugins_start::tests::{NOWHERE, PATIENCE, alone, had, installation, known, ticker};
use crate::plugins_start::{run, start_of};
use crate::projects_fs::FILE;
use crate::projects_fs::tests::plugins::Reader;
use crate::testkit;
use crate::writes::Writes;

/// However often the thread tells something, it is taken once a frame, at once when a frame passed
/// since the last, and never without something told.
#[test]
fn what_is_told_within_a_frame_is_taken_once_at_its_end() {
    let (changed, frame) = (Arc::new(Signal::default()), Arc::new(Signal::default()));
    let (taken, goes_on) = (Cell::new(0), Cell::new(true));
    let take = || {
        taken.set(taken.get() + 1);
        goes_on.get()
    };
    let mut task = pin!(each_frame(&changed, take, || frame.wait()));
    let mut over = || {
        let mut polled = Task::from_waker(Waker::noop());
        task.as_mut().poll(&mut polled).is_ready()
    };
    assert!(!over());
    assert_eq!(taken.get(), 0, "nothing was told");
    for _ in 0..100 {
        changed.notify();
        assert!(!over());
        assert_eq!(taken.get(), 1);
    }
    for _ in 0..2 {
        frame.notify();
        assert!(!over());
        assert_eq!(taken.get(), 2, "the frame's, and nothing after it");
    }
    goes_on.set(false);
    changed.notify();
    assert!(over());
    assert_eq!(taken.get(), 3);
}

/// The notes in the data folder at `root`, the oldest first, each without its first lines (the
/// version and the time).
fn notes(root: &Path) -> Vec<String> {
    let Ok(files) = std::fs::read_dir(root.join("diagnostics")) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = files.map(|file| file.expect("listed").path()).collect();
    paths.sort();
    let note = |path| {
        let text = std::fs::read_to_string(path).expect("a note");
        let (_, told) = text.split_once("\n\n").expect("its first lines");
        told.to_owned()
    };
    paths.iter().map(note).collect()
}

/// What the list behind the bell says, the newest first.
fn told(app: &ViewTest<Workbench>) -> Vec<TextArg> {
    app.read(|wb, _| {
        let items = wb.panels.notifications.items().iter();
        items.map(|item| item.message.clone()).collect()
    })
}

/// Whether a task of the window waits for what the plugins' thread tells: it holds the signal, as
/// the handle does.
fn followed(plugins: &Plugins) -> bool {
    Arc::strong_count(&plugins.changed()) > 2
}

/// The application over the data folder at `root` with the plugins of `had`, and their thread's
/// handle; the folder's writer runs unless there is none.
fn opened(
    cx: &mut TestAppContext,
    root: &testkit::Profile,
    writes: bool,
    had: Had,
) -> (ViewTest<Workbench>, Plugins) {
    // The writer and the plugins' thread wake the window.
    cx.executor().allow_parking();
    let profile = testkit::served_profile(&root.0);
    let writes = writes.then(|| Writes::start(&profile).expect("a writer"));
    let options = Options {
        profile: Some(profile),
        writes,
        plugins: had,
        ..testkit::options()
    };
    let app = testkit::open_with(cx, options);
    let plugins = app.read(|wb, _| wb.plugins.held.thread.clone());
    (app, plugins)
}

/// A start whose engine cannot be loaded, once `held` lets it say so.
fn fails(plugins: &Plugins, held: Receiver<()>) {
    let load = move || {
        let _ = held.recv();
        Err(EngineError::Unpack)
    };
    let start = start_of(had(vec![ticker()]), NOWHERE, Locale::En);
    run(plugins, start, load).expect("a thread");
}

const UNPACK: &str = "No plugin runs: the embedded engine module could not be unpacked.\n";

/// A data folder whose list of projects is [`SHARED`].
fn sharing() -> testkit::Profile {
    let root = testkit::Profile::create();
    std::fs::write(root.0.join(FILE), SHARED).expect("the list's file");
    root
}

/// The list's file.
fn list(root: &testkit::Profile) -> String {
    std::fs::read_to_string(root.0.join(FILE)).expect("the list's file")
}

/// Which plugins there are was not read, and the engine cannot be loaded. Neither takes back what
/// the person shared.
#[gpui::test]
fn why_no_plugin_runs_is_noted(cx: &mut TestAppContext) {
    let root = sharing();
    let (mut app, plugins) = opened(cx, &root, true, Had::default());
    assert!(
        !plugins.running() && !followed(&plugins),
        "it has no plugin"
    );
    fails(&plugins, channel().1);
    // Over before the window follows it.
    let changed = plugins.changed();
    assert!(changed.hold(PATIENCE));
    changed.notify();
    drop(changed);
    app.update(|wb, window, cx| wb.follow_plugins(window, cx));
    app.settle();
    assert_eq!(notes(&root.0), [UNPACK]);
    assert!(!followed(&plugins), "nothing more comes");
    assert_eq!(list(&root), SHARED);
}

/// The list was read for the plugin, which is installed, and then no engine ran it: what was shared
/// with it stays.
#[gpui::test]
fn a_start_that_is_refused_is_noted(cx: &mut TestAppContext) {
    let root = sharing();
    let (mut app, plugins) = opened(cx, &root, true, Had::default());
    let (release, held) = channel();
    fails(&plugins, held);
    app.update(|wb, window, cx| wb.start_plugins(&had(vec![ticker()]), window, cx));
    app.settle();
    let why = "No plugin runs: an earlier start of them is not over.\n";
    assert_eq!(notes(&root.0), [why]);
    drop(release);
    assert!(plugins.end(PATIENCE));
    app.settle();
    let read = app.read(|wb, _| wb.explorer.projects().readable());
    assert_eq!(read.expect("the list was read").projects().len(), 1);
    assert_eq!(list(&root), SHARED);
}

/// Without the writer what plugins were allowed is not read and what they keep is lost, so none
/// runs; that is noted, which needs no writer.
#[gpui::test]
fn where_nothing_can_be_written_no_plugin_starts(cx: &mut TestAppContext) {
    let root = testkit::Profile::create();
    let (mut app, plugins) = opened(cx, &root, false, had(vec![ticker()]));
    app.settle();
    assert!(!plugins.running() && !followed(&plugins));
    let why = "No plugin runs: nothing can be written in the data folder.\n";
    assert_eq!(notes(&root.0), [why]);
    assert_eq!(told(&app), [TextArg::from(Msg::PluginsNotStarted)]);
}

#[gpui::test]
fn without_a_data_folder_no_plugin_starts(cx: &mut TestAppContext) {
    let options = Options {
        plugins: had(vec![ticker()]),
        ..testkit::options()
    };
    let app = testkit::open_with(cx, options);
    let plugins = app.read(|wb, _| wb.plugins.held.thread.clone());
    assert!(!plugins.running() && !followed(&plugins));
    assert_eq!(plugins.take(), Report::default());
}

#[gpui::test]
fn disabled_plugins_alone_start_nothing_in_the_window(cx: &mut TestAppContext) {
    let root = sharing();
    let disabled = Installed {
        enabled: false,
        ..ticker()
    };
    let (app, plugins) = opened(cx, &root, true, had(vec![disabled]));
    assert!(!plugins.running() && !followed(&plugins));
    assert!(notes(&root.0).is_empty(), "which is as it should be");
    let read = app.read(|wb, _| wb.explorer.projects().readable());
    assert_eq!(read, None, "nobody needs the list of projects");
    assert_eq!(list(&root), SHARED);
}

/// One that was there before this start can be chosen at any time. The list may still name another
/// by the id of one that is new, until it was read and has nothing of that.
#[gpui::test]
fn a_new_plugin_is_offered_only_once_the_list_forgot_another_with_its_id(cx: &mut TestAppContext) {
    let root = testkit::Profile::create();
    let before = Installed {
        enabled: false,
        ..ticker()
    };
    let new = Installed {
        installation: installation(before.manifest.id().clone(), 2),
        ..before.clone()
    };
    let there = || known([&before.installation]);
    let had = Had {
        known: there(),
        ..had(vec![before.clone(), new.clone()])
    };
    let (app, _) = opened(cx, &root, false, had);
    let projects = Projects::new(None, None);
    let offered = || {
        let offered = app.read(|wb, cx| wb.plugins.to_choose(&projects, cx));
        let offered = offered.into_iter().map(|one| one.installation);
        offered.collect::<Vec<_>>()
    };
    let all = [&before.installation, &new.installation];
    let named = all.map(|one| listed_as(one).expect("a list can name it"));
    assert_eq!(offered(), named[..1]);
    projects.show_to(Plugins::default(), Viewers::new(all, &there()));
    assert_eq!(offered(), named[..1]);
    projects.load();
    assert_eq!(offered(), named);
}

/// It could run, but nobody read whether it is the one that the files mean.
#[gpui::test]
fn no_plugin_starts_while_the_record_of_them_is_unread(cx: &mut TestAppContext) {
    let root = sharing();
    let unread = Had {
        known: Known::Unread,
        ..had(vec![ticker()])
    };
    let (mut app, plugins) = opened(cx, &root, true, unread);
    app.settle();
    assert!(!plugins.running() && !followed(&plugins));
    assert_eq!(list(&root), SHARED);
}

/// What the thread tells as it ends is noted without the window, which is gone then; so is what the
/// window took and did not come to write.
#[test]
fn what_is_told_last_is_noted_at_the_end() {
    let root = testkit::Profile::create();
    let profile = testkit::served_profile(&root.0);
    let held = PluginsHeld::default();
    let (loading, reached) = channel();
    let load = move || {
        let _ = loading.send(());
        Err(EngineError::Unpack)
    };
    let start = start_of(had(vec![ticker()]), NOWHERE, Locale::En);
    run(&held.thread, start, load).expect("a thread");
    reached.recv_timeout(PATIENCE).expect("it loads");
    let leave = || held.leave(Some(&profile), None::<&Writer>, PATIENCE);
    leave();
    assert_eq!(notes(&root.0), [UNPACK]);
    // The window closes, and then the application ends: one note.
    leave();
    assert_eq!(notes(&root.0).len(), 1);
    let taken = Report {
        over: Some(Over::Panicked),
        ..Report::default()
    };
    assert!(held.told.add(&taken));
    leave();
    let notes = notes(&root.0);
    assert!(notes.len() == 2 && notes[1].contains("an unexpected error"));
}

/// The thread is late as the application ends: that is noted too, when there is time for it.
#[test]
fn an_end_that_did_not_wait_for_all_is_noted_when_there_is_time() {
    let root = testkit::Profile::create();
    let profile = testkit::served_profile(&root.0);
    let held = PluginsHeld::default();
    let (release, loading) = channel::<()>();
    fails(&held.thread, loading);
    let leave = |within| held.leave(Some(&profile), None::<&Writer>, within);
    leave(Duration::ZERO);
    assert!(notes(&root.0).is_empty(), "no time is left for a note");
    // The window closed, and then the application ends.
    leave(PATIENCE);
    let late = "The end of GeppIO did not wait for all that was left to write, so what plugins \
                changed last may be missing.\n";
    assert_eq!(notes(&root.0), [late]);
    drop(release);
}

/// A list with one project, which the plugin of [`ticker`] sees.
const SHARED: &str = r#"{"kind":"geppio-projects","version":2,"projects":[{
    "id":"00000000-0000-4000-8000-000000000001",
    "folders":[{"path":"C:\\work\\site","chain":"7:11:1000/7:6:1000/7:5:1000"}],
    "creator":{"app":"geppio-code"},
    "visibility":{"plugins":[{"publisher":"local","id":"acme.ticker",
        "installation":"01010101010101010101010101010101"}]},
    "trust":"trusted","created":1000}]}"#;

/// The list of projects is read as the plugins start, though no folder was opened, and what it
/// shares with one of them waits for it where its host looks. The application lets no plugin ask
/// yet, so the next host of the same handle does, which lets the same one.
#[gpui::test]
fn the_plugins_see_the_projects_that_were_shared_with_them(cx: &mut TestAppContext) {
    let _alone = alone();
    let root = sharing();
    let ticker = ticker();
    let (mut app, plugins) = opened(cx, &root, true, had(vec![ticker.clone()]));
    app.settle();
    let read = app.read(|wb, _| wb.explorer.projects().readable());
    assert_eq!(read.expect("the list was read").projects().len(), 1);
    assert!(plugins.end(PATIENCE));
    let mut reader = Reader::on(&plugins, &ticker.installation);
    let site = Some(vec![("site".to_owned(), true)]);
    assert_eq!(reader.sees(), site);

    // As the plugins start again, the views of before are gone at once, and the new ones are made
    // elsewhere: the interface's thread waits neither for the list nor for them.
    app.update(|wb, _, cx| {
        let one = &ticker.installation;
        let viewers = Viewers::new([one], &known([one]));
        wb.show_projects_to(plugins.clone(), viewers, cx);
        assert_eq!(reader.sees(), None);
    });
    app.settle();
    assert_eq!(reader.sees(), site);
}

/// The list shares its project with one that was uninstalled, whose id and number the plugin has
/// that is new at this start.
#[gpui::test]
fn a_plugin_that_is_new_sees_nothing_of_the_one_before_it(cx: &mut TestAppContext) {
    let _alone = alone();
    let root = sharing();
    let ticker = ticker();
    let new = Had {
        known: known([]),
        ..had(vec![ticker.clone()])
    };
    let (mut app, plugins) = opened(cx, &root, true, new);
    app.settle();
    assert!(plugins.end(PATIENCE));
    let mut reader = Reader::on(&plugins, &ticker.installation);
    assert_eq!(reader.sees(), Some(vec![]));
    let left = list(&root);
    assert!(left.contains("site") && !left.contains("acme.ticker"));
}

/// The whole way, from the options to the disk: the plugins the application has start with its
/// window, over the engine it ships, and the window takes what their thread tells.
#[gpui::test]
fn the_plugins_the_application_has_start_with_its_window(cx: &mut TestAppContext) {
    let _alone = alone();
    let root = testkit::Profile::create();
    // The same one twice: the second is refused, which is noted.
    let twice = had(vec![ticker(), ticker()]);
    let (mut app, plugins) = opened(cx, &root, true, twice);
    assert!(plugins.running() && followed(&plugins));
    let from = Instant::now();
    while notes(&root.0).is_empty() {
        assert!(from.elapsed() < PATIENCE, "the window took nothing");
        std::thread::yield_now();
        app.settle();
    }
    let id = ticker().installation.id();
    let refused = format!("Plugin {id}: it does not run, refused (");
    let [note]: [String; 1] = notes(&root.0).try_into().expect("one note");
    assert!(note.starts_with(&refused), "{note}");
    let locale = app.read(|_, cx| areas::locale(crate::i18n::choice(cx).locale()));
    let name = ticker().manifest.name().get(locale).to_owned();
    let says: [TextArg; 1] = [Text::with(Msg::PluginsRefused, [name]).into()];
    assert_eq!(told(&app), says);
    assert!(plugins.end(PATIENCE));
    app.advance(FRAME);
    assert!(!followed(&plugins), "it is over");
    assert_eq!(notes(&root.0).len(), 1, "its end is no problem");
    assert_eq!(told(&app), says);
}
