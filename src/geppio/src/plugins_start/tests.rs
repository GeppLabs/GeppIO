//! The application's start of the plugins, with the engine it ships and the engine's test plugins
//! over a data folder on the disk. A test waits on the thread's own signal; [`PATIENCE`] only ever
//! fails one.

mod measure;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use geppio_app_core::plugins::{Answer, Message, Over, Report};
use geppio_plugin_api::{Capability, PluginId, PluginRef, Publisher, manifest};
use geppio_plugin_host::broker::Saved;
use geppio_plugin_host::grant::Ask;
use geppio_plugin_host::{GrantStore, GrantsFile, Installation, InstallationId, Lifetime, Time};
use serde_json::{Value, json};

use super::*;
use crate::testkit;

/// A disk no test here reaches.
pub(crate) const NOWHERE: Option<(Profile, Writer)> = None;

/// How long a test waits for the thread before it fails.
pub(crate) const PATIENCE: Duration = Duration::from_secs(60);

/// One engine per process: a test that loads it holds this until the plugins' thread is over.
pub(crate) fn alone() -> MutexGuard<'static, ()> {
    static ENGINE: Mutex<()> = Mutex::new(());
    ENGINE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A test plugin of the engine, from its folder, its installation id made of the byte `n`.
macro_rules! plugin {
    ($folder:literal, $n:literal) => {
        installed(
            include_bytes!(concat!(
                "../../../geppio-plugin-engine/tests/plugins/",
                $folder,
                "/geppio-plugin.json"
            )),
            include_bytes!(concat!(
                "../../../geppio-plugin-engine/tests/plugins/",
                $folder,
                "/main.js"
            )),
            $n,
        )
    };
}

fn installed(manifest: &[u8], code: &[u8], n: u8) -> Installed {
    let manifest = manifest::parse(manifest).expect("a test plugin's manifest");
    Installed {
        installation: installation(manifest.id().clone(), n),
        manifest,
        code: Arc::from(code),
        enabled: true,
    }
}

/// The installation of the byte `n` of the plugin `id` from a folder.
pub(crate) fn installation(id: PluginId, n: u8) -> Installation {
    let publisher = Publisher::Local;
    Installation::new(
        PluginRef { publisher, id },
        InstallationId::from_bytes([n; 16]),
    )
}

pub(crate) fn ticker() -> Installed {
    plugin!("ticker", 1)
}

/// The asker, which asks for each thing that the person would have to allow: to compute with more
/// memory, to stay alive and to call the provider, as it is; and to draw a widget, added here.
fn asker() -> Installed {
    let mut asker: Value = serde_json::from_slice(include_bytes!(
        "../../../geppio-plugin-engine/tests/plugins/asker/geppio-plugin.json"
    ))
    .expect("its manifest");
    asker["api"] = json!("1.1");
    asker["texts"] = json!({"en": "texts/en.json"});
    let widget = json!({"name": "ui.widget", "purpose": {"en": "Shows what it asked."}});
    let capabilities = asker["capabilities"].as_array_mut();
    capabilities.expect("a list").push(widget);
    let small = json!({"width": 320, "height": 240});
    asker["contributes"] = json!({"widgets": [{
        "name": "asked", "title": "asked.title", "category": "development",
        "sizes": {"min": small, "default": small}, "regions": ["main"],
    }]});
    let code = include_bytes!("../../../geppio-plugin-engine/tests/plugins/asker/main.js");
    installed(asker.to_string().as_bytes(), code, 1)
}

/// The grants file of a person who allowed `asker` all it asks for, of `provider` too.
fn everything(asker: &Installed, provider: &Installed) -> GrantStore {
    let mut store = GrantStore::new();
    let holder = &asker.installation;
    store.set_advanced(holder, true, now()).expect("given");
    let lifetime = Lifetime::UntilRevoked;
    let edge = asker.manifest.consumptions().first().expect("one edge");
    let mut asks = vec![Ask::Edge {
        provider: &provider.installation,
        provider_manifest: &provider.manifest,
        key: edge.key().clone(),
        lifetime,
    }];
    let declared = asker.manifest.declarations().iter();
    asks.extend(declared.map(|one| Ask::Capability {
        capability: one.capability(),
        scope: None,
        lifetime,
    }));
    for ask in asks {
        let given = store.give(holder, &asker.manifest, ask, now());
        given.expect("given");
    }
    store
}

