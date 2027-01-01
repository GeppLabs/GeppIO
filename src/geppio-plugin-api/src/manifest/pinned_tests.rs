//! What only a plugin of GeppIO's own table may write: its id, GeppIO in its name, and the
//! programs it asks for.

use alloc::format;
use alloc::string::String;

use super::*;

const TABLE: Pinned = Pinned::testing(&["gepplabs.agents"]);

/// The manifest of `id`, named `name`, at `level`, with the programs `programs` (JSON objects).
fn text(id: &str, name: &str, level: &str, programs: &str) -> String {
    format!(
        r#"{{"kind":"geppio-plugin","version":1,"api":"{level}","id":"{id}","name":{{"en":"{name}"}},"pluginVersion":"1.0.0","entry":"main.js","activation":"onDemand","capabilities":[{{"name":"programs.run","scope":{{"programs":[{programs}]}},"purpose":{{"en":"Talks to agents."}}}}],"exposes":[],"consumes":[]}}"#
    )
}

const TOOL: &str = r#"{"name":"tool","purpose":{"en":"Answers you."},"set":[["A","1"]]}"#;
const OTHER: &str = r#"{"name":"other","purpose":{"en":"Counts lines."}}"#;

fn problem(read: Result<Manifest, ApiError>) -> (String, ManifestProblem) {
    match read {
        Err(ApiError::Manifest { path, problem }) => (path.as_str().into(), problem),
        other => panic!("expected a problem, got {other:?}"),
    }
}

fn program(name: &str) -> Item {
    Item::Program(ProgramName::parse(name).unwrap())
}

#[test]
fn a_plugin_of_the_table_may_ask_for_programs() {
    let written = text("gepplabs.agents", "GeppIO Agents", "1.1", TOOL);
    let manifest = parse_pinned(written.as_bytes(), TABLE).unwrap();
    assert_eq!(manifest.id().as_str(), "gepplabs.agents");
    assert_eq!(manifest.canonical_json(), written);
    let tool = ProgramName::parse("tool").unwrap();
    let asked = manifest.program(&tool).unwrap();
    assert_eq!(
        (asked.name(), asked.purpose().en()),
        (&tool, "Answers you.")
    );
    assert_eq!(manifest.programs().len(), 1);
    assert!(
        manifest
            .program(&ProgramName::parse("other").unwrap())
            .is_none()
    );
}

/// Whatever it says of itself, and whatever the level it writes: a plugin that is not of the
/// table is told that each of the three is kept.
#[test]
fn every_other_plugin_is_refused_each_of_the_three() {
    let reserved = |at: &str| (String::from(at), ManifestProblem::Reserved);
    let own_id = text("gepplabs.agents", "Agents", "1.1", TOOL);
    assert_eq!(problem(parse(own_id.as_bytes())), reserved("/id"));
    let own_name = text("acme.agents", "GeppIO Agents", "1.1", TOOL);
    assert_eq!(problem(parse(own_name.as_bytes())), reserved("/name/en"));
    for level in ["1.0", "1.1"] {
        let asks = text("acme.agents", "Agents", level, TOOL);
        let expected = reserved("/capabilities/0/name");
        assert_eq!(problem(parse(asks.as_bytes())), expected, "{level}");
    }
    // Nor does it help to be read as one of them: the table does not have it.
    for id in ["acme.agents", "gepplabs.other", "geppio.agents"] {
        let other = text(id, "Agents", "1.1", TOOL);
        let read = parse_pinned(other.as_bytes(), TABLE);
        assert_eq!(problem(read), reserved("/id"), "{id}");
    }
    let shipped = parse_pinned(own_id.as_bytes(), Pinned::GEPPIO);
    assert_eq!(problem(shipped), reserved("/id"));
}

#[test]
fn a_plugin_of_the_table_keeps_every_other_rule() {
    let early = text("gepplabs.agents", "Agents", "1.0", TOOL);
    let since = ManifestProblem::NotInApi { since: 1 };
    let expected = (String::from("/capabilities/0/name"), since);
    assert_eq!(problem(parse_pinned(early.as_bytes(), TABLE)), expected);
    let never =
        text("gepplabs.agents", "Agents", "1.1", TOOL).replace("programs.run", "process.run");
    let expected = (String::from("/capabilities/0/name"), ManifestProblem::Never);
    assert_eq!(problem(parse_pinned(never.as_bytes(), TABLE)), expected);
    let refused = TOOL.replace("\"A\"", "\"PATH\"");
    let refused = text("gepplabs.agents", "Agents", "1.1", &refused);
    let at = String::from("/capabilities/0/scope/programs/0/set/0/0");
    let read = parse_pinned(refused.as_bytes(), TABLE);
    assert_eq!(problem(read), (at, ManifestProblem::Reserved));
}

/// Each program is an item of its own: one that is new or gone leaves the others and the
/// capability as they were, and one that changed in anything the person saw says so.
#[test]
fn an_update_compares_program_by_program() {
    let read = |programs: &str| {
        let text = text("gepplabs.agents", "Agents", "1.1", programs);
        parse_pinned(text.as_bytes(), TABLE).unwrap()
    };
    let capability = Item::Capability(Capability::ProgramsRun);
    let old = read(TOOL);
    let both = read(&format!("{TOOL},{OTHER}"));
    let more = diff(&old, &both);
    assert_eq!(more.kept, [capability.clone(), program("tool")]);
    assert_eq!(more.added, [program("other")]);
    assert_eq!(
        (more.widened, more.purpose_changed),
        (Vec::new(), Vec::new())
    );
    let fewer = diff(&both, &old);
    assert_eq!(fewer.kept, [capability.clone(), program("tool")]);
    assert_eq!(fewer.removed, [program("other")]);
    for (from, to) in [
        ("Answers you.", "Answers everybody."),
        (r#"["A","1"]"#, r#"["A","2"]"#),
        (r#""set":[["A","1"]]"#, r#""unset":["A"]"#),
    ] {
        let changed = diff(&old, &read(&TOOL.replace(from, to)));
        assert_eq!(changed.purpose_changed, [program("tool")], "{to}");
        assert_eq!(changed.kept, [capability.clone(), program("tool")], "{to}");
        assert_eq!((changed.widened, changed.added), (Vec::new(), Vec::new()));
    }
}
