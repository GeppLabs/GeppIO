//! The plugins' thread over scripted plugins, on the in-memory disk and a clock set by hand.
//! Where the thread is real, the tests hold and release it through channels and wait on its
//! own signal; [`PATIENCE`] only ever fails a test, and nothing here sleeps or measures time,
//! but for the bounds of the exit (`end`) and of a start behind a late writer (`restarts`).

mod cycle;
mod end;
mod first;
mod handle;
mod interface;
mod rest;
mod restarts;
mod stored;

use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::task::{Context, Waker};
use std::thread::Builder;
use std::time::{Duration, Instant};

use geppio_fs::disk::memory::MemoryDisk;
use geppio_fs::profile::locate;
use geppio_fs::{Profile, Writer};
use geppio_plugin_api::protocol::{MethodCall, ToGuest};
use geppio_plugin_api::{Json, Locale, PluginId, PluginRef, Publisher, StorageKey, manifest};
use geppio_plugin_host::authority::{Policy, Trust};
use geppio_plugin_host::testing::{Guest, ManualClock, MemoryRuntime, Script};
use geppio_plugin_host::{Clock, Installation, InstallationId, Monotonic, Now, Time};

use super::cycle::Next;
use super::*;

/// How long a test waits for the thread before it fails.
const PATIENCE: Duration = Duration::from_secs(60);

const READER: &str = "acme.reader";
const STORE: &str = "acme.store";

/// The moment every test starts from.
fn now() -> Now {
    Now {
        monotonic: Monotonic::from_millis(5_000_000),
        wall: Time::from_millis(1_765_000_000_000),
    }
}

fn id(n: u8) -> InstallationId {
    InstallationId::from_bytes([n; 16])
}

/// The plugin `name`, its installation id made of the byte `n`: it starts with the host when
/// `startup`, and consumes the store's one service unless it is the store.
fn plugin(name: &str, n: u8, startup: bool) -> Installed {
    let activation = if startup { "startup" } else { "onDemand" };
    let endpoint = r#""kind": "service", "name": "store.get", "version": 1"#;
    let (exposes, consumes) = if name == STORE {
        let one = format!(r#"{{{endpoint}, "protected": false, "purpose": {{"en": "Reads."}}}}"#);
        (one, String::new())
    } else {
        let provider = format!(r#""provider": {{"publisher": "local", "id": "{STORE}"}}"#);
        let one = format!(r#"{{{provider}, {endpoint}, "purpose": {{"en": "Reads."}}}}"#);
        (String::new(), one)
    };
    let text = format!(
        r#"{{"kind": "geppio-plugin", "version": 1, "api": "1.0", "id": "{name}",
            "name": {{"en": "Sample"}}, "pluginVersion": "1.0.0", "entry": "main.js",
            "activation": "{activation}", "capabilities": [], "exposes": [{exposes}],
            "consumes": [{consumes}]}}"#
    );
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse(name).unwrap(),
    };
    Installed {
        installation: Installation::new(plugin, id(n)),
        manifest: manifest::parse(text.as_bytes()).unwrap(),
        code: Vec::new(),
        enabled: true,
    }
}

/// A start with `installed`, none of them new, everything kept for the run only.
fn only(installed: Vec<Installed>) -> Start<MemoryDisk> {
    Start {
        known: installed.iter().map(|p| p.installation.clone()).collect(),
        installed,
        folder: None,
        policy: Policy::open(),
        trust: Trust::NotTrusted,
        locale: Locale::En,
    }
}

/// A data folder on a disk of its own, with its writer.
struct Folder {
    disk: MemoryDisk,
    profile: Profile<MemoryDisk>,
    writer: Writer<MemoryDisk>,
    path: String,
}

impl Folder {
    fn new(tag: &str) -> Folder {
        let disk = MemoryDisk::new();
        let path = format!(r"C:\Temp\geppio-test-{tag}");
        let app_data = r"C:\Users\x\AppData\Roaming";
        for folder in [path.as_str(), app_data] {
            disk.add_folders(folder).unwrap();
        }
        let temp = Path::new(r"C:\Temp");
        let location = locate::test(&disk, &path, temp, Some(app_data)).unwrap();
        let profile = Profile::new(disk.clone(), location).unwrap();
        let (writer, _failures) = Writer::start(profile.clone()).unwrap();
        let folder = Folder {
            disk,
            profile,
            writer,
            path,
        };
        // The writer first clears what an earlier run left: what a test counts begins after it.
        folder.settle();
        folder
    }