/// The application's record of its plugins, which has `all`.
pub(crate) fn known<'a>(all: impl IntoIterator<Item = &'a Installation>) -> Known {
    Known::All(all.into_iter().cloned().collect())
}

/// What the application has when `installed` were all there before the start.
pub(crate) fn had(installed: Vec<Installed>) -> Had {
    Had {
        known: known(installed.iter().map(|one| &one.installation)),
        installed,
        ..Had::default()
    }
}

/// The time of day at which the tests give something.
fn now() -> Time {
    Time::from_millis(SystemClock::new().wall_ms())
}

/// A data folder on the disk, written by its writer alone.
struct Folder {
    root: testkit::Profile,
    profile: Profile,
    writer: Writer,
}

impl Folder {
    fn new() -> Folder {
        let root = testkit::Profile::create();
        let profile = testkit::served_profile(&root.0);
        let (writer, _failures) = Writer::start(profile.clone()).expect("a writer");
        Folder {
            root,
            profile,
            writer,
        }
    }

    fn both(&self) -> Option<(Profile, Writer)> {
        Some((self.profile.clone(), self.writer.clone()))
    }

    /// The bytes of the grants file.
    fn grants(&self) -> Vec<u8> {
        std::fs::read(self.root.0.join("plugin-grants.json")).expect("a file")
    }

    /// The files of plugins' own data, each as text.
    fn data(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.root.0.join("plugin-data")).expect("a folder");
        let read = |file: std::io::Result<std::fs::DirEntry>| {
            std::fs::read_to_string(file.expect("listed").path()).expect("a file")
        };
        files.map(read).collect()
    }

    /// Keeps `store` as the grants file, as an earlier run would have left it.
    fn grant(&self, store: &GrantStore) {
        let file = GrantsFile::new(self.profile.clone(), Some(self.writer.clone()));
        file.load(&[], &Policy::open(), now()).expect("no file yet");
        file.save_waited(store, PATIENCE).expect("saved");
    }

    /// The grants on the disk, for `known`, whatever the application allows.
    fn granted(&self, known: &[Installation]) -> GrantStore {
        assert!(self.writer.flush(PATIENCE).complete);
        let file = GrantsFile::new(self.profile.clone(), None);
        let store = file.load(known, &Policy::open(), now());
        store.expect("the grants file")
    }

    /// The application's start of `had` over this folder, as if a screen showed plugins: what they
    /// do is then told as they do it.
    fn shown(&self, had: Had) -> Start<geppio_fs::RealDisk> {
        Start {
            shown: true,
            ..start_of(had, self.both(), Locale::En)
        }
    }
}

/// Takes what the thread tells until `enough` of a report.
fn until(plugins: &Plugins, enough: impl Fn(&Report) -> bool) -> Report {
    let signal = plugins.changed();
    loop {
        assert!(signal.hold(PATIENCE), "the plugins' thread tells nothing");
        let report = plugins.take();
        if enough(&report) {
            return report;
        }
        assert_eq!(report.over, None, "{:?}", report.refused);
    }
}

/// The log of `plugin`, once `enough` is in it. A line of a log wakes nobody by itself, so it is
/// asked for again until then.
fn log(plugins: &Plugins, plugin: &Installed, enough: impl Fn(&str) -> bool) -> Vec<String> {
    let id = plugin.installation.id();
    let signal = plugins.changed();
    let late = Instant::now() + PATIENCE;
    let mut asked = None;
    loop {
        let own =
            *asked.get_or_insert_with(|| plugins.send(Message::Show(id)).expect("the thread runs"));
        assert!(signal.hold(PATIENCE), "the plugins' thread tells nothing");
        let report = plugins.take();
        assert_eq!(report.over, None, "{:?}", report.refused);
        for (no, answer) in report.answers {
            let Answer::Shown(shown) = answer else {
                panic!("{answer:?}");
            };
            assert_eq!(no, own);
            let lines = shown.log.iter().map(|line| line.raw().to_owned());
            let lines: Vec<String> = lines.collect();
            if lines.iter().any(|line| enough(line)) {
                return lines;
            }
            assert!(Instant::now() < late, "{lines:?}");
            // Not at once: the thread has its own work.
            signal.hold(Duration::from_millis(5));
            asked = None;
        }
    }
}

