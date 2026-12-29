//! The engine behind the real broker: `PluginHost` over `EngineRuntime`, with the test plugins
//! in plain JavaScript (`tests/plugins/`, each a manifest and a few dozen lines) proving the
//! plugin model's properties end to end, through the `geppio` global a plugin really has.
//!
//! Every test runs on a thread made as the application's plugins' thread is
//! ([`host_thread`]), and fails instead of hanging when that thread does not come back. Time is
//! the test's: both clocks are set by hand ([`ManualClock`]) and plugins see the wall clock's
//! time of day; the thread's processor time is the system's unless a test freezes it. Real time
//! counts only where the property is a deadline (a computation interrupted at its budget, a
//! pump's bound), with generous bounds.

mod answers;
mod callers;
mod data;
mod deputy;
mod hogs;
mod measure;
mod measure_areas;
mod measure_drawing;
mod misbehaving;
mod pace;
mod panel;
mod projects;
mod refusals;
mod rule;
mod sharing;
mod ticker;
mod values;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use geppio_fs::disk::memory::MemoryDisk;
use geppio_plugin_api::{
    EndpointKey, EndpointKind, EndpointVersion, Locale, Manifest, Name, PluginRef, Publisher,
    manifest,
};
use geppio_plugin_engine::{Engine, EngineInstance, EngineRuntime, SystemClock, host_thread};
use geppio_plugin_host::authority::Policy;
use geppio_plugin_host::broker::{Broker, EndCause, Give, Run, Setup};
use geppio_plugin_host::testing::ManualClock;
use geppio_plugin_host::{
    Breach, Clock, GrantStore, Installation, InstallationId, Launch, Lifetime, MemoryStore,
    Monotonic, Now, PluginHost, PluginRuntime, ProjectViews, Pumped, Time, Turn,
};

/// The engine, loaded once for this binary (one engine per process).
fn engine() -> Arc<Engine> {
    static ENGINE: OnceLock<Arc<Engine>> = OnceLock::new();
    Arc::clone(ENGINE.get_or_init(|| Arc::new(Engine::load().expect("the engine loads"))))
}

/// When every test starts: the monotonic clock at its origin, the time of day in December 2025.
const WALL_MS: u64 = 1_765_000_000_000;

fn start() -> Now {
    Now {
        monotonic: Monotonic::ORIGIN,
        wall: Time::from_millis(WALL_MS),
    }
}

/// The bound of one pump in these tests.
const PUMP_MS: u64 = 50;

/// How long a test may take on its thread before it fails.
const PATIENCE: Duration = Duration::from_secs(120);

/// Runs `test` on a thread made as the plugins' thread is, and returns what it returns; a
/// panic there fails the test with its message, and a thread that does not come back within
/// [`PATIENCE`] fails it too.
#[expect(clippy::panic, reason = "a test helper fails the test it runs")]
fn on_host_thread<T: Send + 'static>(test: impl FnOnce() -> T + Send + 'static) -> T {
    let (sent, received) = mpsc::channel();
    let thread = host_thread()
        .spawn(move || {
            let _ = sent.send(test());
        })
        .expect("the plugins' thread starts");
    match received.recv_timeout(PATIENCE) {
        Ok(value) => {
            let _ = thread.join();
            value
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => match thread.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => panic!("the plugins' thread ended without an answer"),
        },
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("the plugins' thread did not come back"),
    }
}

/// A test plugin's manifest and code, from `tests/plugins/<folder>/`.
macro_rules! plugin {
    ($folder:literal) => {
        crate::Plugin {
            manifest: include_bytes!(concat!("../plugins/", $folder, "/geppio-plugin.json")),
            code: include_bytes!(concat!("../plugins/", $folder, "/main.js")),
        }
    };
    ($folder:literal, $manifest:literal) => {
        crate::Plugin {
            manifest: include_bytes!(concat!("../plugins/", $folder, "/", $manifest)),
            code: include_bytes!(concat!("../plugins/", $folder, "/main.js")),
        }
    };
}
pub(crate) use plugin;