    /// A start with `installed` over this folder.
    fn with(&self, installed: Vec<Installed>) -> Start<MemoryDisk> {
        Start {
            folder: Some((self.profile.clone(), self.writer.clone())),
            ..only(installed)
        }
    }

    /// Everything queued is on the disk.
    fn settle(&self) {
        assert!(self.writer.flush(PATIENCE).complete);
    }

    fn grants_file(&self) -> String {
        format!(r"{}\plugin-grants.json", self.path)
    }
}

/// Starts `plugins` over `start`, `set_up` writing the scripts on the thread.
fn started(
    plugins: &Plugins,
    start: Start<MemoryDisk>,
    set_up: impl FnOnce(&MemoryRuntime) + Send + 'static,
) {
    started_at(plugins, start, ManualClock::new(now()), set_up);
}

/// As [`started`], by `clock`.
fn started_at(
    plugins: &Plugins,
    start: Start<MemoryDisk>,
    clock: impl Clock + Send + 'static,
    set_up: impl FnOnce(&MemoryRuntime) + Send + 'static,
) {
    plugins
        .start(Builder::new(), start, move || {
            let runtime = MemoryRuntime::new();
            set_up(&runtime);
            Ok((runtime, Box::new(clock) as Box<dyn Clock>))
        })
        .unwrap();
}

/// Holds the thread in the first turn of a plugin, until released.
struct Hold {
    reached: Receiver<()>,
    release: Sender<()>,
}

/// A hold, and what makes the script that is held by it.
fn hold() -> (Hold, impl FnOnce(&MemoryRuntime, &str) + Send + 'static) {
    let ((reach, reached), (release, held)) = (channel(), channel::<()>());
    let script = move |runtime: &MemoryRuntime, plugin: &str| {
        let held = std::rc::Rc::new(held);
        runtime.script(plugin, move || {
            let (reach, held) = (reach.clone(), std::rc::Rc::clone(&held));
            starting(move |guest| {
                reach.send(()).unwrap();
                let _ = held.recv();
                guest.started();
            })
        });
    };
    (Hold { reached, release }, script)
}

impl Hold {
    /// Once the thread is held.
    fn reached(&self) {
        self.reached.recv_timeout(PATIENCE).unwrap();
    }

    fn release(&self) {
        let _ = self.release.send(());
    }
}

/// A script that does `first` when its instance starts and nothing else.
fn starting(mut first: impl FnMut(&mut Guest<'_>) + 'static) -> Script {
    Box::new(move |frame, guest| {
        if matches!(frame, ToGuest::Init(_)) {
            first(guest);
        }
    })
}

/// `storage.set` of the key `n`.
fn keep(value: u64) -> MethodCall {
    MethodCall::StorageSet {
        key: StorageKey::parse("n").unwrap(),
        value: Json::from_host_value(value.into()).unwrap(),
    }
}

/// Wakes the test's thread.
struct Unpark(std::thread::Thread);

impl std::task::Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Waits for the handle's signal.
fn marked(signal: &Arc<Signal>) {
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut wait = signal.wait();
    let late = Instant::now() + PATIENCE;
    while Pin::new(&mut wait).poll(&mut cx).is_pending() {
        let left = late.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "nothing came from the plugins' thread");
        std::thread::park_timeout(left);
    }
}

/// Takes reports until `enough` says so of all of them together.
fn until(plugins: &Plugins, enough: impl Fn(&Report) -> bool) -> Report {
    let signal = plugins.changed();
    let mut all = Report::default();
    loop {
        all.add(plugins.take());
        if enough(&all) {
            return all;
        }
        marked(&signal);
    }
}

/// Sends `message` and waits for its answer.
fn asked(plugins: &Plugins, message: Message) -> Answer {
    let no = plugins.send(message).unwrap();
    let report = until(plugins, |report| {
        report.answers.iter().any(|(at, _)| *at == no)
    });
    let mut answers = report.answers.into_iter();
    answers.find(|(at, _)| *at == no).unwrap().1
}

/// Takes what the thread told until it sleeps with nothing more to tell.
fn caught_up(plugins: &Plugins, rests: &Receiver<Next>) {
    loop {
        while next_rest(rests) == Next::Again {}
        let behind = plugins.inner.out.peek(|_, behind| behind);
        let _ = plugins.take();
        if !behind {
            return;
        }
    }
}

/// The next rest of the thread.
fn next_rest(rests: &Receiver<Next>) -> Next {
    rests.recv_timeout(PATIENCE).unwrap()
}
