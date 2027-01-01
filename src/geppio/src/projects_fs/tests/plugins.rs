//! What the plugins see of the list, as a plugin that reads projects gets it from its host: what
//! was shared with it and not with one before it, no trust that ended or is not decided, and that
//! there is no list when there is none.

use std::cell::RefCell;
use std::rc::Rc;

use geppio_app_core::plugins::testing::ByHand;
use geppio_app_core::plugins::{Installed, Known, Start};
use geppio_core::projects::Visibility;
use geppio_plugin_api::protocol::{Event, MethodCall, ReplyError, ToGuest};
use geppio_plugin_api::{Capability, Json, Locale, manifest};
use geppio_plugin_host::authority::Policy;
use geppio_plugin_host::broker::Give;
use geppio_plugin_host::testing::{ManualClock, MemoryRuntime};
use geppio_plugin_host::{Installation, Lifetime, Monotonic, Now, Time};
use serde_json::Value;

use super::*;
use crate::plugins_start::tests::{installation, known};

const MOVED: &str = r"C:\other\app";
/// Another name inside the same folders.
const RENAMED: &str = r"C:\work\next";

/// A plugin that asks for its projects as it starts and each time that they changed, on a host
/// that the test turns.
pub(crate) struct Reader {
    host: ByHand<MemoryRuntime, MemoryDisk>,
    told: Rc<RefCell<Option<Result<Json, ReplyError>>>>,
}

impl Reader {
    /// The installation `of` on the host of `plugins`, where the person let it read projects.
    pub(crate) fn on(plugins: &Plugins, of: &Installation) -> Self {
        let id = of.plugin().id.to_string();
        let manifest = format!(
            r#"{{"kind": "geppio-plugin", "version": 1, "api": "1.1", "id": "{id}",
                "name": {{"en": "Reader"}}, "pluginVersion": "1.0.0", "entry": "main.js",
                "activation": "startup", "capabilities": [{{"name": "projects.read",
                    "purpose": {{"en": "Lists your projects."}}}}],
                "exposes": [], "consumes": []}}"#
        );
        let installed = Installed {
            installation: of.clone(),
            manifest: manifest::parse(manifest.as_bytes()).unwrap(),
            code: Arc::default(),
            enabled: true,
        };
        let start = Start {
            known: vec![of.clone()],
            installed: vec![installed],
            folder: None,
            policy: Policy::open(),
            locale: Locale::En,
            shown: true,
        };
        let told = Rc::<RefCell<Option<_>>>::default();
        let runtime = MemoryRuntime::new();
        let answers = Rc::clone(&told);
        runtime.script(&id, move || {
            let answers = Rc::clone(&answers);
            Box::new(move |frame, guest| match frame {
                ToGuest::Init(_) => {
                    guest.started();
                    guest.request(MethodCall::ProjectsList);
                }
                ToGuest::Event(Event::Projects) => {
                    guest.request(MethodCall::ProjectsList);
                }
                ToGuest::Reply { outcome, .. } => {
                    answers.replace(Some(outcome.clone()));
                }
                _ => {}
            })
        });
        let clock = ManualClock::new(Now {
            monotonic: Monotonic::from_millis(5_000_000),
            wall: Time::from_millis(NOW),
        });
        let host = ByHand::start(plugins, start, runtime, clock.boxed());
        let mut host = host.expect("the handle has no other host");
        let give = Give::Capability {
            capability: Capability::ProjectsRead,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        host.host().control().give(of.id(), give).unwrap();
        Self { host, told }
    }

    /// The projects it sees, each with whether it is trusted; `None` while there is no list.
    pub(crate) fn sees(&mut self) -> Option<Vec<(String, bool)>> {
        self.host.settle();
        let told = self.told.borrow();
        let value = match told.as_ref().expect("it asked") {
            Ok(value) => value.value(),
            Err(ReplyError::Unavailable) => return None,
            Err(other) => panic!("it may read projects: {other:?}"),
        };
        let project = |project: &Value| {
            let name = project["name"].as_str().unwrap().to_owned();
            (name, project["trusted"].as_bool().unwrap())
        };
        Some(value.as_array().unwrap().iter().map(project).collect())
    }
}

