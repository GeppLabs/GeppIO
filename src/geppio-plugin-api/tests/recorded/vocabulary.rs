//! The vocabulary (`cases/vocabulary.json`, each case named by the word it asks about): what
//! each capability name is (known, reserved, never or unknown) with a known one's tier, scope,
//! minor and texts, and what a manifest of 1.0 and one of 1.1 answer to a declaration of it; what
//! each method name is, a known one with its authority and params; what each event name of the
//! interface is, a known one with its members and the nodes that give it; which member names of
//! the interface are kept; what a manifest of 1.1 answers to each kept member and to each word of
//! a contribution, and a tree of 1.1 to each kind, each word and each kept name; what each
//! top-level manifest field is (known, never, reserved or unknown). No name of the contract is
//! without its case.

use std::collections::BTreeSet;

use geppio_plugin_api::capability::{self, Lookup, lookup};
use geppio_plugin_api::contribute::{self, Category, Place, Region};
use geppio_plugin_api::icon::{Icon, RESERVED_ICONS};
use geppio_plugin_api::manifest::{FIELDS, NEVER_FIELDS, RESERVED_FIELDS};
use geppio_plugin_api::protocol::{
    Authority, METHODS, Method, RESERVED_EVENTS, RESERVED_MEMBERS, RESERVED_METHODS, UI_EVENTS,
    UiEventKind, UiShape,
};
use geppio_plugin_api::view::kind::{
    self, Align, ButtonVariant, ColorToken, Justify, Kind, TextVariant,
};
use geppio_plugin_api::{ApiError, ApiLevel, Capability, ScopeKind, Tree, manifest};
use serde_json::json;

use crate::common::{Cases, Json, Results, api_error};

fn scope_name(kind: ScopeKind) -> &'static str {
    match kind {
        ScopeKind::None => "none",
        ScopeKind::Memory => "memory",
        ScopeKind::Time => "time",
        ScopeKind::Storage => "storage",
        ScopeKind::Origins => "origins",
        ScopeKind::Prefixes => "prefixes",
        ScopeKind::Access => "access",
        ScopeKind::Programs => "programs",
    }
}

fn shape_name(shape: UiShape) -> &'static str {
    match shape {
        UiShape::Key => "key",
        UiShape::Text => "text",
        UiShape::Flag => "flag",
        UiShape::Value => "value",
    }
}

/// What an event name of the interface is.
fn event(name: &str) -> Json {
    let Some(kind) = UiEventKind::parse(name) else {
        let reserved = RESERVED_EVENTS.contains(&name);
        return json!(if reserved { "reserved" } else { "unknown" });
    };
    let spec = kind.spec();
    let from: Vec<&str> = spec.from.iter().map(|kind| kind.word()).collect();
    let members: Vec<Json> = spec
        .members
        .iter()
        .map(|m| {
            let shape = shape_name(m.shape);
            json!({ "name": m.name, "required": m.required, "shape": shape, "since": m.since })
        })
        .collect();
    json!({
        "since": spec.since, "members": members, "from": from,
        "byPerson": spec.by_person, "latest": spec.latest,
    })
}

/// A manifest of 1.1 with one contribution of each kind and what `name` names in it: a member
/// of `contributes`, a member of a contribution, or a word of one (`panels.icon.chat`).
fn contributed(name: &str) -> String {
    let size = json!({ "width": 320, "height": 240 });
    let mut contributes = json!({
        "widgets": [{
            "name": "notes", "title": "notes.title", "category": "notes",
            "sizes": { "min": size, "default": size }, "regions": ["main"],
        }],
        "panels": [{ "name": "list", "title": "list.title", "icon": "list", "place": "activity" }],
        "statusItems": [{ "name": "count", "title": "count.title", "icon": "bell" }],
    });
    let parts: Vec<&str> = name.split('.').collect();
    let (object, member, value) = match parts[..] {
        ["contributes", member] => (&mut contributes, member, json!(true)),
        [list, member] => (&mut contributes[list][0], member, json!(true)),
        [list, "regions", word] => (&mut contributes[list][0], "regions", json!([word])),
        [list, member, word] => (&mut contributes[list][0], member, json!(word)),
        _ => panic!("a member or a word of a contribution: {name}"),
    };
    object[member] = value;
    let declared = ["ui.widget", "ui.panel", "status.item"]
        .map(|name| json!({ "name": name, "purpose": { "en": "Shows notes." } }));
    json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": "acme.notes",
        "name": { "en": "Notes" }, "pluginVersion": "1.0.0", "entry": "main.js",
        "activation": "onDemand", "capabilities": declared, "exposes": [], "consumes": [],
        "texts": { "en": "texts/en.json" }, "contributes": contributes,
    })
    .to_string()
}