/// The whole way: the module packed in this executable, unpacked, compared with its pin and loaded
/// on the plugins' thread, runs a plugin that keeps its own data through the application's writer.
#[test]
fn a_test_plugin_answers_from_the_applications_thread() {
    let _alone = alone();
    let folder = Folder::new();
    let plugins = Plugins::default();
    let ticker = ticker();
    for run in 1..=2 {
        let start = folder.shown(had(vec![ticker.clone()]));
        self::run(&plugins, start, Engine::load).expect("started");
        let lines = log(&plugins, &ticker, |line| line.starts_with("tick "));
        assert_eq!(lines[0], format!("start {run} startup"));
        assert!(plugins.leave(Some(&folder.writer), PATIENCE));
        assert_eq!(plugins.take().over, Some(Over::Ended));
        let [data]: [String; 1] = folder.data().try_into().expect("one file");
        assert!(data.contains("acme.ticker") && data.contains("starts"));
    }
}

#[test]
fn an_engine_that_cannot_load_is_reported_and_the_application_goes_on() {
    let plugins = Plugins::default();
    let none = || Err(EngineError::Unpack);
    for _ in 0..2 {
        let start = start_of(had(vec![ticker()]), NOWHERE, Locale::En);
        run(&plugins, start, none).expect("a thread of its own");
        let report = until(&plugins, |report| report.over.is_some());
        let why = RuntimeProblem(EngineError::Unpack.to_string());
        assert_eq!(report.over, Some(Over::NoRuntime(why)));
        // And another start is taken.
        assert!(!plugins.running());
    }
}

/// Without a plugin to run nothing is done, whatever was installed once, is there disabled or would
/// run if the record of them had been read: no thread, nobody keeps what would load the engine, and
/// what they were allowed stays in its file.
#[test]
fn with_no_plugin_the_engine_is_never_unpacked() {
    let folder = Folder::new();
    let disabled = Installed {
        enabled: false,
        ..ticker()
    };
    let mut store = GrantStore::new();
    let given = store.set_advanced(&disabled.installation, true, now());
    given.expect("given");
    folder.grant(&store);
    let before = folder.grants();
    let gone = Had {
        known: known([&disabled.installation]),
        ..Had::default()
    };
    let unread = Had {
        known: Known::Unread,
        ..had(vec![ticker()])
    };
    for had in [Had::default(), gone, unread, had(vec![disabled])] {
        assert!(!had.runs());
        let plugins = Plugins::default();
        let loaded = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&loaded);
        let load = move || {
            seen.store(true, Ordering::SeqCst);
            Err(EngineError::Unpack)
        };
        let start = start_of(had, folder.both(), Locale::En);
        run(&plugins, start, load).expect("nothing to do");
        assert_eq!(Arc::strong_count(&loaded), 1, "nobody can load it any more");
        assert!(!loaded.load(Ordering::SeqCst) && !plugins.running());
        assert!(plugins.take().is_empty());
    }
    assert!(folder.writer.flush(PATIENCE).complete);
    assert_eq!(folder.grants(), before);
}

/// Of what the grants file holds that plugins may have, a start keeps that of every plugin that was
/// installed before it, also of one whose files could not be read, and nothing of a new one or of
/// one that is gone.
#[test]
fn only_a_plugin_that_was_installed_before_keeps_what_it_was_granted() {
    let _alone = alone();
    let folder = Folder::new();
    let (ran, unread) = (ticker(), plugin!("vault", 2).installation);
    let (new, gone) = (plugin!("provider", 3), plugin!("listener", 4).installation);
    let all = [
        ran.installation.clone(),
        unread.clone(),
        new.installation.clone(),
        gone,
    ];
    let mut store = GrantStore::new();
    for one in &all {
        store.set_advanced(one, true, now()).expect("given");
    }
    folder.grant(&store);
    let had = Had {
        known: known([&ran.installation, &unread]),
        installed: vec![ran, new],
        ..Had::default()
    };
    let plugins = Plugins::default();
    let start = Start {
        policy: Policy::open(),
        ..start_of(had, folder.both(), Locale::En)
    };
    run(&plugins, start, Engine::load).expect("started");
    let told = until(&plugins, |report| report.started.is_some()).started;
    // Unchanged: what the first install queued was there before the start looked.
    let there = matches!(told, Some(Saved::Written | Saved::Unchanged));
    assert!(there, "{told:?}");
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    let store = folder.granted(&all);
    let kept = all.each_ref().map(|one| store.advanced(one));
    assert_eq!(kept, [true, true, false, false]);
}

