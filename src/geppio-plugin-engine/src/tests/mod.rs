//! The engine's own tests: the embedded module loads through the platform crate's pinned
//! loader; a plugin's source becomes bytecode in an instance that only parses it; the runtime
//! starts instances, runs a turn per host frame with the prelude and the `geppio` global,
//! decides breaches itself, and disposes an instance after any.

mod answers;
mod broken;
mod deepest;
mod desk;
mod hostile;
mod measure;
mod names;
mod pace;
mod packed;
mod prelude;
mod projects;
mod runtime;
mod ui;
mod values;
mod weight;

use std::sync::{Arc, OnceLock};

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{Consumed, Init, StartReason, ToHost};
use geppio_plugin_api::{
    ApiLevel, Budgets, Channel, EndpointKey, FrameProblem, Locale, Manifest, PluginId, PluginRef,
    Publisher, Received, ToGuest, manifest,
};
use geppio_plugin_host::{Launch, PluginRuntime, Time, TurnEnd};

use crate::{Engine, EngineInstance, EngineRuntime};

/// The engine, loaded once for the tests of this crate.
pub(crate) fn engine() -> Arc<Engine> {
    static ENGINE: OnceLock<Arc<Engine>> = OnceLock::new();
    Arc::clone(ENGINE.get_or_init(|| Arc::new(Engine::load().expect("the engine loads"))))
}

/// The time of day the tests' plugins see.
pub(crate) const NOW_MS: u64 = 1_765_000_000_000;

/// [`NOW_MS`], as the host passes it.
pub(crate) fn wall() -> Time {
    Time::from_millis(NOW_MS)
}

pub(crate) fn runtime() -> EngineRuntime {
    EngineRuntime::new(engine())
}

pub(crate) fn test_manifest() -> Manifest {
    manifest_of(FIRST_LEVEL)
}

/// The level of the plugins of these tests, but for those that draw ([`ui`]).
const FIRST_LEVEL: &str = "1.0";

/// The manifest of the plugin the tests run, for the API's `level`.
fn manifest_of(level: &str) -> Manifest {
    let text = format!(
        r#"{{"kind": "geppio-plugin", "version": 1, "api": "{level}", "id": "acme.test",
            "name": {{"en": "Test"}}, "pluginVersion": "1.0.0", "entry": "main.js",
            "activation": "startup", "capabilities": [], "exposes": [], "consumes": []}}"#
    );
    manifest::parse(text.as_bytes()).expect("manifest")
}

/// The `init` frame the host sends a plugin with `budgets`.
pub(crate) fn init(budgets: Budgets) -> Vec<u8> {
    init_sharing(FIRST_LEVEL, budgets, Vec::new(), Vec::new())
}

/// The plugin the tests run.
pub(crate) fn test_plugin() -> PluginRef {
    PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse("acme.test").expect("id"),
    }
}

/// The `init` frame of a plugin of the API's `level` with `budgets` that exposes `exposes` and
/// consumes `consumes`.
fn init_sharing(
    level: &str,
    budgets: Budgets,
    exposes: Vec<EndpointKey>,
    consumes: Vec<Consumed>,
) -> Vec<u8> {
    ToGuest::Init(Init {
        api: ApiLevel::parse(level).expect("level"),
        plugin: test_plugin(),
        reason: StartReason::Startup,
        locale: Locale::En,
        persistent: false,
        budgets,
        exposes,
        consumes,
    })
    .encode()
    .into_bytes()
}

/// A plugin instance running `source` with `budgets`, its `init` delivered: the instance,
/// the frames of that first turn read by the host's own channel, and how the turn ended.
pub(crate) struct Started {
    pub(crate) runtime: EngineRuntime,
    pub(crate) instance: EngineInstance,
    pub(crate) channel: Channel,
    pub(crate) frames: Vec<ToHost>,
    pub(crate) end: TurnEnd,
}

/// Reads `bytes` with `channel` as the broker would: a frame the prelude may send.
pub(crate) fn read(channel: &mut Channel, bytes: &[u8]) -> ToHost {
    accepted(channel.receive(bytes), bytes)
}

/// The frame that `read` says the host acts on.
fn accepted(read: Result<Received, FrameProblem>, bytes: &[u8]) -> ToHost {
    match read {
        Ok(Received::Frame(frame)) => frame.into_frame(),
        other => panic!(
            "not a frame the host acts on: {other:?} for {}",
            String::from_utf8_lossy(bytes)
        ),
    }
}

pub(crate) fn start_with(source: &str, budgets: Budgets) -> Started {
    start_exposing(source, budgets, Vec::new())
}

pub(crate) fn start_exposing(source: &str, budgets: Budgets, exposes: Vec<EndpointKey>) -> Started {
    start_sharing(source, budgets, exposes, Vec::new())
}

pub(crate) fn start_sharing(
    source: &str,
    budgets: Budgets,
    exposes: Vec<EndpointKey>,
    consumes: Vec<Consumed>,
) -> Started {
    start_of(FIRST_LEVEL, source, budgets, exposes, consumes)
}

/// The same with a plugin of the API's `level`.
fn start_of(
    level: &str,
    source: &str,
    budgets: Budgets,
    exposes: Vec<EndpointKey>,
    consumes: Vec<Consumed>,
) -> Started {
    let manifest = manifest_of(level);
    let mut runtime = runtime();
    let launch = Launch {
        manifest: &manifest,
        code: source.as_bytes(),
        budgets,
    };
    let mut instance = runtime.start(launch, wall()).expect("the instance starts");
    let init = init_sharing(level, budgets, exposes, consumes);
    let turn = runtime.deliver(&mut instance, &init, wall());
    let mut channel = Channel::new(manifest.level());
    let (frames, end) = turn.into_parts();
    let frames = frames
        .iter()
        .map(|bytes| read(&mut channel, bytes))
        .collect();
    Started {
        runtime,
        instance,
        channel,
        frames,
        end,
    }
}

pub(crate) fn start(source: &str) -> Started {
    start_with(source, DEFAULTS)
}

/// The text of the log lines among `frames`.
pub(crate) fn logs(frames: &[ToHost]) -> Vec<String> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            ToHost::Log { message, .. } => Some(message.raw().to_owned()),
            _ => None,
        })
        .collect()
}