/// A test plugin's files.
#[derive(Clone, Copy)]
struct Plugin {
    manifest: &'static [u8],
    code: &'static [u8],
}

impl Plugin {
    fn manifest(self) -> Manifest {
        manifest::parse(self.manifest).expect("a test plugin's manifest")
    }
}

/// What the runtime around the engine saw: every frame an instance handed back, when each
/// start and each turn of a delivery began, and how many there were, those that went on with a
/// delivery also by themselves. Plugin code runs only in a start or such a turn.
#[derive(Default)]
struct Seen {
    runs: Cell<u64>,
    went_on: Cell<u64>,
    stops: Cell<u64>,
    begun: RefCell<Vec<Instant>>,
    frames: RefCell<Vec<SeenFrame>>,
    instances: Cell<u64>,
}

/// A frame an instance handed back.
#[derive(Clone)]
struct SeenFrame {
    /// Its plugin's id.
    plugin: String,
    /// Which start made its instance, counted from 1.
    instance: u64,
    /// Which run (a start, or a turn of a delivery) handed it back, counted from 1.
    turn: u64,
    bytes: Vec<u8>,
}

impl SeenFrame {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

impl Seen {
    /// The frames the instances of `plugin` (its id) handed back, in order.
    fn frames_of(&self, plugin: &str) -> Vec<SeenFrame> {
        self.frames
            .borrow()
            .iter()
            .filter(|frame| frame.plugin == plugin)
            .cloned()
            .collect()
    }

    /// The same, by instance.
    fn by_instance(&self, plugin: &str) -> Vec<Vec<Vec<u8>>> {
        let mut by_instance: Vec<(u64, Vec<Vec<u8>>)> = Vec::new();
        for frame in self.frames_of(plugin) {
            match by_instance.last_mut() {
                Some((last, frames)) if *last == frame.instance => frames.push(frame.bytes),
                _ => by_instance.push((frame.instance, vec![frame.bytes])),
            }
        }
        by_instance.into_iter().map(|(_, frames)| frames).collect()
    }
}

/// The engine's runtime, watched ([`Seen`]).
struct Watched {
    inner: EngineRuntime,
    seen: Rc<Seen>,
}

/// An engine instance with the id of its plugin and its start.
struct WatchedInstance {
    inner: EngineInstance,
    plugin: String,
    start: u64,
}

impl Watched {
    /// A turn of `instance`, watched.
    fn turn(
        &mut self,
        instance: &mut WatchedInstance,
        run: impl FnOnce(&mut EngineRuntime, &mut EngineInstance) -> Turn,
    ) -> Turn {
        self.seen.begun.borrow_mut().push(Instant::now());
        self.seen.runs.set(self.seen.runs.get() + 1);
        let turn = run(&mut self.inner, &mut instance.inner);
        let mut frames = self.seen.frames.borrow_mut();
        for bytes in turn.frames().iter() {
            frames.push(SeenFrame {
                plugin: instance.plugin.clone(),
                instance: instance.start,
                turn: self.seen.runs.get(),
                bytes: bytes.to_vec(),
            });
        }
        turn
    }
}

impl PluginRuntime for Watched {
    type Instance = WatchedInstance;

    fn start(&mut self, launch: Launch<'_>, wall: Time) -> Result<WatchedInstance, Breach> {
        self.seen.begun.borrow_mut().push(Instant::now());
        self.seen.runs.set(self.seen.runs.get() + 1);
        let plugin = launch.manifest.id().as_str().to_owned();
        let inner = self.inner.start(launch, wall)?;
        let start = self.seen.instances.get() + 1;
        self.seen.instances.set(start);
        Ok(WatchedInstance {
            inner,
            plugin,
            start,
        })
    }

    fn deliver(&mut self, instance: &mut WatchedInstance, frame: &[u8], wall: Time) -> Turn {
        self.turn(instance, |engine, inner| engine.deliver(inner, frame, wall))
    }

    fn go_on(&mut self, instance: &mut WatchedInstance, wall: Time) -> Turn {
        self.seen.went_on.set(self.seen.went_on.get() + 1);
        self.turn(instance, |engine, inner| engine.go_on(inner, wall))
    }

