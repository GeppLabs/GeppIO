use alloc::format;
use alloc::string::String;

use super::*;
use crate::endpoint::EndpointKind;
use crate::error::TextProblem;
use crate::id::{Name, Publisher};
use crate::level::EndpointVersion;

const MINIMAL: &str = r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.hello","name":{"en":"Hello"},"pluginVersion":"0.1.0","entry":"main.js","activation":"onDemand","capabilities":[],"exposes":[],"consumes":[]}"#;

/// `MINIMAL` with `field` set to the JSON `value`.
fn with(field: &str, value: &str) -> String {
    let mut text = String::from(MINIMAL);
    text.truncate(text.len() - 1);
    format!("{text},\"{field}\":{value}}}")
}

/// `MINIMAL` at 1.1, with a panel, its capability and its texts.
fn with_a_panel() -> String {
    MINIMAL
        .replace("\"1.0\"", "\"1.1\"")
        .replace(
            r#""capabilities":[]"#,
            r#""capabilities":[{"name":"ui.panel","purpose":{"en":"Lists notes."}}]"#,
        )
        .replace(
            r#""consumes":[]"#,
            r#""consumes":[],"texts":{"en":"texts/en.json"},"contributes":{"panels":[{"name":"notes","title":"notes.title","icon":"list","place":"activity"}]}"#,
        )
}

