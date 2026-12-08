//! The engine behind the real broker: `PluginHost` over `EngineRuntime`, with the trivial test
//! plugin (`plugins/trivial`, plain JavaScript) and plugins that misbehave. Every time the
//! host acts on is the test's; only a computation's deadline is real, and the bounds asserted
//! about it are generous: the property is the interruption, not its timing.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use geppio_fs::disk::memory::MemoryDisk;
use geppio_plugin_api::{Locale, Manifest, PluginId, PluginRef, Publisher, manifest};
use geppio_plugin_engine::{Engine, EngineRuntime};
use geppio_plugin_host::authority::{Policy, Trust};
use geppio_plugin_host::broker::{Broker, EndCause, Setup};
use geppio_plugin_host::{
    Breach, GrantStore, Installation, InstallationId, MemoryStore, PluginHost, Time,
};

type Host = PluginHost<EngineRuntime, MemoryDisk>;

fn engine() -> Arc<Engine> {
    static ENGINE: OnceLock<Arc<Engine>> = OnceLock::new();
    Arc::clone(ENGINE.get_or_init(|| Arc::new(Engine::load().expect("the engine loads"))))
}

fn clock() -> u64 {
    1_765_000_000_000
}

fn now() -> Time {
    Time::from_millis(clock())
}

fn host() -> Host {
    let broker = Broker::new(Setup {
        grants: GrantStore::new(),
        file: None,
        policy: Policy::open(),
        trust: Trust::NotTrusted,
        locale: Locale::En,
        save_bound: Duration::from_secs(30),
        data: Box::new(MemoryStore::new()),
    });
    PluginHost::new(broker, EngineRuntime::new(engine(), clock))
}

fn installation(id: &str, n: u8) -> Installation {
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse(id).expect("id"),
    };
    Installation::new(plugin, InstallationId::from_bytes([n; 16]))
}

/// A manifest of a plugin `id` that starts with the host and declares nothing.
fn startup_manifest(id: &str) -> Manifest {
    let text = format!(
        r#"{{"kind": "geppio-plugin", "version": 1, "api": "1.0", "id": "{id}",
            "name": {{"en": "Test"}}, "pluginVersion": "1.0.0", "entry": "main.js",
            "activation": "startup", "capabilities": [], "exposes": [], "consumes": []}}"#
    );
    manifest::parse(text.as_bytes()).expect("manifest")
}

/// Installs the trivial plugin as installation `n`.
fn install_trivial(host: &mut Host, n: u8) -> InstallationId {
    let manifest = manifest::parse(include_bytes!("plugins/trivial/geppio-plugin.json"))
        .expect("the trivial plugin's manifest");
    let code = include_bytes!("plugins/trivial/main.js").to_vec();
    let trivial = installation("acme.trivial", n);
    host.control()
        .install(trivial.clone(), manifest, code, now())
        .expect("installed");
    trivial.id()
}

/// Installs a plugin `id` running `code`, as installation `n`.
fn install(host: &mut Host, id: &str, n: u8, code: &str) -> InstallationId {
    let plugin = installation(id, n);
    host.control()
        .install(
            plugin.clone(),
            startup_manifest(id),
            code.as_bytes().to_vec(),
            now(),
        )
        .expect("installed");
    plugin.id()
}

fn lines(host: &Host, installation: InstallationId) -> Vec<String> {
    host.broker()
        .log(installation)
        .map(|record| record.raw().to_owned())
        .collect()
}

fn last_end(host: &Host, installation: InstallationId) -> Option<EndCause> {
    host.broker()
        .ends(installation)
        .last()
        .map(|end| end.cause.clone())
}

