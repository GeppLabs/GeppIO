//! What each plugin sees of the projects: made of the core's list for each installation, and there
//! for the host whatever the thread does.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use geppio_core::digest::sha256_hex;
use geppio_core::projects::{Chosen, Index, PROJECTS, Project, Trust, Visibility};
use geppio_plugin_api::protocol::{Event, ReplyError};
use geppio_plugin_api::{Budget, Capability, Json, ProjectKey, limits};
use geppio_plugin_host::broker::{Give, QUEUED_BYTES};
use geppio_plugin_host::{Lifetime, SeenProject, Views};

use super::super::testing::ByHand;
use super::end::breaks;
use super::*;

const TASKS: &str = "acme.tasks";

/// The installation of the byte `n` of the plugin `name`.
fn installation(publisher: &str, name: &str, n: u8) -> Installation {
    let plugin = PluginRef {
        publisher: Publisher::parse(publisher).unwrap(),
        id: PluginId::parse(name).unwrap(),
    };
    Installation::new(plugin, id(n))
}

fn tasks(n: u8) -> Installation {
    installation("local", TASKS, n)
}

/// A project of the list's file: the folder `folder` of `C:\work`, whose name it has, with the
/// number `n`; seen by `visibility`, a piece of the file.
fn project(n: usize, folder: &str, creator: &str, visibility: &str, trust: &str) -> String {
    format!(
        r#"{{"id":"00000000-0000-4000-8000-{n:012}","folders":[{{"path":"C:\\work\\{folder}",
            "chain":"7:{own}:1000/7:6:1000/7:5:1000"}}],"creator":{creator},
            "visibility":{visibility},"trust":"{trust}","created":1000,"opened":2000}}"#,
        own = n + 1000,
    )
}

const PERSON: &str = r#"{"app":"geppio-code"}"#;

/// The installation as the list's file names it.
fn stored(installation: &Installation) -> String {
    let plugin = installation.plugin();
    format!(
        r#"{{"publisher":"{}","id":"{}","installation":"{}"}}"#,
        plugin.publisher,
        plugin.id,
        installation.id()
    )
}