#[test]
fn a_plugin_may_do_only_what_every_plugin_may() {
    let Start { policy, .. } = start_of(Had::default(), NOWHERE, Locale::En);
    for capability in Capability::ALL {
        assert_eq!(policy.allows(*capability), capability.implicit());
    }
    assert!(!policy.allows_advanced() && !policy.allows_edges());
}

/// The plugins of the test build are held to the same, but for their widgets.
#[cfg(feature = "automation")]
#[test]
fn the_policy_of_the_test_plugins_allows_widgets_and_nothing_else() {
    let had = crate::test_plugins::had("panel-form").expect("it is a test plugin");
    let Start { policy, .. } = start_of(had, NOWHERE, Locale::En);
    for capability in Capability::ALL {
        let allowed = capability.implicit() || *capability == Capability::Widget;
        assert_eq!(policy.allows(*capability), allowed, "{capability:?}");
    }
    assert!(!policy.allows_advanced() && !policy.allows_edges());
}

/// A store of grants has a policy of its own, open until the host takes the store. The application
/// gets none from there, only by the word `Policy`, which `check policy` looks for.
#[test]
fn a_store_of_grants_gives_its_policy_to_nobody() {
    /// Asked for only while the store's own method is hidden from this crate.
    trait Hidden {
        fn policy(&self) -> bool {
            true
        }
    }
    impl Hidden for GrantStore {}
    let store = GrantStore::new();
    let given = std::any::type_name_of_val(&store.policy());
    assert_eq!(given, "bool");
}

/// What the file says that a plugin was allowed, no version of the application let anybody allow:
/// the first start takes it out of the file, and it is not there either for one that will let them.
#[test]
fn what_nobody_could_allow_is_gone_with_the_first_start() {
    let _alone = alone();
    let (asker, provider) = (asker(), plugin!("provider", 2));
    let had = had(vec![asker.clone(), provider.clone()]);
    let known = had.known.all().expect("the record").to_vec();
    // The first line of the asker's log and what its question came to, and the modes and grants
    // left in the file.
    let runs = |folder: &Folder, policy: Policy| {
        let plugins = Plugins::default();
        let start = Start {
            policy,
            ..folder.shown(had.clone())
        };
        run(&plugins, start, Engine::load).expect("started");
        let answered = |line: &str| line.starts_with("whoami: ");
        let mut lines = log(&plugins, &asker, answered);
        assert!(plugins.leave(Some(&folder.writer), PATIENCE));
        let left = folder.granted(&known);
        let left = (left.advanced_modes().count(), left.grants().count());
        let answer = lines.iter().position(|line| answered(line));
        let answer = lines.remove(answer.expect("the answer"));
        (lines.remove(0), answer, left)
    };
    let expected = |first: &str, answer: &str, left| (first.to_owned(), answer.to_owned(), left);
    // Where the person may allow it, it counts and stays: the file is one that the host reads.
    let given = Folder::new();
    given.grant(&everything(&asker, &provider));
    let all = expected("memory 64 MiB, persistent true", "whoami: done", (1, 4));
    assert_eq!(runs(&given, Policy::open()), all);
    let planted = Folder::new();
    planted.grant(&everything(&asker, &provider));
    let none = expected(
        "memory 32 MiB, persistent false",
        "whoami: denied noGrant",
        (0, 0),
    );
    for policy in [policy(&Had::default()), Policy::open()] {
        assert_eq!(runs(&planted, policy), none);
    }
}
