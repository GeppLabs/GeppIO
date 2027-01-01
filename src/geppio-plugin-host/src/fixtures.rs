//! Manifests, installations and scopes for the tests: a manifest is written as JSON and read
//! by the contract's own reader, so every test works on manifests a plugin could ship.

use geppio_format::Plain;
use geppio_plugin_api::scope::ScopeKind;
use geppio_plugin_api::{
    ApiLevel, EndpointKey, EndpointKind, EndpointVersion, Fingerprint, Manifest, Name, Pinned,
    PluginId, PluginRef, ProgramName, Publisher, Scope, Texts, Tree, manifest,
};
use serde_json::{Value, json};

use crate::grant::{Found, FoundFile, Part, Shape, Signer};
use crate::identity::{Installation, InstallationId};

/// The consumer of the usual scenario.
pub const READER: &str = "acme.reader";
/// The provider of the usual scenario.
pub const STORE: &str = "acme.store";
/// A third plugin.
pub const OTHER: &str = "acme.other";
/// The plugin that GeppIO publishes, to these tests.
pub const OWN: &str = "gepplabs.agents";
/// The table that has it.
pub const TABLE: Pinned = Pinned::testing(&[OWN]);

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

/// An installation of [`OWN`], its id made of the byte `n`.
pub fn official(n: u8) -> Installation {
    let plugin = TABLE.plugin(OWN).unwrap();
    Installation::new(plugin, InstallationId::from_bytes([n; 16]))
}

/// The manifest of [`OWN`], which asks for these programs, or for none.
pub fn asking(programs: &[Value]) -> Manifest {
    let capabilities = if programs.is_empty() {
        json!([])
    } else {
        json!([{"name": "programs.run", "scope": {"programs": programs},
                "purpose": {"en": "Talks to agents."}}])
    };
    let text = json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": OWN,
        "name": {"en": "Agents"}, "pluginVersion": "1.0.0", "entry": "main.js",
        "activation": "onDemand", "capabilities": capabilities, "exposes": [], "consumes": [],
    });
    manifest::parse_pinned(text.to_string().as_bytes(), TABLE).unwrap()
}

/// The program `name` as a manifest asks for it, with a variable of its own.
pub fn program(name: &str) -> Value {
    json!({"name": name, "purpose": {"en": "Answers you."}, "set": [["TOOL_MODE", "quiet"]]})
}

/// The name of a program.
pub fn program_name(name: &str) -> ProgramName {
    ProgramName::parse(name).unwrap()
}

/// A file that takes part in a start, signed.
pub fn found_file(part: Part, path: &str) -> FoundFile {
    let hash = |byte: &str| Fingerprint::parse(&byte.repeat(32)).unwrap();
    FoundFile {
        part,
        path: path.to_owned(),
        identity: "7:11:133000000000000000".to_owned(),
        size: 2_048,
        changed: 133_000_000_000_000_001,
        sha256: hash("ab"),
        signer: Some(Signer {
            name: "Acme, Inc.".to_owned(),
            subject: hash("cd"),
        }),
    }
}

/// What was found for the program `name`: its own file.
pub fn found(name: &str) -> Found {
    let path = format!(r"C:\Tools\{name}.exe");
    let files = vec![found_file(Part::Program, &path)];
    Found::new(path, Shape::File, files).unwrap()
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

/// The manifest of `id` at 1.1 with these widgets, these panels and the status item `status`,
/// which shows the value `agents.state`, whose texts are [`texts`]'s, and with these exposures and
/// consumptions.
pub fn drawing(
    id: &str,
    surfaces: (&[&str], &[&str]),
    exposes: Value,
    consumes: Value,
) -> Manifest {
    drawing_with(id, surfaces, "status", (exposes, consumes))
}

/// As [`drawing`], the status item named `item`.
pub fn drawing_with(
    id: &str,
    (widgets, panels): (&[&str], &[&str]),
    item: &str,
    (exposes, consumes): (Value, Value),
) -> Manifest {
    let widgets = widgets.iter().map(|name| {
        json!({
            "name": name, "title": "agents.title", "category": "development",
            "sizes": {
                "min": {"width": 320, "height": 240},
                "default": {"width": 480, "height": 640},
            },
            "regions": ["main"],
        })
    });
    let panels = panels.iter().map(
        |name| json!({"name": name, "title": "agents.title", "icon": "list", "place": "activity"}),
    );
    let text = json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": id,
        "name": {"en": "Sample"}, "pluginVersion": "1.0.0", "entry": "main.js",
        "activation": "onDemand",
        "capabilities": [
            declaration("ui.widget", "Shows a conversation."),
            declaration("ui.panel", "Lists the conversations."),
            declaration("status.item", "Tells what is running."),
        ],
        "exposes": exposes, "consumes": consumes, "texts": {"en": "texts/en.json"},
        "contributes": {
            "widgets": widgets.collect::<Vec<_>>(),
            "panels": panels.collect::<Vec<_>>(),
            "statusItems": [{
                "name": item, "title": "agents.title", "icon": "bell", "bind": "agents.state",
            }],
        },
    })
    .to_string();
    manifest::parse(text.as_bytes()).unwrap()
}

/// The text tables of [`drawing`]'s plugins.
pub fn texts() -> Texts {
    let en = json!({
        "kind": "geppio-plugin-texts", "version": 1,
        "texts": {"agents.title": "Agents", "agents.send": "Send"},
    });
    Texts::parse(en.to_string().as_bytes(), None).unwrap()
}

/// The tree whose root is `view`, at this build's level.
pub fn tree(view: Value) -> Tree {
    let file = json!({"kind": "geppio-plugin-view", "version": 1, "view": view});
    Tree::parse_file(file.to_string().as_bytes(), ApiLevel::CURRENT).unwrap()
}

/// What the tests draw: `note`, the text field `draft` of the revision `revision`, the button
/// `send`, off while the value `agents.busy` is on, and the list `chats` whose row `c1` has the
/// button `pin`.
pub fn board(note: &str, revision: u64) -> Value {
    let label = json!({"text": "agents.send"});
    json!({"kind": "column", "children": [
        {"kind": "text", "text": {"data": note}},
        {"kind": "textField", "key": "draft", "label": label, "revision": revision},
        {"kind": "button", "key": "send", "label": label, "disabled": {"bind": "agents.busy"}},
        {"kind": "list", "key": "chats", "label": label, "children": [
            {"kind": "listItem", "key": "c1", "name": {"data": "One"}, "children": [
                {"kind": "button", "key": "pin", "label": label},
            ]},
        ]},
    ]})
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