fn problem(text: &str) -> (String, ManifestProblem) {
    match parse(text.as_bytes()) {
        Err(ApiError::Manifest { path, problem }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

#[test]
fn the_minimal_manifest_reads_and_writes_back() {
    let manifest = parse(MINIMAL.as_bytes()).unwrap();
    assert_eq!(manifest.id().as_str(), "acme.hello");
    assert_eq!(manifest.level(), ApiLevel::new(1, 0));
    assert_eq!(manifest.activation(), Activation::OnDemand);
    assert_eq!(manifest.canonical_json(), MINIMAL);
    // A leading byte-order mark is skipped, once.
    let marked = [&[0xef, 0xbb, 0xbf][..], MINIMAL.as_bytes()].concat();
    assert_eq!(parse(&marked), Ok(manifest.clone()));
    let twice = [
        &[0xef, 0xbb, 0xbf, 0xef, 0xbb, 0xbf][..],
        MINIMAL.as_bytes(),
    ]
    .concat();
    assert!(parse(&twice).is_err());
    // Members in another order are the same manifest.
    let moved = r#"{"consumes":[],"exposes":[],"capabilities":[],"activation":"onDemand","entry":"main.js","pluginVersion":"0.1.0","name":{"en":"Hello"},"id":"acme.hello","api":"1.0","version":1,"kind":"geppio-plugin"}"#;
    assert_eq!(parse(moved.as_bytes()), Ok(manifest));
}

#[test]
fn every_reserved_field_is_refused_at_its_name() {
    for field in RESERVED_FIELDS {
        for value in ["true", "{}", "\"included\"", "null"] {
            assert_eq!(
                problem(&with(field, value)),
                (format!("/{field}"), ManifestProblem::Reserved),
                "{field}: {value}"
            );
        }
    }
    // The distribution level is never the plugin's to claim, at any level: `Never`.
    for field in [
        "level",
        "essential",
        "included",
        "installable",
        "uninstallable",
    ] {
        assert!(NEVER_FIELDS.contains(&field));
        assert!(!RESERVED_FIELDS.contains(&field));
        for value in ["true", "false", "\"included\"", "null", "{}"] {
            assert_eq!(
                problem(&with(field, value)),
                (format!("/{field}"), ManifestProblem::Never),
                "{field}: {value}"
            );
        }
    }
    assert_eq!(NEVER_FIELDS.len(), 5);
    for field in ["internal", "description", "icon", "settings", "apps"] {
        assert!(RESERVED_FIELDS.contains(&field));
        // At the newest level too.
        assert_eq!(
            problem(&with(field, "{}").replace("\"1.0\"", "\"1.1\"")),
            (format!("/{field}"), ManifestProblem::Reserved)
        );
    }
    assert_eq!(RESERVED_FIELDS.len(), 5);
    // Several: the first in the bytes' order of their names, whatever their order in the file.
    let two = with("level", "1").replace("\"api\"", "\"contributes\":{},\"api\"");
    assert_eq!(
        problem(&two),
        ("/contributes".into(), ManifestProblem::Reserved)
    );
    let two = with("texts", "1").replace("\"api\"", "\"included\":true,\"api\"");
    assert_eq!(problem(&two), ("/included".into(), ManifestProblem::Never));
    // A field nobody reserved is unknown to the record.
    assert_eq!(
        problem(&with("homepage", "\"x\"")),
        (String::new(), ManifestProblem::Malformed)
    );
    assert_eq!(
        problem(&with("Level", "1")),
        (String::new(), ManifestProblem::Malformed)
    );
}

/// A manifest of 1.0 answers as a host of 1.0 answers it: reserved, not "in a later minor".
fn is_reserved_at_1_0(field: &str) {
    for value in ["true", "{}", "\"included\"", "null", "7"] {
        assert_eq!(
            problem(&with(field, value)),
            (format!("/{field}"), ManifestProblem::Reserved),
            "{value}"
        );
    }
    // The manifest that is valid at 1.1.
    let whole = with_a_panel().replace("\"1.1\"", "\"1.0\"");
    assert_eq!(
        problem(&whole),
        ("/contributes".into(), ManifestProblem::Reserved)
    );
}

#[test]
fn a_manifest_with_contributes_is_reserved_at_1_0() {
    is_reserved_at_1_0("contributes");
}

#[test]
fn a_manifest_with_texts_is_reserved_at_1_0() {
    is_reserved_at_1_0("texts");
}

#[test]
fn every_field_once_reserved_is_a_field_of_a_later_minor() {
    for field in ONCE_RESERVED {
        assert!(!RESERVED_FIELDS.contains(field), "{field}");
        let since = FIELDS.iter().find(|(name, _)| name == field);
        assert!(since.is_some_and(|(_, since)| *since > 0), "{field}");
    }
}

#[test]
fn an_interface_capability_is_reserved_at_1_0() {
    let declaring = |name: &str, level: &str| {
        let list = format!(r#""capabilities":[{{"name":"{name}","purpose":{{"en":"x"}}}}]"#);
        MINIMAL
            .replace(r#""capabilities":[]"#, &list)
            .replace("\"1.0\"", level)
    };
    for name in ["ui.surface", "ui.widget", "ui.panel", "status.item"] {
        assert_eq!(
            problem(&declaring(name, "\"1.0\"")),
            ("/capabilities/0/name".into(), ManifestProblem::Reserved),
            "{name}"
        );
    }
    // At 1.1 a surface is built in; the others are declared.
    assert_eq!(
        problem(&declaring("ui.surface", "\"1.1\"")),
        ("/capabilities/0/name".into(), ManifestProblem::Implicit)
    );
    for name in ["ui.widget", "ui.panel", "status.item"] {
        assert!(parse(declaring(name, "\"1.1\"").as_bytes()).is_ok());
    }
}

#[test]
fn the_canonical_form_reads_back_to_an_equal_manifest() {
    let all = with_a_panel().replace(
        r#""place":"activity"}"#,
        r#""place":"activity","view":"views/notes.json"}"#,
    );
    // Neither field, one, both, and everything the panel may have.
    let texts = with(
        "texts",
        r#"{"en":"texts/en.json","pt-BR":"texts/pt-br.json"}"#,
    )
    .replace("\"1.0\"", "\"1.1\"");
    for text in [String::from(MINIMAL), texts, with_a_panel(), all] {
        let manifest = parse(text.as_bytes()).unwrap();
        assert_eq!(manifest.canonical_json(), text);
    }
    // What is empty is left out.
    for empty in [
        r#"{}"#,
        r#"{"widgets":[]}"#,
        r#"{"panels":[],"statusItems":[]}"#,
    ] {
        let text = with("contributes", empty).replace("\"1.0\"", "\"1.1\"");
        let manifest = parse(text.as_bytes()).unwrap();
        let canonical = manifest.canonical_json();
        assert_eq!(canonical, MINIMAL.replace("\"1.0\"", "\"1.1\""));
        assert_eq!(parse(canonical.as_bytes()), Ok(manifest));
    }
}

#[test]
fn a_changed_contribution_is_no_item_of_an_update() {
    let old = parse(with_a_panel().as_bytes()).unwrap();
    let new = with_a_panel()
        .replace("\"notes\"", "\"all-notes\"")
        .replace("texts/en.json", "texts/english.json");
    let new = parse(new.as_bytes()).unwrap();
    assert_ne!(old, new);
    let changes = diff(&old, &new);
    let panel = Item::Capability(Capability::Panel);
    assert_eq!(changes.kept, core::slice::from_ref(&panel));
    assert_eq!((changes.added, changes.removed), (Vec::new(), Vec::new()));
    // The capability a contribution needs is one.
    let without = parse(MINIMAL.as_bytes()).unwrap();
    assert_eq!(diff(&without, &new).added, [panel]);
}

#[test]
fn a_name_never_names_the_host_in_any_language() {
    let named = |name: &str| MINIMAL.replace(r#"{"en":"Hello"}"#, name);
    for (name, at) in [
        (r#"{"en":"GeppIO Notes"}"#, "/name/en"),
        (r#"{"en":"Notes for geppio"}"#, "/name/en"),
        (r#"{"en":"Notes","pt-BR":"Notas GeppLabs"}"#, "/name/pt-BR"),
    ] {
        assert_eq!(
            problem(&named(name)),
            (at.into(), ManifestProblem::Reserved),
            "{name}"
        );
    }
    // The display rules come first: a refused character is reported before the name.
    assert_eq!(
        problem(&named("{\"en\":\"GeppIO \u{201c}Notes\u{201d}\"}")),
        (
            "/name/en".into(),
            ManifestProblem::Text(TextProblem::Character)
        )
    );
    // A purpose may name the host: it is attributed to the plugin.
    assert!(parse(named(r#"{"en":"Gepp Notes"}"#).as_bytes()).is_ok());
}

#[test]
fn the_level_is_read_before_the_record() {
    let api = |level: &str| MINIMAL.replace("\"1.0\"", level);
    assert_eq!(
        problem(&api("\"1.4\"")),
        (
            "/api".into(),
            ManifestProblem::ApiTooNew {
                required: 4,
                supported: 1
            }
        )
    );
    // An older host reports a newer minor before an unknown field of that minor.
    assert_eq!(
        problem(&with("later", "1").replace("\"1.0\"", "\"1.4\"")),
        (
            "/api".into(),
            ManifestProblem::ApiTooNew {
                required: 4,
                supported: 1
            }
        )
    );
    assert_eq!(
        problem(&api("\"2.0\"")),
        ("/api".into(), ManifestProblem::UnsupportedVersion)
    );
    assert_eq!(
        problem(&api("\"1.00\"")),
        ("/api".into(), ManifestProblem::Grammar)
    );
    assert_eq!(
        problem(&api("1.0")),
        (String::new(), ManifestProblem::Malformed)
    );
    assert_eq!(
        problem(&api("null")),
        (String::new(), ManifestProblem::Malformed)
    );
    let missing = MINIMAL.replace("\"api\":\"1.0\",", "");
    assert_eq!(
        problem(&missing),
        (String::new(), ManifestProblem::Malformed)
    );
    // A host of a later minor reads it.
    let later = parse_at(api("\"1.3\"").as_bytes(), ApiLevel::new(1, 3)).unwrap();
    assert_eq!(later.level(), ApiLevel::new(1, 3));
    assert_eq!(
        parse_at(api("\"1.4\"").as_bytes(), ApiLevel::new(1, 3)),
        Err(ApiError::Manifest {
            path: Pointer::root().key("api"),
            problem: ManifestProblem::ApiTooNew {
                required: 4,
                supported: 3
            }
        })
    );
}

#[test]
fn a_manifest_answers_for_its_items_and_their_changes() {
    let text = |memory: u64, protected: bool, extra: &str| {
        format!(
            r#"{{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.notes","name":{{"en":"Notes"}},"pluginVersion":"1.0.0","entry":"main.js","activation":"startup","capabilities":[{{"name":"budget.memory","scope":{{"memoryMiB":{memory}}},"purpose":{{"en":"Samples."}}}}{extra}],"exposes":[{{"kind":"service","name":"notes.search","version":1,"protected":{protected},"purpose":{{"en":"Finds notes."}}}}],"consumes":[{{"provider":{{"publisher":"local","id":"acme.tags"}},"kind":"event","name":"tags.changed","version":2,"purpose":{{"en":"Follows tags."}}}}]}}"#
        )
    };
    let old = parse(text(64, true, "").as_bytes()).unwrap();
    assert!(old.declaration(Capability::BudgetMemory).is_some());
    assert!(old.declaration(Capability::BudgetTime).is_none());
    let search = EndpointKey {
        kind: EndpointKind::Service,
        name: Name::parse("notes.search").unwrap(),
        version: EndpointVersion::new(1).unwrap(),
    };
    assert!(old.exposure(&search).is_some_and(|e| e.protected()));
    let tags = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse("acme.tags").unwrap(),
    };
    let changed = EndpointKey {
        kind: EndpointKind::Event,
        name: Name::parse("tags.changed").unwrap(),
        version: EndpointVersion::new(2).unwrap(),
    };
    assert!(old.consumption(&tags, &changed).is_some());
    let other = PluginRef {
        publisher: Publisher::parse(&format!("key:{}", "a".repeat(64))).unwrap(),
        ..tags.clone()
    };
    assert!(old.consumption(&other, &changed).is_none());
    // The same manifest: everything kept.
    let same = diff(&old, &old);
    assert_eq!((same.kept.len(), same.widened.len()), (3, 0));
    // A smaller scope is kept, a larger one widened; an exposure no longer protected widens.
    let narrower = parse(text(48, true, "").as_bytes()).unwrap();
    assert_eq!(diff(&old, &narrower).widened, []);
    let wider = parse(text(96, false, "").as_bytes()).unwrap();
    assert_eq!(
        diff(&old, &wider).widened,
        [
            Item::Capability(Capability::BudgetMemory),
            Item::Exposure(search)
        ]
    );
    let added = parse(
        text(
            64,
            true,
            r#",{"name":"background.persistent","purpose":{"en":"Ticks."}}"#,
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        diff(&old, &added).added,
        [Item::Capability(Capability::BackgroundPersistent)]
    );
    assert_eq!(
        diff(&added, &old).removed,
        [Item::Capability(Capability::BackgroundPersistent)]
    );
    assert_eq!(same.purpose_changed, []);
}

#[test]
fn a_changed_purpose_is_its_own_category() {
    let base = r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.notes","name":{"en":"Notes"},"pluginVersion":"1.0.0","entry":"main.js","activation":"startup","capabilities":[{"name":"budget.memory","scope":{"memoryMiB":64},"purpose":{"en":"Samples."}}],"exposes":[{"kind":"service","name":"notes.search","version":1,"protected":true,"purpose":{"en":"Finds notes."}}],"consumes":[{"provider":{"publisher":"local","id":"acme.tags"},"kind":"event","name":"tags.changed","version":2,"purpose":{"en":"Follows tags."}}]}"#;
    let old = parse(base.as_bytes()).unwrap();
    let capability = Item::Capability(Capability::BudgetMemory);
    let exposure = Item::Exposure(EndpointKey {
        kind: EndpointKind::Service,
        name: Name::parse("notes.search").unwrap(),
        version: EndpointVersion::new(1).unwrap(),
    });
    let consumption = Item::Consumption(
        PluginRef {
            publisher: Publisher::Local,
            id: PluginId::parse("acme.tags").unwrap(),
        },
        EndpointKey {
            kind: EndpointKind::Event,
            name: Name::parse("tags.changed").unwrap(),
            version: EndpointVersion::new(2).unwrap(),
        },
    );
    for (from, to, item) in [
        ("\"Samples.\"", "\"Uploads samples.\"", &capability),
        ("\"Finds notes.\"", "\"Reads all notes.\"", &exposure),
        (
            "\"Follows tags.\"",
            "\"Follows tags.\",\"pt-BR\":\"Segue tags.\"",
            &consumption,
        ),
    ] {
        let new = parse(base.replace(from, to).as_bytes()).unwrap();
        let changes = diff(&old, &new);
        // Its own category, besides kept: no policy is decided here.
        assert_eq!(changes.purpose_changed, core::slice::from_ref(item), "{to}");
        assert!(changes.kept.contains(item), "{to}");
        assert_eq!(changes.widened, [], "{to}");
        assert_eq!(
            diff(&new, &old).purpose_changed,
            core::slice::from_ref(item),
            "{to}"
        );
    }
    // A purpose and a scope changed together: both reported.
    let both = base
        .replace("\"Samples.\"", "\"More.\"")
        .replace("64", "96");
    let changes = diff(&old, &parse(both.as_bytes()).unwrap());
    assert_eq!(changes.purpose_changed, core::slice::from_ref(&capability));
    assert_eq!(changes.widened, [capability]);
}

#[test]
fn a_changed_purpose_names_exactly_its_item() {
    // Two items of each kind; one purpose of each changes: only those are named, so the broker
    // can ask again for each alone while the others keep their grants.
    let base = r#"{"kind":"geppio-plugin","version":1,"api":"1.0","id":"acme.notes","name":{"en":"Notes"},"pluginVersion":"1.0.0","entry":"main.js","activation":"startup","capabilities":[{"name":"budget.memory","scope":{"memoryMiB":64},"purpose":{"en":"Samples."}},{"name":"budget.time","scope":{"eventMs":3000},"purpose":{"en":"Sorts."}}],"exposes":[{"kind":"service","name":"notes.search","version":1,"protected":true,"purpose":{"en":"Finds notes."}},{"kind":"service","name":"notes.search","version":2,"protected":true,"purpose":{"en":"Finds notes, faster."}}],"consumes":[{"provider":{"publisher":"local","id":"acme.tags"},"kind":"event","name":"tags.changed","version":2,"purpose":{"en":"Follows tags."}},{"provider":{"publisher":"local","id":"acme.tags"},"kind":"service","name":"tags.list","version":2,"purpose":{"en":"Lists tags."}}]}"#;
    let old = parse(base.as_bytes()).unwrap();
    let new = base
        .replace("\"Sorts.\"", "\"Sorts everything.\"")
        .replace("\"Finds notes, faster.\"", "\"Finds and reads notes.\"")
        .replace("\"Lists tags.\"", "\"Lists and renames tags.\"");
    let new = parse(new.as_bytes()).unwrap();
    let key = |kind, name: &str, version| EndpointKey {
        kind,
        name: Name::parse(name).unwrap(),
        version: EndpointVersion::new(version).unwrap(),
    };
    let tags = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse("acme.tags").unwrap(),
    };
    let changed = [
        Item::Capability(Capability::BudgetTime),
        Item::Exposure(key(EndpointKind::Service, "notes.search", 2)),
        Item::Consumption(tags.clone(), key(EndpointKind::Service, "tags.list", 2)),
    ];
    let changes = diff(&old, &new);
    assert_eq!(changes.purpose_changed, changed);
    assert_eq!(changes.kept.len(), 6);
    assert_eq!(changes.widened, []);
    // The new purpose of each, as the broker reads it to ask again.
    assert_eq!(
        new.declaration(Capability::BudgetTime)
            .map(|d| d.purpose().en()),
        Some("Sorts everything.")
    );
    assert_eq!(
        new.exposure(&key(EndpointKind::Service, "notes.search", 2))
            .map(|e| e.purpose().en()),
        Some("Finds and reads notes.")
    );
    assert_eq!(
        new.consumption(&tags, &key(EndpointKind::Service, "tags.list", 2))
            .map(|c| c.purpose().en()),
        Some("Lists and renames tags.")
    );
}