/// What a manifest of 1.0 and one of 1.1 answer when `name` is the one capability they declare.
fn declared(name: &str) -> Json {
    let mut declaration = json!({ "name": name, "purpose": { "en": "Does its work." } });
    match name {
        "budget.memory" => declaration["scope"] = json!({ "memoryMiB": 64 }),
        "budget.time" => declaration["scope"] = json!({ "eventMs": 5_000 }),
        _ => {}
    }
    let answer = |api: &str| {
        let text = json!({
            "kind": "geppio-plugin", "version": 1, "api": api, "id": "acme.notes",
            "name": { "en": "Notes" }, "pluginVersion": "1.0.0", "entry": "main.js",
            "activation": "onDemand", "capabilities": [declaration], "exposes": [],
            "consumes": [],
        });
        match manifest::parse(text.to_string().as_bytes()) {
            Ok(_) => "read",
            Err(ApiError::Manifest { path, problem }) => {
                assert_eq!(path.as_str(), "/capabilities/0/name", "{name}");
                problem.name()
            }
            Err(other) => panic!("{name}: {other:?}"),
        }
    };
    json!({ "1.0": answer("1.0"), "1.1": answer("1.1") })
}

#[test]
fn vocabulary_cases_match() {
    let cases = Cases::load("vocabulary");
    let mut results = Results::new("vocabulary");
    for (id, case) in cases.section("capabilities") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let result = match lookup(name) {
            Lookup::Known(c) => json!({
                "lookup": "known",
                "tier": c.tier().number(),
                "implicit": c.implicit(),
                "scope": scope_name(c.scope_kind()),
                "since": c.since(),
                "display": c.display_message(),
                "grant": c.grant_message(),
            }),
            Lookup::Reserved => json!({ "lookup": "reserved" }),
            Lookup::Never => json!({ "lookup": "never" }),
            Lookup::Unknown => json!({ "lookup": "unknown" }),
        };
        results.record("capabilities", &id, result);
    }
    for (id, case) in cases.section("declared") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        results.record("declared", &id, declared(name));
    }
    for (id, case) in cases.section("methods") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let result = match Method::lookup(name, ApiLevel::CURRENT) {
            Some(method) => {
                let spec = method.spec();
                let authority = match spec.authority {
                    Authority::Capability(c) => json!({ "capability": c.name() }),
                    Authority::Edge => json!("edge"),
                    Authority::OwnExposure => json!("ownExposure"),
                };
                let params: Vec<Json> = spec
                    .params
                    .iter()
                    .map(|p| json!({ "name": p.name, "required": p.required, "since": p.since }))
                    .collect();
                json!({ "authority": authority, "since": spec.since, "params": params })
            }
            None if RESERVED_METHODS.contains(&name) => json!("reserved"),
            None => json!("unknown"),
        };
        results.record("methods", &id, result);
    }
    for (id, case) in cases.section("events") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        results.record("events", &id, event(name));
    }
    for (id, case) in cases.section("members") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let reserved = RESERVED_MEMBERS.contains(&name);
        let result = json!(if reserved { "reserved" } else { "unknown" });
        results.record("members", &id, result);
    }
    for (id, case) in cases.section("contributed") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let result = match manifest::parse(contributed(name).as_bytes()) {
            Ok(_) => json!("read"),
            Err(error) => api_error(&error),
        };
        results.record("contributed", &id, result);
    }
    for (id, case) in cases.section("drawn") {
        let file = json!({ "kind": "geppio-plugin-view", "version": 1, "view": case["view"] });
        let result = match Tree::parse_file(file.to_string().as_bytes(), ApiLevel::new(1, 1)) {
            Ok(tree) => serde_json::from_str(&tree.canonical_json()).unwrap(),
            Err(error) => api_error(&error),
        };
        results.record("drawn", &id, result);
    }
    for (id, case) in cases.section("fields") {
        let name = case["name"].as_str().unwrap_or_else(|| panic!("{id}"));
        let result = match FIELDS.iter().find(|(field, _)| *field == name) {
            Some((_, since)) => json!({ "field": "known", "since": since }),
            None if NEVER_FIELDS.contains(&name) => json!({ "field": "never" }),
            None if RESERVED_FIELDS.contains(&name) => json!({ "field": "reserved" }),
            None => json!({ "field": "unknown" }),
        };
        results.record("fields", &id, result);
    }
    results.finish();
}

