//! Manifests, installations and scopes for the tests: a manifest is written as JSON and read
//! by the contract's own reader, so every test works on manifests a plugin could ship.

use geppio_format::Plain;
use geppio_plugin_api::scope::ScopeKind;
use geppio_plugin_api::{
    EndpointKey, EndpointKind, EndpointVersion, Manifest, Name, PluginId, PluginRef, Publisher,
    Scope, manifest,
};
use serde_json::{Value, json};

use crate::identity::{Installation, InstallationId};

/// The consumer of the usual scenario.
pub const READER: &str = "acme.reader";
/// The provider of the usual scenario.
pub const STORE: &str = "acme.store";
/// A third plugin.
pub const OTHER: &str = "acme.other";

/// A local plugin.
pub fn plugin(id: &str) -> PluginRef {
    PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse(id).unwrap(),
    }
}

/// An installation of the local plugin `id`, its id made of the byte `n`.
pub fn installation(id: &str, n: u8) -> Installation {
    Installation::new(plugin(id), InstallationId::from_bytes([n; 16]))
}

/// The manifest of `id` with these capability declarations, exposures and consumptions.
pub fn manifest(id: &str, capabilities: Value, exposes: Value, consumes: Value) -> Manifest {
    activated(id, "onDemand", capabilities, exposes, consumes)
}

/// The manifest of `id` with this activation (`onDemand` or `startup`).
pub fn activated(
    id: &str,
    activation: &str,
    capabilities: Value,
    exposes: Value,
    consumes: Value,
) -> Manifest {
    let text = json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.0", "id": id,
        "name": {"en": "Sample"}, "pluginVersion": "1.0.0", "entry": "main.js",
        "activation": activation, "capabilities": capabilities, "exposes": exposes,
        "consumes": consumes,
    })
    .to_string();
    manifest::parse(text.as_bytes()).unwrap()
}

/// The manifest of `id` at 1.1 with these capability declarations, sharing nothing.
pub fn interface(id: &str, capabilities: Value) -> Manifest {
    sharing_interface(id, capabilities, json!([]), json!([]))
}

/// The manifest of `id` at 1.1 with these capability declarations, exposures and consumptions.
pub fn sharing_interface(
    id: &str,
    capabilities: Value,
    exposes: Value,
    consumes: Value,
) -> Manifest {
    let text = json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": id,
        "name": {"en": "Sample"}, "pluginVersion": "1.0.0", "entry": "main.js",
        "activation": "onDemand", "capabilities": capabilities, "exposes": exposes,
        "consumes": consumes,
    })
    .to_string();
    manifest::parse(text.as_bytes()).unwrap()
}

/// A declaration of a capability without a scope.
pub fn declaration(name: &str, purpose: &str) -> Value {
    json!({"name": name, "purpose": {"en": purpose}})
}

/// A declaration of `budget.memory` up to `mib`.
pub fn memory(mib: u32, purpose: &str) -> Value {
    json!({"name": "budget.memory", "scope": {"memoryMiB": mib}, "purpose": {"en": purpose}})
}

/// A declaration of `budget.time` up to `ms`.
pub fn event_time(ms: u32, purpose: &str) -> Value {
    json!({"name": "budget.time", "scope": {"eventMs": ms}, "purpose": {"en": purpose}})
}

/// A declaration of `background.persistent`.
pub fn persistent(purpose: &str) -> Value {
    json!({"name": "background.persistent", "purpose": {"en": purpose}})
}

/// An exposure.
pub fn exposure(kind: &str, name: &str, version: u8, protected: bool, purpose: &str) -> Value {
    json!({"kind": kind, "name": name, "version": version, "protected": protected,
           "purpose": {"en": purpose}})
}

/// A consumption of the local plugin `provider`.
pub fn consumption(provider: &str, kind: &str, name: &str, version: u8, purpose: &str) -> Value {
    json!({"provider": {"publisher": "local", "id": provider}, "kind": kind, "name": name,
           "version": version, "purpose": {"en": purpose}})
}

/// An endpoint key.
pub fn key(kind: EndpointKind, name: &str, version: u8) -> EndpointKey {
    EndpointKey {
        kind,
        name: Name::parse_endpoint(name).unwrap(),
        version: EndpointVersion::new(u64::from(version)).unwrap(),
    }
}

/// A computation scope (`budget.time`).
pub fn time_scope(ms: u32) -> Scope {
    let value = Plain::from_host_value(json!({ "eventMs": ms })).unwrap();
    Scope::parse(ScopeKind::Time, &value).unwrap()
}

/// The `store.get` service, version 1.
pub fn store_get() -> EndpointKey {
    key(EndpointKind::Service, "store.get", 1)
}

/// A memory scope.
pub fn memory_scope(mib: u32) -> Scope {
    let value = Plain::from_host_value(json!({ "memoryMiB": mib })).unwrap();
    Scope::parse(ScopeKind::Memory, &value).unwrap()
}

/// The provider of the usual scenario: it exposes `store.get` (unprotected) and `store.put`
/// (protected), and the event `store.changed`.
pub fn store_manifest() -> Manifest {
    manifest(
        STORE,
        json!([]),
        json!([
            exposure("service", "store.get", 1, false, "Reads a stored note."),
            exposure("command", "store.put", 1, true, "Stores a note."),
            exposure(
                "event",
                "store.changed",
                1,
                false,
                "Tells when a note changes."
            ),
        ]),
        json!([]),
    )
}

/// The consumer of the usual scenario: it consumes the store's three endpoints and declares
/// the three advanced capabilities.
pub fn reader_manifest() -> Manifest {
    manifest(
        READER,
        json!([
            memory(64, "Keeps a day of samples in memory."),
            event_time(4000, "Sorts long lists."),
            persistent("Watches the clock."),
        ]),
        json!([exposure(
            "service",
            "reader.list",
            1,
            false,
            "Lists what it read."
        )]),
        json!([
            consumption(
                STORE,
                "service",
                "store.get",
                1,
                "Reads notes to show them."
            ),
            consumption(STORE, "command", "store.put", 1, "Saves notes."),
            consumption(STORE, "event", "store.changed", 1, "Refreshes its list."),
        ]),
    )
}