/// The trivial plugin starts with the host, keeps and reads its own data, logs, has its timer
/// fire through the host's clock, and stops: Stop ends it and its timers at once.
#[test]
fn the_trivial_plugin_lives_through_the_real_broker() {
    let mut host = host();
    let trivial = install_trivial(&mut host, 1);
    host.start_up(now());
    assert_eq!(lines(&host, trivial), ["started with count 1"]);
    assert!(host.broker().instance_of(trivial).is_some());

    host.tick(now().after(999));
    assert_eq!(lines(&host, trivial).len(), 1, "not yet");
    host.tick(now().after(1_000));
    host.tick(now().after(2_000));
    assert_eq!(
        lines(&host, trivial),
        ["started with count 1", "tick 2", "tick 3"]
    );

    host.control()
        .stop(trivial, now().after(2_500))
        .expect("stopped");
    host.pump(now().after(2_500));
    assert_eq!(host.broker().instance_of(trivial), None);
    assert_eq!(last_end(&host, trivial), Some(EndCause::Stopped));
    host.tick(now().after(10_000));
    assert_eq!(lines(&host, trivial).len(), 3, "its timer was cleared");
    assert_eq!(host.broker().instance_of(trivial), None);

    // Started again, it finds its own data.
    host.control().resume(trivial).expect("resumed");
    host.start_up(now().after(11_000));
    assert_eq!(
        lines(&host, trivial).last().map(String::as_str),
        Some("started with count 4")
    );
}

/// Code that never returns is interrupted at its event budget (a time breach, a failure); the
/// host goes on and another plugin in it runs.
#[test]
fn a_loop_at_start_is_a_time_breach_and_the_host_stays_responsive() {
    // The host runs on a thread of its own: the test fails instead of hanging if interruption
    // breaks.
    let (sent, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut host = host();
        let hog = install(&mut host, "acme.hog", 1, "for (;;) {}");
        let trivial = install_trivial(&mut host, 2);
        host.start_up(now());
        let first = (last_end(&host, hog), lines(&host, trivial));
        host.tick(now().after(1_000));
        let _ = sent.send((first, lines(&host, trivial)));
    });
    let ((hog_end, started), ticked) = received
        .recv_timeout(Duration::from_secs(60))
        .expect("the host got its thread back");
    assert_eq!(hog_end, Some(EndCause::Breach(Breach::Time)));
    assert!(EndCause::Breach(Breach::Time).failure());
    assert_eq!(started, ["started with count 1"]);
    assert_eq!(ticked.last().map(String::as_str), Some("tick 2"));
}

/// Memory past the cap is a memory breach, decided by the host, even when the code catches
/// its out-of-memory error.
#[test]
fn growth_past_the_memory_budget_is_a_memory_breach() {
    let mut host = host();
    let greedy = install(
        &mut host,
        "acme.greedy",
        1,
        "const kept = [];\n\
         try { for (;;) kept.push(new Array(100000).fill(1)); }\n\
         catch (error) { geppio.log.info('caught'); }\n\
         for (;;) {}",
    );
    host.start_up(now());
    assert_eq!(
        last_end(&host, greedy),
        Some(EndCause::Breach(Breach::Memory))
    );
    assert!(lines(&host, greedy).is_empty(), "its code never caught it");
}

/// A source that does not compile is a failed start.
#[test]
fn a_syntax_error_is_a_failed_start() {
    let mut host = host();
    let broken = install(&mut host, "acme.broken", 1, "export const = ;");
    host.start_up(now());
    assert_eq!(
        last_end(&host, broken),
        Some(EndCause::Breach(Breach::Trap))
    );
    assert_eq!(host.broker().instance_of(broken), None);
}

/// An exception at start is a failed start carrying the plugin's own text.
#[test]
fn an_exception_at_start_is_a_failed_start_with_its_text() {
    let mut host = host();
    let thrower = install(
        &mut host,
        "acme.thrower",
        1,
        "geppio.log.info('about to fail');\nthrow new Error('boom');",
    );
    host.start_up(now());
    match last_end(&host, thrower) {
        Some(EndCause::StartFailed(text)) => assert_eq!(text.raw(), "Error: boom"),
        other => panic!("{other:?}"),
    }
    assert_eq!(lines(&host, thrower), ["about to fail"]);
}

/// More requests in one turn than a turn may hold is a flood: the instance ends, a failure,
/// and none of the turn's frames is read (not even the log line sent first).
#[test]
fn a_turn_past_its_frames_is_a_flood_with_nothing_read() {
    let mut host = host();
    let flooder = install(
        &mut host,
        "acme.flooder",
        1,
        "geppio.log.info('before');\nfor (let i = 0; i < 1100; i++) geppio.storage.keys();",
    );
    host.start_up(now());
    assert_eq!(last_end(&host, flooder), Some(EndCause::Flood));
    assert!(lines(&host, flooder).is_empty());
}