pub(super) fn own() -> Installation {
    installation(
        geppio_plugin_api::PluginId::parse("acme.reader").unwrap(),
        1,
    )
}

/// The reader over the list of `run`, which nobody read for it yet.
pub(super) fn reader(run: &Run) -> Reader {
    let plugins = Plugins::default();
    let own = own();
    let viewers = Viewers::new([&own], &known([&own]));
    run.projects.show_to(plugins.clone(), viewers);
    Reader::on(&plugins, &own)
}

/// The file says that every plugin sees each project of it, as another running copy of the
/// application would have written it.
pub(super) fn share_all(run: &Run) {
    let text = String::from_utf8(run.bytes().unwrap()).unwrap();
    let shared = text.replace(r#""visibility":"core""#, r#""visibility":"all""#);
    assert_ne!(shared, text);
    run.rewrite(shared.as_bytes());
}

/// The file says that [`own`] sees each project of it, and every other plugin none.
pub(super) fn share_with_own(run: &Run) {
    let text = String::from_utf8(run.bytes().unwrap()).unwrap();
    let own = own();
    let named = format!(
        r#""visibility":{{"plugins":[{{"publisher":"local","id":"{}","installation":"{}"}}]}}"#,
        own.plugin().id,
        own.id()
    );
    let shared = text.replace(r#""visibility":"all""#, &named);
    assert_ne!(shared, text);
    run.rewrite(shared.as_bytes());
}

/// The next run, with the folder [`APP`] in its list, trusted and shared, and [`SITE`] in none.
pub(super) fn shared(tag: &str) -> Run {
    let run = Run::new(tag);
    run.drives.put(APP, 11);
    run.drives.put(SITE, 12);
    run.open(APP);
    run.trust_all();
    share_all(&run);
    run.another()
}

pub(super) fn one(name: &str, trusted: bool) -> Option<Vec<(String, bool)>> {
    Some(vec![(name.to_owned(), trusted)])
}

fn app(trusted: bool) -> Option<Vec<(String, bool)>> {
    one("app", trusted)
}

/// No folder was opened in this run: the list is read for the plugins, and only then is there one
/// for them.
#[test]
fn the_plugins_see_what_was_shared_before_any_folder_is_opened() {
    let run = shared("projects-seen");
    let mut reader = reader(&run);
    let (saved, written) = (run.bytes(), run.disk.count(DiskStep::Replace));
    run.disk.forget_touched();
    assert_eq!(reader.sees(), None);
    assert_eq!(run.disk.touched(), Vec::<String>::new());
    run.projects.load();
    assert_eq!(reader.sees(), app(true));
    assert_eq!(run.bytes(), saved);
    assert_eq!(run.disk.count(DiskStep::Replace), written, "only read");
    assert!(run.projects.open().is_empty());
}

/// What the person opens is nobody's until they share it, and what another running copy took back
/// is gone with the next reading.
#[test]
fn a_plugin_sees_only_what_the_list_shares_with_it() {
    let run = shared("projects-only");
    let mut reader = reader(&run);
    run.open(SITE);
    assert_eq!(run.listed().unwrap(), [APP, SITE]);
    assert_eq!(reader.sees(), app(true));
    share_all(&run);
    run.open(SITE);
    let both = [app(true), one("site", false)].map(Option::unwrap).concat();
    assert_eq!(reader.sees(), Some(both));
    let text = String::from_utf8(run.bytes().unwrap()).unwrap();
    let taken = text.replace(r#""visibility":"all""#, r#""visibility":"core""#);
    run.rewrite(taken.as_bytes());
    run.open(SITE);
    assert_eq!(reader.sees(), Some(vec![]));
}

/// A whole drive is called by its letter until the person gives it a name.
#[test]
fn a_drive_that_is_a_project_has_its_letter_for_a_name() {
    let run = Run::new("projects-seen-drive");
    run.drives.put(r"D:\", 13);
    run.open(r"D:\");
    share_all(&run);
    let next = run.another();
    let mut reader = reader(&next);
    next.projects.load();
    assert_eq!(reader.sees(), one("D:", false));
}

/// The one that is installed now has the number and the id of one that was uninstalled: what the
/// list shares by name was shared with the other. The list forgets it as it is read, so at the
/// next start, when the plugin is one that was there before, nothing of it is left.
#[test]
fn a_plugin_that_comes_back_at_a_later_start_sees_nothing_of_before() {
    let run = shared("projects-back");
    share_with_own(&run);
    let own = own();
    let kept = run.bytes().unwrap();
    // Its files cannot be read at this start: it is still installed, and keeps what it has.
    let away = run.another();
    let viewers = Viewers::new([], &known([&own]));
    away.projects.show_to(Plugins::default(), viewers);
    away.projects.load();
    assert_eq!(run.bytes().unwrap(), kept);
    let mut there = reader(&run);
    run.projects.load();
    assert_eq!(there.sees(), app(true));

    let second = run.another();
    let plugins = Plugins::default();
    let viewers = || Viewers::new([&own], &known([]));
    second.projects.show_to(plugins.clone(), viewers());
    second.projects.load();
    let mut back = Reader::on(&plugins, &own);
    assert_eq!(back.sees(), Some(vec![]));
    let left = String::from_utf8(run.bytes().unwrap()).unwrap();
    assert!(!left.contains("acme.reader") && trusts(&run.saved(), 0));

    let third = run.another();
    let mut back = reader(&third);
    third.projects.load();
    assert_eq!(back.sees(), Some(vec![]));

    // The file could not be written then, and is with the next folder.
    run.rewrite(&kept);
    let fourth = run.another();
    let plugins = Plugins::default();
    fourth.projects.show_to(plugins.clone(), viewers());
    fourth.fail_writes(READINGS);
    fourth.projects.load();
    let mut back = Reader::on(&plugins, &own);
    assert_eq!(back.sees(), Some(vec![]));
    assert_eq!(run.bytes().unwrap(), kept);
    fourth.open(SITE);
    assert_eq!(back.sees(), Some(vec![]));
    let left = String::from_utf8(run.bytes().unwrap()).unwrap();
    assert!(!left.contains("acme.reader") && left.contains("site"));
}

/// The list may be this run's already as the plugins come to be known.
#[test]
fn what_a_plugin_that_is_gone_saw_goes_out_of_a_list_that_was_read_before() {
    let run = shared("projects-back-late");
    share_with_own(&run);
    run.open(SITE);
    let own = own();
    let plugins = Plugins::default();
    let viewers = Viewers::new([&own], &known([]));
    run.projects.show_to(plugins.clone(), viewers);
    let list = run.projects.readable().unwrap();
    assert_eq!(list.projects()[0].visibility(), &Visibility::Core);
    run.projects.load();
    assert_eq!(run.saved(), list);
    assert_eq!(Reader::on(&plugins, &own).sees(), Some(vec![]));
}

/// What the person shared is not lost by a start that does not know which plugins there are: none
/// is to run, or their record could not be read. Neither the reading nor a folder that is
/// registered takes it out of the file, and it is there again once they are known.
#[test]
fn what_was_shared_stays_while_nobody_knows_which_plugins_there_are() {
    let run = shared("projects-unread");
    share_with_own(&run);
    let own = own();
    let kept = run.bytes().unwrap();
    let shares = |run: &Run| {
        let text = String::from_utf8(run.bytes().unwrap()).unwrap();
        text.contains("acme.reader")
    };
    let none = run.another();
    none.projects.load();
    assert_eq!(run.bytes().unwrap(), kept);
    none.open(SITE);
    assert!(run.bytes().unwrap() != kept && shares(&run));

    let unread = run.another();
    let before = run.bytes().unwrap();
    let plugins = Plugins::default();
    let viewers = Viewers::new([&own], &Known::Unread);
    unread.projects.show_to(plugins.clone(), viewers);
    unread.projects.load();
    assert_eq!(run.bytes().unwrap(), before);
    unread.open(APP);
    assert!(shares(&run));
    assert_eq!(Reader::on(&plugins, &own).sees(), Some(vec![]));

    let next = run.another();
    let mut there = reader(&next);
    next.projects.load();
    assert_eq!(there.sees(), app(true));

    // The plugins start again in the same run, and this time their record was read: it has none.
    let viewers = Viewers::new([], &known([]));
    unread.projects.show_to(Plugins::default(), viewers);
    unread.projects.load();
    assert!(!shares(&run));
}

/// Another running copy installed a plugin after this one read which there are, and the person
/// shared the project with it there. That it is not known here says nothing of it: only what the
/// list named as it was first read was given to one that is gone.
#[test]
fn what_another_copy_shared_since_the_start_stays() {
    let run = shared("projects-other-copy");
    let own = own();
    let here = run.another();
    let viewers = Viewers::new([], &known([]));
    here.projects.show_to(Plugins::default(), viewers);
    here.projects.load();
    share_with_own(&run);
    for path in [SITE, APP] {
        here.open(path);
        here.projects.load();
        let text = String::from_utf8(run.bytes().unwrap()).unwrap();
        assert!(text.contains("site") && text.contains("acme.reader"));
    }
    let next = run.another();
    let plugins = Plugins::default();
    let viewers = Viewers::new([&own], &known([&own]));
    next.projects.show_to(plugins.clone(), viewers);
    next.projects.load();
    assert_eq!(Reader::on(&plugins, &own).sees(), app(true));
}

/// Another handle takes the place of the one that the list told: that one would hear of nothing
/// that is taken back from here on, so it has nothing.
#[test]
fn the_handle_of_before_has_no_projects_any_more() {
    let run = shared("projects-handles");
    let own = own();
    // Held here to the end: a host whose handle is gone is asked to end.
    let plugins = Plugins::default();
    let viewers = Viewers::new([&own], &known([&own]));
    run.projects.show_to(plugins.clone(), viewers);
    let mut first = Reader::on(&plugins, &own);
    run.projects.load();
    assert_eq!(first.sees(), app(true));
    let mut second = reader(&run);
    assert_eq!((first.sees(), second.sees()), (None, app(true)));
}

/// The folder is inside other folders now, so its trust ended: that counts as the change is made,
/// and the file is written after.
#[test]
fn a_trust_that_ends_is_seen_before_the_file_has_it() {
    let run = shared("projects-seen-first");
    let mut reader = reader(&run);
    run.projects.load();
    assert_eq!(reader.sees(), app(true));
    let saved = run.saved();
    run.drives.rename(APP, MOVED);
    let moved = Inspected::inspect(MOVED, &mut run.drives.clone()).unwrap();
    let opening = Opening::new(moved, new_id().unwrap(), NOW, true);
    let plan = lock(&run.projects.list).plan(&saved, &opening, None);
    assert_eq!(reader.sees(), app(false));
    assert!(
        plan.is_ok() && trusts(&run.saved(), 0),
        "nothing is written yet"
    );
}

/// The list trusts it where it was, and nobody has looked there yet: it may be a copy. So it is
/// told as the application itself decides about it, which is not at all.
#[test]
fn a_project_found_elsewhere_is_not_trusted_until_that_is_decided() {
    let run = shared("projects-seen-elsewhere");
    let mut reader = reader(&run);
    run.projects.load();
    let saved = run.saved();
    run.drives.rename(APP, RENAMED);
    let there = Inspected::inspect(RENAMED, &mut run.drives.clone()).unwrap();
    let opening = Opening::new(there.clone(), new_id().unwrap(), NOW + 5000, true);
    let plan = lock(&run.projects.list).plan(&saved, &opening, None);
    assert!(plan.is_err(), "its old path is to be looked at");
    assert_eq!(reader.sees(), app(false));
    assert_eq!(run.projects.trust(&there), None);
    // A reading for the plugins decides nothing.
    run.projects.load();
    assert_eq!(reader.sees(), app(false));
    // Nothing is there any more, so it was moved.
    run.open(RENAMED);
    assert_eq!(reader.sees(), one("next", true));
    assert_eq!(run.projects.trust(&there), Some(Trust::Trusted));
}

/// So it is when its folder was opened while there was no list, which has it elsewhere.
#[test]
fn a_project_that_waits_elsewhere_is_not_trusted_either() {
    let run = shared("projects-seen-waiting");
    let mut reader = reader(&run);
    let list = run.bytes().unwrap();
    run.rewrite(b"damaged");
    run.drives.rename(APP, RENAMED);
    run.open(RENAMED);
    run.rewrite(&list);
    run.projects.load();
    assert_eq!(reader.sees(), app(false));
    run.open(RENAMED);
    assert_eq!(reader.sees(), one("next", true));
}

/// Nor does it come to be trusted because another folder is opened before it, which takes what
/// waited with it.
#[test]
fn a_project_that_waited_elsewhere_stays_undecided_while_others_open() {
    let run = shared("projects-seen-other-first");
    let mut reader = reader(&run);
    let list = run.bytes().unwrap();
    run.rewrite(b"damaged");
    run.drives.rename(APP, RENAMED);
    run.open(RENAMED);
    run.rewrite(&list);
    for _ in 0..2 {
        run.open(SITE);
        assert_eq!(reader.sees(), app(false));
    }
    assert!(trusts(&run.saved(), 0), "it is only not told");
    run.open(RENAMED);
    assert_eq!(reader.sees(), one("next", true));
}

/// Nor because another folder is now where it was found.
#[test]
fn a_project_whose_new_path_another_folder_took_stays_undecided() {
    let run = shared("projects-seen-taken");
    let mut reader = reader(&run);
    let list = run.bytes().unwrap();
    run.rewrite(b"damaged");
    run.drives.rename(APP, RENAMED);
    run.open(RENAMED);
    run.rewrite(&list);
    run.drives.put(RENAMED, 13);
    run.open(RENAMED);
    assert_eq!(run.listed().unwrap(), [APP, RENAMED]);
    assert_eq!(reader.sees(), app(false));
}

/// A folder that waited for the list ends a trust as the list is read, and that lasts: also when
/// everything is where it was, and the file still has the trust.
#[test]
fn a_trust_that_ends_in_the_reading_for_the_plugins_has_ended() {
    let run = shared("projects-seen-reading");
    let mut reader = reader(&run);
    let list = run.bytes().unwrap();
    let above = run.drives.at(r"C:\work").unwrap().identity.index;
    run.rewrite(b"damaged");
    run.drives.put(r"C:\work", 99);
    run.open(APP);
    run.rewrite(&list);
    run.projects.load();
    assert_eq!(reader.sees(), app(false));
    assert!(!trusts(&run.projects.readable().unwrap(), 0));
    assert_eq!(run.bytes().unwrap(), list);
    run.drives.put(r"C:\work", above);
    run.fail_writes(READINGS);
    run.open(APP);
    assert_eq!(reader.sees(), app(false));
}

/// What ended before the list was read is ended in it too.
#[test]
fn a_trust_that_ended_before_the_reading_is_ended_in_the_list() {
    let run = shared("projects-seen-before");
    let project = run.saved().projects()[0].id().clone();
    lock(&run.projects.list).copied(project);
    run.projects.load();
    assert!(!trusts(&run.projects.readable().unwrap(), 0));
    assert!(
        trusts(&run.saved(), 0),
        "the file has it with the next folder"
    );
}

/// Whatever the file goes on saying.
#[test]
fn a_trust_that_ended_does_not_come_back_to_a_plugin() {
    let run = shared("projects-seen-ended");
    let mut reader = reader(&run);
    run.projects.load();
    run.drives.rename(APP, MOVED);
    run.fail_writes(READINGS);
    run.open(MOVED);
    assert_eq!(reader.sees(), app(false));
    assert!(trusts(&run.saved(), 0), "no write succeeded");
    // The folder is back where the file trusts it.
    run.drives.rename(MOVED, APP);
    for path in [SITE, APP] {
        run.fail_writes(READINGS);
        run.open(path);
        assert_eq!(reader.sees(), app(false), "{path}");
        assert!(trusts(&run.saved(), 0), "{path}");
    }
}

/// So does the trust of a drive that was copied, which is found out while no folder is registered.
#[test]
fn a_plugin_sees_at_once_that_a_copied_project_is_not_trusted() {
    let run = shared("projects-seen-copied");
    let mut reader = reader(&run);
    run.projects.load();
    assert_eq!(reader.sees(), app(true));
    let project = run.saved().projects()[0].id().clone();
    lock(&run.projects.list).copied(project);
    assert_eq!(reader.sees(), app(false));
}

#[test]
fn without_a_list_a_plugin_is_told_that_there_is_none() {
    let run = shared("projects-seen-none");
    let list = run.bytes().unwrap();
    let mut reader = reader(&run);
    run.projects.load();
    assert_eq!(reader.sees(), app(true));
    run.rewrite(b"damaged");
    run.open(SITE);
    assert_eq!(reader.sees(), None);
    // It is read again as it was, for whoever asks: the folder that waited is there too.
    run.rewrite(&list);
    run.projects.load();
    assert_eq!(reader.sees(), app(true));
    assert_eq!(run.listed().unwrap(), [APP, SITE]);
    assert_eq!(run.bytes().unwrap(), list, "which the file gets later");
}

/// A file that nobody can read is kept, and is read once: the next folder that opens tells the
/// person.
#[test]
fn a_list_that_cannot_be_read_for_the_plugins_is_kept() {
    let run = shared("projects-seen-damaged");
    let mut reader = reader(&run);
    run.rewrite(b"damaged");
    let read = run.disk.count(DiskStep::Read);
    run.projects.load();
    assert_eq!(run.disk.count(DiskStep::Read), read + 1);
    assert_eq!((reader.sees(), run.problems()), (None, vec![]));
    assert_eq!(run.bytes().unwrap(), b"damaged");
    run.open(SITE);
    assert_eq!(run.problems(), [Problem::Unreadable]);
}

/// A moment later the file may be read.
#[test]
fn a_reading_for_the_plugins_that_fails_is_done_again() {
    for (fails, sees) in [(READINGS - 1, app(true)), (READINGS, None)] {
        let run = shared("projects-seen-again");
        let mut reader = reader(&run);
        let read = run.disk.count(DiskStep::Read);
        for nth in 1..=fails {
            run.disk.fail(DiskStep::Read, read + nth);
        }
        run.projects.load();
        assert_eq!(reader.sees(), sees, "{fails}");
    }
}

/// The reading for the plugins may come after a folder was registered: what this run knows by then
/// is newer, a new name that the file does not get included. The plugins see it from the start,
/// without that reading.
#[test]
fn a_reading_for_the_plugins_never_replaces_what_the_run_knows() {
    let run = shared("projects-seen-late");
    run.drives.rename(APP, RENAMED);
    run.open_unremembered(RENAMED);
    let known = run.projects.readable();
    assert_eq!(
        (run.listed().unwrap(), paths(&run.saved())),
        (vec![RENAMED.to_owned()], vec![APP.to_owned()])
    );
    let mut reader = reader(&run);
    assert_eq!(reader.sees(), one("next", true));
    run.projects.load();
    assert_eq!(run.projects.readable(), known);
    assert_eq!(reader.sees(), one("next", true));
}