/// Each of `names`, after `prefix`, is asked about in `section`.
fn each_is_asked<'a>(section: &str, prefix: &str, names: impl IntoIterator<Item = &'a str>) {
    let cases = Cases::load("vocabulary");
    let asked: BTreeSet<String> = cases
        .section(section)
        .iter()
        .filter_map(|(id, _)| id.as_str().map(str::to_owned))
        .collect();
    let mut names = names.into_iter().peekable();
    assert!(
        names.peek().is_some(),
        "{section}: no name after {prefix:?}"
    );
    for name in names {
        let id = format!("{prefix}{name}");
        assert!(asked.contains(&id), "{section}: nothing asks about {id}");
    }
}

/// So a name or a word never comes, or stops being kept, without a recorded answer to read.
#[test]
fn every_name_and_word_of_the_contract_is_asked_about() {
    for section in ["capabilities", "declared"] {
        each_is_asked(section, "", Capability::ALL.iter().map(|c| c.name()));
        each_is_asked(section, "", capability::RESERVED.iter().copied());
        each_is_asked(section, "", capability::NEVER.iter().copied());
    }
    each_is_asked("methods", "", METHODS.iter().map(|spec| spec.name));
    each_is_asked("methods", "", RESERVED_METHODS.iter().copied());
    each_is_asked("events", "", UI_EVENTS.iter().map(|spec| spec.name));
    each_is_asked("events", "", RESERVED_EVENTS.iter().copied());
    each_is_asked("members", "", RESERVED_MEMBERS.iter().copied());
    each_is_asked("fields", "", FIELDS.iter().map(|(name, _)| *name));
    each_is_asked("fields", "", NEVER_FIELDS.iter().copied());
    each_is_asked("fields", "", RESERVED_FIELDS.iter().copied());
    for (prefix, names) in [
        ("contributes.", contribute::RESERVED_MEMBERS),
        ("widgets.", contribute::RESERVED_IN_WIDGET),
        ("panels.", contribute::RESERVED_IN_PANEL),
        ("statusItems.", contribute::RESERVED_IN_STATUS_ITEM),
        ("panels.place.", contribute::RESERVED_PLACES),
        ("panels.icon.", RESERVED_ICONS),
    ] {
        each_is_asked("contributed", prefix, names.iter().copied());
    }
    for (prefix, names) in [
        ("kind.", Kind::WORDS),
        ("kind.", kind::RESERVED_KINDS),
        ("field.", kind::RESERVED_FIELDS),
        ("text.", kind::RESERVED_IN_TEXT),
        ("column.align.", Align::WORDS),
        ("column.justify.", Justify::WORDS),
        ("text.variant.", TextVariant::WORDS),
        ("text.color.", ColorToken::WORDS),
        ("button.variant.", ButtonVariant::WORDS),
    ] {
        each_is_asked("drawn", prefix, names.iter().copied());
    }
    let words = |prefix: &str, names: Vec<&str>| each_is_asked("contributed", prefix, names);
    words("panels.icon.", Icon::ALL.iter().map(|w| w.name()).collect());
    words(
        "panels.place.",
        Place::ALL.iter().map(|w| w.name()).collect(),
    );
    words(
        "widgets.category.",
        Category::ALL.iter().map(|w| w.name()).collect(),
    );
    words(
        "widgets.regions.",
        Region::ALL.iter().map(|w| w.name()).collect(),
    );
}