    fn stop(&mut self, instance: WatchedInstance) {
        self.seen.stops.set(self.seen.stops.get() + 1);
        self.inner.stop(instance.inner);
    }
}

/// How the test's clock reads the thread's processor time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Processor {
    /// As if the thread computed all the time that passed: every time breach is the plugin's,
    /// however busy the machine running the tests.
    Computing,
    /// The system's: whether a time breach is the plugin's depends on the machine's load.
    Real,
    /// Never moving: every time breach looks like one the machine caused.
    Frozen,
}

/// The clocks of a test: the time of day and the monotonic clock set by hand (the monotonic
/// one also running in real time when a test asks, the time of day also moving a second at
/// each reading when a test asks), the processor time as [`Processor`] says.
struct TestClock {
    manual: ManualClock,
    system: SystemClock,
    processor: Processor,
    real_monotonic: bool,
    racing_wall: Option<Cell<u64>>,
}

impl Clock for TestClock {
    fn monotonic_us(&self) -> u64 {
        let real = if self.real_monotonic {
            self.system.monotonic_us()
        } else {
            0
        };
        self.manual.monotonic_us().saturating_add(real)
    }

    fn wall_ms(&self) -> u64 {
        let raced = self.racing_wall.as_ref().map_or(0, |readings| {
            readings.set(readings.get() + 1);
            readings.get() * 1_000
        });
        self.manual.wall_ms() + raced
    }

    fn thread_us(&self) -> Option<u64> {
        match self.processor {
            Processor::Computing => Some(self.system.monotonic_us()),
            Processor::Real => self.system.thread_us(),
            Processor::Frozen => Some(0),
        }
    }
}

/// What a lab is made with.
struct Options {
    setup: Setup<MemoryDisk>,
    processor: Processor,
    real_monotonic: bool,
    racing_wall: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            setup: setup(GrantStore::new()),
            processor: Processor::Computing,
            real_monotonic: false,
            racing_wall: false,
        }
    }
}

/// The broker's setup with `grants`, in memory, under an open policy.
fn setup(grants: GrantStore) -> Setup<MemoryDisk> {
    Setup {
        grants,
        file: None,
        policy: Policy::open(),
        projects: ProjectViews::default(),
        locale: Locale::En,
        save_bound: Duration::from_secs(30),
        data: Box::new(MemoryStore::new()),
        numbers: Arc::default(),
        known: Vec::new(),
    }
}

/// A host over the engine with the test plugins it installs, on the test's clock.
struct Lab {
    host: PluginHost<Watched, MemoryDisk>,
    clock: ManualClock,
    seen: Rc<Seen>,
    next: u8,
}

impl Lab {
    fn new() -> Lab {
        Lab::with(Options::default())
    }

    fn with(options: Options) -> Lab {
        let clock = ManualClock::new(start());
        let seen = Rc::new(Seen::default());
        let runtime = Watched {
            inner: EngineRuntime::new(engine()),
            seen: Rc::clone(&seen),
        };
        let test_clock = TestClock {
            manual: clock.clone(),
            system: SystemClock::new(),
            processor: options.processor,
            real_monotonic: options.real_monotonic,
            racing_wall: options.racing_wall.then(|| Cell::new(0)),
        };
        let host = PluginHost::new(Broker::new(options.setup), runtime, Box::new(test_clock));
        Lab {
            host,
            clock,
            seen,
            next: 0,
        }
    }

    /// Installs `plugin` under the next installation id.
    fn install(&mut self, plugin: Plugin) -> InstallationId {
        self.next += 1;
        let installation = installation_of(&plugin.manifest(), self.next);
        self.host
            .control()
            .install(
                installation.clone(),
                plugin.manifest(),
                plugin.code.to_vec(),
            )
            .expect("installed");
        installation.id()
    }

    /// Installs a plugin `id` that starts with the host, declares nothing and runs `code`.
    fn install_code(&mut self, id: &str, code: &str) -> InstallationId {
        self.install_sharing(id, "", "", code)
    }

