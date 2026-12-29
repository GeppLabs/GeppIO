use super::super::plugins::*;
use super::super::{Inputs, check};
use super::messages;
use crate::metadata::Metadata;

const FILE: &str = "src/geppio/src/plugins_ui.rs";

/// What a violation at `line` doing `what` says.
fn said(line: usize, what: &str) -> String {
    format!(
        "{FILE}: line {line}: the application {what} outside `plugins_start.rs`, the one place \
         that starts plugins and decides what they may be given (docs/architecture/crates.md)"
    )
}

#[test]
fn the_application_starts_plugins_in_one_place() {
    let allowed = [
        "use geppio_app_core::plugins::{Over, Plugins, Report};",
        "use geppio_app_core::{Changes, plugins::Installed};",
        "use geppio_plugin_host::StoreError;",
        "pub enum Start { Docked } fn at() -> Start { Start::Docked }",
        "// geppio_plugin_engine, Policy, geppio_app_core::plugins::Start",
        r#"let s = "Policy::open()";"#,
        "let policy = 1; let plugins = report.plugins;",
    ]
    .join("\n");
    assert!(
        check_plugins(FILE, &allowed).is_empty(),
        "{:#?}",
        check_plugins(FILE, &allowed)
    );
    let source = [
        "use geppio_plugin_engine::Engine;",
        "use geppio_plugin_engine as e;",
        "let p = geppio_plugin_host::authority::Policy::open();",
        "use geppio_plugin_host::authority::{Policy as P, Trust};",
        "use geppio_app_core::plugins::Start;",
        "let s = geppio_app_core::plugins::Start { shown };",
        "use geppio_app_core::{Changes, plugins::{Over, Start as S}};",
        "use geppio_app_core::plugins;",
        "use geppio_app_core::plugins::*;",
        "use geppio_app_core::plugins::{self, Over};",
        "use geppio_app_core::*; use geppio_app_core::{self};",
        "use geppio_app_core as parts;",
    ]
    .join("\n");
    let expected: Vec<String> = [
        (1, "names `geppio_plugin_engine`"),
        (2, "names `geppio_plugin_engine`"),
        (3, "names `Policy`"),
        (4, "names `Policy`"),
        (5, "names `geppio_app_core::plugins::Start`"),
        (6, "names `geppio_app_core::plugins::Start`"),
        (7, "names `geppio_app_core::plugins::Start`"),
        (8, "names `geppio_app_core::plugins`"),
        (9, "names `geppio_app_core::plugins::*`"),
        (10, "names `geppio_app_core::plugins::self`"),
        (11, "names `geppio_app_core::*`"),
        (11, "names `geppio_app_core::self`"),
        (12, "renames `geppio_app_core`"),
    ]
    .iter()
    .map(|(line, what)| said(*line, what))
    .collect();
    assert_eq!(messages(&check_plugins(FILE, &source)), expected);
    // The place itself, the tests and the other crates.
    for free in [
        "src/geppio/src/plugins_start.rs",
        "src/geppio/src/plugins_start/tests/measure.rs",
        "src/geppio/src/plugins_ui/tests.rs",
        "src/geppio/src/crash/stack_tests.rs",
        "src/geppio-app-core/src/plugins/mod.rs",
    ] {
        assert!(check_plugins(free, &source).is_empty(), "{free}");
    }
}

/// Split into files, the one place would do in each of them what no other file may, by none of the
/// names above.
#[test]
fn only_tests_are_beside_the_place_that_starts_plugins() {
    let part =
        "use super::*; pub(crate) fn load() -> Result<Engine, EngineError> { Engine::load() }";
    for file in ["engine.rs", "parts/mod.rs"] {
        let path = format!("src/geppio/src/plugins_start/{file}");
        let expected = format!(
            "{path}: only tests belong beside `plugins_start.rs`, the one place that starts \
             plugins and decides what they may be given: a part of it would do both unseen \
             (docs/architecture/crates.md)"
        );
        assert_eq!(messages(&check_plugins(&path, part)), [expected]);
    }
}

/// `check policy` holds it over the sources it reads.
#[test]
fn check_policy_finds_a_second_place_that_starts_plugins() {
    let source = "use geppio_plugin_engine::Engine;".to_owned();
    let inputs = Inputs {
        metadata: &Metadata::default(),
        root_manifest: None,
        member_manifests: &[],
        engine_manifests: &[],
        lockfiles: &[],
        entries: &[],
        library_entries: &[],
        rust_sources: &[(FILE.to_owned(), source)],
        test_manifests: &[],
    };
    let found = messages(&check(&inputs));
    assert!(found.contains(&said(1, "names `geppio_plugin_engine`")));
}