fn chosen(installations: &[&Installation]) -> String {
    let named = installations.iter().map(|one| stored(one));
    format!(r#"{{"plugins":[{}]}}"#, named.collect::<Vec<_>>().join(","))
}

/// The list that the file with `projects` holds.
fn index(projects: &[String]) -> Index {
    let projects = projects.join(",");
    let file = format!(r#"{{"kind":"geppio-projects","version":2,"projects":[{projects}]}}"#);
    Index::read(file.as_bytes()).unwrap()
}

fn recorded(project: &Project) -> bool {
    project.recorded_trust() == Trust::Trusted
}

/// The record of the plugins that has `all`.
fn known<'a>(all: impl IntoIterator<Item = &'a Installation>) -> Known {
    Known::All(all.into_iter().cloned().collect())
}

/// Takes out of `index` what it shares with those that are gone; whether there was any.
fn keep(viewers: &Viewers, index: &mut Index) -> bool {
    let gone = viewers.gone(index);
    index.keep_installations(|one| !gone.contains(one))
}

/// What each of `installed`, all there before, sees of `index`.
fn views(index: &Index, installed: &[Installation]) -> Views {
    Viewers::new(installed, &known(installed)).views(Some(index), recorded)
}

fn names(seen: &[SeenProject]) -> Vec<&str> {
    seen.iter().map(|project| project.name.as_str()).collect()
}

/// The list with a project for each way of being seen, by the installations 1 and 2 of a plugin.
fn shared() -> Index {
    let (one, two) = (tasks(1), tasks(2));
    let creator = format!(r#"{{"plugin":{}}}"#, stored(&one));
    index(&[
        project(1, "core", PERSON, r#""core""#, "trusted"),
        project(2, "all", PERSON, r#""all""#, "trusted"),
        project(3, "one", PERSON, &chosen(&[&one]), "restricted"),
        project(4, "both", PERSON, &chosen(&[&two, &one]), "trusted"),
        project(5, "two", &creator, &chosen(&[&two]), "trusted"),
        project(6, "creator", &creator, r#""creator""#, "restricted"),
        project(7, "asked", &creator, r#""core""#, "restricted"),
    ])
}

#[test]
fn a_plugin_sees_the_projects_that_were_shared_with_it() {
    let key = format!("key:{}", "ab".repeat(32));
    let (one, two) = (tasks(1), tasks(2));
    let others = [
        tasks(3),
        installation("local", "acme.notes", 1),
        // Another publisher's plugin with the ids of the first one.
        installation(&key, TASKS, 1),
    ];
    let installed: Vec<_> = [&one, &two].into_iter().chain(&others).cloned().collect();
    let views = views(&shared(), &installed);
    assert_eq!(names(views.of(&one)), ["all", "one", "both", "creator"]);
    assert_eq!(names(views.of(&two)), ["all", "both", "two"]);
    for other in &others {
        assert_eq!(names(views.of(other)), ["all"], "{other:?}");
    }
    let trusted = views.of(&one).iter().map(|project| project.trusted);
    assert_eq!(trusted.collect::<Vec<_>>(), [true, false, true, false]);
}

/// The person may have taken back a trust that the list still has.
#[test]
fn whether_a_project_is_trusted_is_not_read_in_the_list() {
    let one = tasks(1);
    let viewers = Viewers::new([&one], &known([&one]));
    let views = viewers.views(Some(&shared()), |project| project.name() == "one");
    let seen = views.of(&one).iter().filter(|project| project.trusted);
    assert_eq!(
        seen.map(|project| &project.name).collect::<Vec<_>>(),
        ["one"]
    );
}

/// One that is new has the id of another that is gone, or the list would not name it.
#[test]
fn what_was_shared_with_an_installation_that_is_gone_is_not_shared_with_a_new_one() {
    let (one, two) = (tasks(1), tasks(2));
    let viewers = Viewers::new([&one, &two], &known([&two]));
    let views = viewers.views(Some(&shared()), recorded);
    assert_eq!(names(views.of(&one)), ["all"]);
    assert_eq!(names(views.of(&two)), ["all", "both", "two"]);
}

#[test]
fn without_a_list_nobody_sees_a_project() {
    let one = tasks(1);
    let viewers = Viewers::new([&one], &known([&one]));
    let views = viewers.views(None, |_| true);
    assert_eq!((views.of(&one), &views), (&[][..], &Views::default()));
    // A list in which nobody sees anything is there all the same.
    assert_eq!(
        Viewers::default().views(Some(&shared()), recorded),
        Views::of_a_list()
    );
}

/// The one that went, and one that is new under its number; what everybody sees is nobody's in
/// particular, and one whose files cannot be read is still there.
#[test]
fn the_list_forgets_what_was_shared_with_a_plugin_that_is_gone() {
    let (one, two) = (tasks(1), tasks(2));
    for installed in [vec![&two], vec![&one, &two], vec![]] {
        let mut index = shared();
        let viewers = Viewers::new(installed, &known([&two]));
        assert!(keep(&viewers, &mut index));
        assert!(!keep(&viewers, &mut index), "nothing is left of it");
        // The new one was there before the next start, and sees no more by this list.
        let both = [one.clone(), two.clone()];
        let views = views(&index, &both);
        assert_eq!(names(views.of(&one)), ["all"]);
        assert_eq!(names(views.of(&two)), ["all", "both", "two"]);
        let text = index.serialize().unwrap();
        assert_eq!(Index::read(text.as_bytes()).unwrap(), index);
    }
    let both = [one, two];
    assert!(!keep(&Viewers::new(&both, &known(&both)), &mut shared()));
    // The record was read and has none: they were all uninstalled.
    let mut index = shared();
    assert!(keep(&Viewers::new([], &known([])), &mut index));
    let seen = views(&index, &both);
    assert!(both.iter().all(|one| names(seen.of(one)) == ["all"]));
}

/// Once the list was cleaned, what it names from then on was given to those that are there now.
/// The same of what the person gave to some of them without the list.
#[test]
fn a_choice_forgets_the_plugins_that_are_gone() {
    let (here, gone) = (tasks(1), tasks(2));
    let named = |all: &[&Installation]| {
        let named = all.iter().map(|one| listed_as(one).unwrap());
        Visibility::Chosen(Chosen::new(named.collect()).unwrap())
    };
    let viewers = Viewers::new([&here], &known([&here]));
    assert_eq!(viewers.left_of(&named(&[&here, &gone])), named(&[&here]));
    assert_eq!(viewers.left_of(&named(&[&gone])), Visibility::Core);
    for who in [Visibility::Core, Visibility::Creator, Visibility::All] {
        assert_eq!(viewers.left_of(&who), who);
    }
    let nobody_knows = Viewers::new([&here], &Known::Unread);
    assert_eq!(nobody_knows.left_of(&named(&[&gone])), named(&[&gone]));
}

#[test]
fn a_new_plugin_can_be_chosen_once_the_list_was_cleaned() {
    let (one, two) = (tasks(1), tasks(2));
    let new = listed_as(&one).unwrap();
    let viewers = Viewers::new([&one, &two], &known([&two]));
    assert!(!viewers.may_be_chosen(&new));
    let settled = viewers.settled();
    assert!(settled.may_be_chosen(&new) && settled.may_be_chosen(&listed_as(&two).unwrap()));
    assert_eq!(settled, Viewers::new([&one, &two], &known([&two, &one])));
    // One that does not run now is chosen when it runs again.
    assert!(!settled.may_be_chosen(&listed_as(&tasks(3)).unwrap()));
    // While nobody knows what is installed, none can be.
    let unread = Viewers::new([&one], &Known::Unread).settled();
    assert!(!unread.may_be_chosen(&new));
}

/// The record of the plugins was not read: that says of none of them that it is gone. A plugin
/// sees nothing by its name then, since it may be another one than the list means.
#[test]
fn while_nobody_knows_what_is_installed_the_list_forgets_nothing() {
    let one = tasks(1);
    for viewers in [
        Viewers::default(),
        Viewers::new([], &Known::Unread),
        Viewers::new([&one], &Known::Unread),
    ] {
        let mut index = shared();
        assert!(viewers.gone(&index).is_empty() && !keep(&viewers, &mut index));
        assert_eq!(index, shared());
    }
    let viewers = Viewers::new([&one], &Known::Unread);
    let views = viewers.views(Some(&shared()), recorded);
    assert_eq!(names(views.of(&one)), ["all"]);
}

/// The hash is SHA-256 of `geppio-plugin-project`, the publisher, the plugin id, the 32 digits of
/// the installation id and the project's id, each ended by a zero byte.
#[test]
fn a_key_is_made_of_the_whole_identity_and_of_the_project() {
    let one = tasks(1);
    let views = views(&shared(), std::slice::from_ref(&one));
    let whole = [
        "geppio-plugin-project",
        "local",
        TASKS,
        &"01".repeat(16),
        "00000000-0000-4000-8000-000000000002",
        "",
    ];
    let hash = sha256_hex(whole.join("\0").as_bytes());
    assert_eq!(views.of(&one)[0].key.to_string(), hash[..32]);
}

/// Each start makes the same keys again, and no two plugins have one that is the same, so what
/// they tell each other says nothing about what else they see.
#[test]
fn a_key_is_the_same_after_a_restart_and_another_for_each_plugin() {
    let key = format!("key:{}", "ab".repeat(32));
    let installed = [
        tasks(1),
        tasks(2),
        installation("local", "acme.notes", 1),
        installation(&key, TASKS, 1),
    ];
    let index = index(&[
        project(1, "one", PERSON, r#""all""#, "trusted"),
        project(2, "two", PERSON, r#""all""#, "trusted"),
    ]);
    let views = views(&index, &installed);
    let seen = installed.iter().flat_map(|one| views.of(one));
    let keys: BTreeSet<ProjectKey> = seen.map(|project| project.key).collect();
    assert_eq!(keys.len(), 2 * installed.len());
    let text = index.serialize().unwrap();
    let next = Index::read(text.as_bytes()).unwrap();
    assert_eq!(self::views(&next, &installed), views);
}

/// The plugin of the installation `n`, which may read projects and starts with the host.
fn reads(n: u8) -> Installed {
    let text = format!(
        r#"{{"kind": "geppio-plugin", "version": 1, "api": "1.1", "id": "{TASKS}",
            "name": {{"en": "Sample"}}, "pluginVersion": "1.0.0", "entry": "main.js",
            "activation": "startup", "capabilities": [{{"name": "projects.read",
                "purpose": {{"en": "Lists your projects."}}}}],
            "exposes": [], "consumes": []}}"#
    );
    Installed {
        installation: tasks(n),
        manifest: manifest::parse(text.as_bytes()).unwrap(),
        code: Arc::default(),
        enabled: true,
    }
}

fn permission() -> Give {
    Give::Capability {
        capability: Capability::ProjectsRead,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    }
}

/// A folder whose grants let the installation 1 read projects.
fn permitted(tag: &str) -> Folder {
    let folder = Folder::new(tag);
    let mut cycle = super::cycle::opened(folder.with(vec![reads(1)]));
    cycle.host().control().give(id(1), permission()).unwrap();
    drop(cycle);
    folder.settle();
    folder
}

/// Asks for the list when it starts and at each `changed`, and hands on every answer as text.
fn asking(tell: &Sender<String>) -> impl Fn() -> Script + 'static {
    let tell = tell.clone();
    move || {
        let tell = tell.clone();
        Box::new(move |frame, guest| match frame {
            ToGuest::Init(_) => {
                guest.started();
                guest.request(MethodCall::ProjectsList);
            }
            ToGuest::Event(Event::Projects) => {
                guest.request(MethodCall::ProjectsList);
            }
            ToGuest::Reply { outcome, .. } => {
                let told = match outcome {
                    Ok(value) => value.value().to_string(),
                    Err(error) => format!("{error:?}"),
                };
                let _ = tell.send(told);
            }
            _ => {}
        })
    }
}

/// How a plugin is told of the projects of `index` that the installation 1 sees, or that there is
/// no list.
fn told(index: Option<&Index>) -> String {
    if index.is_none() {
        return format!("{:?}", ReplyError::Unavailable);
    }
    let one = tasks(1);
    let views = Viewers::new([&one], &known([&one])).views(index, recorded);
    let seen = views.of(&one).iter().map(|seen| {
        format!(
            r#"{{"key":"{}","name":"{}","trusted":{}}}"#,
            seen.key, seen.name, seen.trusted
        )
    });
    format!("[{}]", seen.collect::<Vec<_>>().join(","))
}

/// One project that everybody sees.
fn site() -> Index {
    index(&[project(1, "site", PERSON, r#""all""#, "trusted")])
}

/// The list of [`shared`] once the person took back all but one project of the installation 1.
fn less() -> Index {
    index(&[project(2, "all", PERSON, r#""all""#, "trusted")])
}

/// Puts what the installation 1 sees of `index` in its place, as the application does.
fn share(plugins: &Plugins, index: Option<&Index>) {
    let one = tasks(1);
    let viewers = Viewers::new([&one], &known([&one]));
    plugins.set_projects(viewers.views(index, recorded));
}

/// The next answer that the plugin got.
fn answer(answers: &Receiver<String>) -> String {
    answers.recv_timeout(PATIENCE).unwrap()
}

/// All that reaches the plugin, over the broker: the three things of each project it sees. Where a
/// project is, its id, who created it and who else sees it are in the list, and nowhere in this.
#[test]
fn the_creator_and_the_sharing_list_never_reach_a_plugin() {
    let index = shared();
    let plugins = Plugins::default();
    share(&plugins, Some(&index));
    let (tell, answers) = channel();
    let runtime = MemoryRuntime::new();
    runtime.script(TASKS, asking(&tell));
    let clock = ManualClock::new(now()).boxed();
    let mut host = ByHand::start(&plugins, only(vec![reads(1)]), runtime, clock).unwrap();
    host.host().control().give(id(1), permission()).unwrap();
    host.settle();
    let given = answer(&answers);
    assert_eq!(given, told(Some(&index)));
    assert!(given.contains(r#""name":"creator""#) && given.contains(r#""trusted":true"#));
    let file = index.serialize().unwrap();
    let two = tasks(2).id().to_string();
    for hidden in [
        "C:",
        "work",
        "00000000-0000-4000",
        "7:1002",
        "local",
        TASKS,
        &two,
    ] {
        assert!(file.contains(hidden), "{hidden}");
        assert!(!given.contains(hidden), "{hidden}: {given}");
    }
    // It asks again as the permission comes, which is after its start.
    assert!(answers.try_iter().all(|again| again == given));
    host.end(Over::Ended);
}

/// The largest list there can be, shared with every plugin, each project called by the longest
/// name, which is given with it: three bytes for one unit is the most that any character takes in
/// a frame.
fn fullest() -> (Index, String) {
    let name = "\u{20ac}".repeat(255);
    let projects = (0..PROJECTS).map(|n| {
        let project = project(n, &n.to_string(), PERSON, r#""all""#, "restricted");
        project.replacen(r#""folders""#, &format!(r#""name":"{name}","folders""#), 1)
    });
    (index(&projects.collect::<Vec<_>>()), name)
}

#[test]
fn the_fullest_list_fits_one_answer() {
    let (index, name) = fullest();
    let plugins = Plugins::default();
    share(&plugins, Some(&index));
    let (tell, answers) = channel();
    let runtime = MemoryRuntime::new();
    runtime.script(TASKS, asking(&tell));
    let clock = ManualClock::new(now()).boxed();
    let mut host = ByHand::start(&plugins, only(vec![reads(1)]), runtime, clock).unwrap();
    host.host().control().give(id(1), permission()).unwrap();
    host.settle();
    let given = answer(&answers);
    assert_eq!(given.matches(&name).count(), PROJECTS);
    assert!(given.len() <= limits::VALUE_BYTES, "{}", given.len());
    host.end(Over::Ended);
}

/// How many times the plugin asks in one turn: more than it may have answers of the largest kind
/// waiting, and no more than it may ask in one.
const ASKS: usize = 24;

/// A plugin that asks for the fullest list and takes no answer has so many of them waiting and no
/// more: the next one is refused, small, and what waits stays within the bound.
#[test]
fn the_fullest_list_waits_only_so_many_times() {
    let plugins = Plugins::default();
    share(&plugins, Some(&fullest().0));
    let (tell, answers) = channel();
    let runtime = MemoryRuntime::new();
    runtime.script(TASKS, move || {
        let tell = tell.clone();
        Box::new(move |frame, guest| match frame {
            ToGuest::Init(_) => {
                guest.started();
                for _ in 0..ASKS {
                    guest.request(MethodCall::ProjectsList);
                }
            }
            ToGuest::Reply { outcome, .. } => {
                let length = outcome.as_ref().map(Json::encoded_len);
                let _ = tell.send(length.map_err(Clone::clone));
            }
            _ => {}
        })
    });
    let folder = permitted("projects-many");
    let clock = ManualClock::new(now()).boxed();
    let start = folder.with(vec![reads(1)]);
    let mut host = ByHand::start(&plugins, start, runtime, clock).unwrap();
    host.settle();
    let told: Vec<Result<usize, ReplyError>> = answers.try_iter().collect();
    assert_eq!(told.len(), ASKS);
    let whole: Vec<usize> = told
        .iter()
        .filter_map(|one| one.as_ref().ok())
        .copied()
        .collect();
    // Refused from the first that found the share taken, which the last one before it may pass.
    assert!(whole.iter().sum::<usize>() < QUEUED_BYTES + limits::VALUE_BYTES);
    assert!(whole.len() < ASKS && (whole.len() + 1) * whole[0] > QUEUED_BYTES);
    let refused = Err(ReplyError::BudgetExceeded(Budget::MessageSize));
    assert!(told[whole.len()..].iter().all(|one| *one == refused));
    host.end(Over::Ended);
}

/// No plugin runs, so the thread has no timer that would end its sleep: the change alone does.
#[test]
fn a_change_of_what_is_shared_wakes_the_sleeping_thread() {
    let plugins = Plugins::default();
    let rests = plugins.rests();
    started(&plugins, only(vec![plugin(READER, 1, false)]), |_| {});
    assert_eq!(next_rest(&rests), Next::Wait);
    let _ = plugins.take();
    for index in [Some(site()), None, Some(shared())] {
        share(&plugins, index.as_ref());
        assert_eq!(next_rest(&rests), Next::Wait, "one cycle for a change");
    }
    assert!(plugins.end(PATIENCE));
    assert_eq!(rests.try_iter().count(), 0);
}

/// Nothing else happens, and the plugin is told of each change.
#[test]
fn a_change_of_what_is_shared_reaches_the_plugin() {
    let folder = permitted("projects-wake");
    let plugins = Plugins::default();
    let rests = plugins.rests();
    let (tell, answers) = channel();
    started(&plugins, folder.with(vec![reads(1)]), move |runtime| {
        runtime.script(TASKS, asking(&tell));
    });
    assert_eq!(answer(&answers), told(None), "nothing was put there yet");
    for index in [Some(site()), None, Some(shared())] {
        caught_up(&plugins, &rests);
        share(&plugins, index.as_ref());
        assert_eq!(answer(&answers), told(index.as_ref()));
    }
    // The same again changes nothing: nobody is told.
    caught_up(&plugins, &rests);
    share(&plugins, Some(&shared()));
    caught_up(&plugins, &rests);
    assert!(plugins.end(PATIENCE));
    assert!(
        answers.recv().is_err(),
        "the script is gone with nothing more"
    );
}

/// The plugin asked while the projects were shared, and its question waits for the host: the answer
/// is made after all but one were taken back. The inbox has no place left for a word of that.
#[test]
fn what_is_taken_back_holds_whatever_waits_for_the_thread() {
    let folder = permitted("projects-full");
    let plugins = Plugins::default();
    share(&plugins, Some(&shared()));
    let ((reach, reached), (release, held)) = (channel(), channel::<()>());
    let (tell, answers) = channel();
    let held = Arc::new(Mutex::new(held));
    started(&plugins, folder.with(vec![reads(1)]), move |runtime| {
        let turns = Arc::new(AtomicUsize::new(0));
        runtime.script(TASKS, move || {
            let (mut asks, turns) = (asking(&tell)(), Arc::clone(&turns));
            let (reach, held) = (reach.clone(), Arc::clone(&held));
            Box::new(move |frame, guest| {
                asks(frame, guest);
                // Its question is out, and its turn is not over.
                if turns.fetch_add(1, Ordering::SeqCst) == 0 {
                    reach.send(()).unwrap();
                    let _ = held.lock().unwrap().recv();
                }
            })
        });
    });
    reached.recv_timeout(PATIENCE).unwrap();
    let inbox = plugins.inner.run().as_ref().unwrap().inbox.clone();
    while inbox.try_send(Letter::Wake).is_ok() {}
    drop(inbox);
    // On a thread of its own: one that waits for the plugins fails the test instead of holding it.
    let interface = plugins.clone();
    let (tell, done) = channel();
    std::thread::spawn(move || {
        share(&interface, Some(&less()));
        tell.send(()).unwrap();
    });
    let returned = done.recv_timeout(PATIENCE);
    assert!(returned.is_ok(), "the interface waits for the plugins");
    release.send(()).unwrap();
    assert_eq!(answer(&answers), told(Some(&less())));
    assert!(plugins.end(PATIENCE));
}

/// The host that knew of it is gone in a panic, with whatever waited for it: the next one begins
/// with what was put there last, also by nobody but the application while none ran.
#[test]
fn what_is_taken_back_holds_after_a_panic_and_a_new_start() {
    let folder = permitted("projects-panic");
    let plugins = Plugins::default();
    let (tell, answers) = channel();
    let next = |plugins: &Plugins| {
        let tell = tell.clone();
        started(plugins, folder.with(vec![reads(1)]), move |runtime| {
            runtime.script(TASKS, asking(&tell));
        });
        let given = answer(&answers);
        assert!(plugins.end(PATIENCE));
        let _ = plugins.take();
        given
    };
    share(&plugins, Some(&shared()));
    assert_eq!(
        next(&plugins),
        told(Some(&shared())),
        "put there before a host"
    );
    breaks(&plugins, only(vec![plugin(READER, 1, true)]), false);
    share(&plugins, Some(&less()));
    let report = until(&plugins, |report| report.over.is_some());
    assert_eq!(report.over, Some(Over::Panicked));
    assert_eq!(next(&plugins), told(Some(&less())));
}