    /// Installs a plugin `id` that starts with the host and runs `code`, with the endpoints it
    /// `exposes` and `consumes` as its manifest declares them.
    fn install_sharing(
        &mut self,
        id: &str,
        exposes: &str,
        consumes: &str,
        code: &str,
    ) -> InstallationId {
        let text = format!(
            r#"{{"kind": "geppio-plugin", "version": 1, "api": "1.0", "id": "{id}",
                "name": {{"en": "Test"}}, "pluginVersion": "1.0.0", "entry": "main.js",
                "activation": "startup", "capabilities": [], "exposes": [{exposes}],
                "consumes": [{consumes}]}}"#
        );
        let manifest = manifest::parse(text.as_bytes()).expect("a manifest");
        self.next += 1;
        let installation = installation_of(&manifest, self.next);
        self.host
            .control()
            .install(installation.clone(), manifest, code.as_bytes().to_vec())
            .expect("installed");
        installation.id()
    }

    /// Pumps until nothing waits (each pump bounded by [`PUMP_MS`]).
    #[expect(clippy::panic, reason = "a test helper fails the test it runs")]
    fn drain(&mut self) {
        for _ in 0..10_000 {
            if self.host.pump(PUMP_MS) == Pumped::Done {
                return;
            }
        }
        panic!("the pumps never ran out of work");
    }

    /// Starts the plugins that start with the host, and runs them.
    fn start_up(&mut self) {
        self.host.start_up();
        self.drain();
    }

    /// Moves both clocks `ms` on, then the host's tick, and runs what it queued.
    fn later(&mut self, ms: u64) {
        self.clock.pass(ms, 0);
        self.host.tick();
        self.drain();
    }

    /// Stops `installation`, then starts the plugins that start with the host again.
    fn restart(&mut self, installation: InstallationId) {
        self.host.control().stop(installation).expect("stopped");
        self.drain();
        self.start_up();
    }

    /// `installation`'s log lines, as written.
    fn lines(&self, installation: InstallationId) -> Vec<String> {
        self.host
            .broker()
            .log(installation)
            .map(|record| record.raw().to_owned())
            .collect()
    }

    /// Takes `installation`'s log lines since the last look.
    fn take_lines(&self, installation: InstallationId, after: &mut usize) -> Vec<String> {
        let lines = self.lines(installation);
        let new = lines[(*after).min(lines.len())..].to_vec();
        *after = lines.len();
        new
    }

    /// How `installation`'s instances ended, the oldest first.
    fn ends(&self, installation: InstallationId) -> Vec<EndCause> {
        self.host
            .broker()
            .ends(installation)
            .map(|end| end.cause.clone())
            .collect()
    }

    /// How many of `installation`'s ends were failures.
    fn failures(&self, installation: InstallationId) -> usize {
        self.ends(installation)
            .iter()
            .filter(|cause| cause.failure())
            .count()
    }

    fn run_state(&self, installation: InstallationId) -> Option<Run> {
        self.host.broker().run_state(installation)
    }

    /// Grants `holder` the edge to `name` (version 1) of `provider`, until revoked.
    fn give_edge(
        &mut self,
        holder: InstallationId,
        provider: InstallationId,
        kind: EndpointKind,
        name: &str,
    ) {
        let give = Give::Edge {
            provider,
            key: key(kind, name),
            lifetime: Lifetime::UntilRevoked,
        };
        self.host.control().give(holder, give).expect("granted");
    }
}

/// The installation of the local plugin `manifest` is, its id made of the byte `n`.
fn installation_of(manifest: &Manifest, n: u8) -> Installation {
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: manifest.id().clone(),
    };
    Installation::new(plugin, InstallationId::from_bytes([n; 16]))
}

/// The endpoint `name`, version 1, of `kind`.
fn key(kind: EndpointKind, name: &str) -> EndpointKey {
    EndpointKey {
        kind,
        name: Name::parse_endpoint(name).expect("an endpoint name"),
        version: EndpointVersion::new(1).expect("a version"),
    }
}
