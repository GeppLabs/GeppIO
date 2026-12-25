use super::super::directions::*;
use super::{beside, messages, metadata};
use crate::metadata::Metadata;

/// The workspace as documented: every member declares exactly what the table allows.
fn documented() -> Vec<(&'static str, &'static [&'static str])> {
    DIRECTIONS.to_vec()
}

/// `metadata` with the dependencies of the `STD_AT_RUN_TIME` members declared for the build.
fn as_built(mut metadata: Metadata) -> Metadata {
    for package in &mut metadata.packages {
        if STD_AT_RUN_TIME.contains(&package.name.as_str()) {
            package.runtime.clear();
        }
    }
    metadata
}

#[test]
fn the_documented_directions_pass() {
    let packages = documented();
    let members: Vec<&str> = packages.iter().map(|(name, _)| *name).collect();
    let metadata = as_built(metadata(&packages, &members, &[]));
    assert!(check_declared(&metadata).is_empty());
}

#[test]
fn a_std_only_member_links_nothing_at_run_time() {
    let packages: [(&str, &[&str]); 1] = [("geppio-i18n", &["serde_json"])];
    let built = as_built(metadata(&packages, &["geppio-i18n"], &[]));
    assert!(check_declared(&built).is_empty());
    let linked = metadata(&packages, &["geppio-i18n"], &[]);
    assert_eq!(
        messages(&check_declared(&linked)),
        vec![
            "src/geppio-i18n/Cargo.toml: `geppio-i18n` links only `std` at run time; \
             `serde_json` may be a build or dev dependency only (docs/architecture/crates.md)"
        ]
    );
}

#[test]
fn a_member_may_depend_on_itself_to_turn_on_its_features_for_tests() {
    let packages: [(&str, &[&str]); 1] = [("geppio-core", &["geppio-core", "regex"])];
    let metadata = metadata(&packages, &["geppio-core"], &[]);
    assert!(check_declared(&metadata).is_empty());
}

#[test]
fn a_member_missing_from_the_table_fails() {
    let metadata = metadata(&[("geppio-extra", &[])], &["geppio-extra"], &[]);
    assert_eq!(
        messages(&check_declared(&metadata)),
        vec![
            "src/geppio-extra/Cargo.toml: workspace member `geppio-extra` is not in the crate \
             direction table (docs/architecture/crates.md)"
        ]
    );
}

/// What the parts of the interface share depends on what its row names, and never on the application.
#[test]
fn the_shared_crate_depends_only_on_what_its_row_names() {
    for other in ["geppio", "geppio-plugin-engine"] {
        let metadata = metadata(
            &[("geppio-app-core", &["gpui", other])],
            &["geppio-app-core"],
            &[],
        );
        let found = messages(&check_declared(&metadata));
        assert_eq!(found.len(), 1, "{other}: {found:#?}");
        assert!(found[0].contains(&format!("`{other}`")), "{found:#?}");
    }
}

/// The libraries come from GeppUI beside the repository: their declared dependencies are
/// checked like a member's, under their own manifests' paths.
#[test]
fn a_dependency_the_table_does_not_allow_fails() {
    let metadata = beside(
        metadata(
            &[
                ("geppui", &["gpui", "serde"]),
                ("geppio-core", &["gpui"]),
                ("geppui-board", &["regex"]),
                ("serde", &["geppui"]),
            ],
            &["geppio-core"],
            &[],
        ),
        &["geppui", "geppui-board"],
    );
    assert_eq!(
        messages(&check_declared(&metadata)),
        vec![
            "src/geppio-core/Cargo.toml: `geppio-core` may not depend on `gpui` \
             (docs/architecture/crates.md)",
            "../GeppUI/src/geppui/Cargo.toml: `geppui` may not depend on `serde` \
             (docs/architecture/crates.md)",
            "../GeppUI/src/geppui-board/Cargo.toml: `geppui-board` may not depend on `regex` \
             (docs/architecture/crates.md)",
        ]
    );
}

#[test]
fn a_library_missing_from_the_table_fails() {
    let metadata = beside(
        metadata(&[("geppui-extra", &[])], &[], &[]),
        &["geppui-extra"],
    );
    assert_eq!(
        messages(&check_declared(&metadata)),
        vec![
            "../GeppUI/src/geppui-extra/Cargo.toml: library `geppui-extra` is not in the crate \
             direction table (docs/architecture/crates.md)"
        ]
    );
}

/// A package from a registry is not checked, whatever it declares.
#[test]
fn registry_packages_are_not_checked() {
    let metadata = metadata(&[("serde", &["geppio-core"])], &[], &[]);
    assert!(check_declared(&metadata).is_empty());
    assert!(check_reachability(&metadata).is_empty());
}

#[test]
fn a_clean_resolved_graph_passes() {
    let metadata = beside(
        metadata(
            &[
                ("geppui-board", &[]),
                ("geppui", &[]),
                ("geppio-core", &[]),
                ("gpui", &[]),
                ("regex", &[]),
            ],
            &["geppio-core"],
            &[
                ("geppui", &["geppui-board", "gpui"]),
                ("geppio-core", &["geppui-board", "regex"]),
            ],
        ),
        &["geppui-board", "geppui"],
    );
    assert!(check_reachability(&metadata).is_empty());
}

/// No library reaches a product crate and the layout engine reaches nothing, also when they
/// come from GeppUI beside the repository.
#[test]
fn forbidden_reachability_fails_even_through_other_packages() {
    let metadata = beside(
        metadata(
            &[
                ("geppui-board", &[]),
                ("geppui", &[]),
                ("geppio-core", &[]),
                ("gpui", &[]),
                ("helper", &[]),
                ("regex", &[]),
            ],
            &["geppio-core"],
            &[
                ("geppui-board", &["regex"]),
                ("geppio-core", &["helper"]),
                ("helper", &["gpui"]),
                ("geppui", &["helper", "geppio-core"]),
            ],
        ),
        &["geppui-board", "geppui"],
    );
    assert_eq!(
        messages(&check_reachability(&metadata)),
        vec![
            "src/geppio-core/Cargo.toml: `geppio-core` reaches `gpui` in the resolved graph \
             (docs/architecture/crates.md)",
            "../GeppUI/src/geppui/Cargo.toml: `geppui` reaches `geppio-core` in the resolved \
             graph (docs/architecture/crates.md)",
            "../GeppUI/src/geppui-board/Cargo.toml: `geppui-board` reaches `regex` in the \
             resolved graph (docs/architecture/crates.md)",
        ]
    );
}

/// The strict reading rules are model code: they never reach the UI framework either.
#[test]
fn the_reading_rules_never_reach_the_ui_framework() {
    let metadata = metadata(
        &[("geppio-format", &[]), ("serde_json", &[]), ("gpui", &[])],
        &["geppio-format"],
        &[
            ("geppio-format", &["serde_json"]),
            ("serde_json", &["gpui"]),
        ],
    );
    assert_eq!(
        messages(&check_reachability(&metadata)),
        vec![
            "src/geppio-format/Cargo.toml: `geppio-format` reaches `gpui` in the resolved \
             graph (docs/architecture/crates.md)"
        ]
    );
}

/// The platform crate declares only the engine's runtime and reaches nothing else, not even
/// another workspace crate: only the runtime and what the runtime itself reaches.
#[test]
fn the_platform_crate_reaches_only_the_engine_runtime() {
    let declared = metadata(
        &[
            ("geppio-platform", &["wasmtime", "geppio-core"]),
            ("geppio-core", &[]),
            ("wasmtime", &[]),
        ],
        &["geppio-platform"],
        &[],
    );
    assert_eq!(
        messages(&check_declared(&declared)),
        vec![
            "src/geppio-platform/Cargo.toml: `geppio-platform` may not depend on `geppio-core` \
             (docs/architecture/crates.md)"
        ]
    );
    let packages: [(&str, &[&str]); 5] = [
        ("geppio-platform", &[]),
        ("wasmtime", &[]),
        ("object", &[]),
        ("geppio-i18n", &[]),
        ("serde_json", &[]),
    ];
    let through_the_runtime = metadata(
        &packages,
        &["geppio-platform"],
        &[
            ("geppio-platform", &["wasmtime"]),
            ("wasmtime", &["object"]),
        ],
    );
    assert!(check_reachability(&through_the_runtime).is_empty());
    let reached = metadata(
        &packages,
        &["geppio-platform"],
        &[
            ("geppio-platform", &["wasmtime", "geppio-i18n"]),
            ("wasmtime", &["object"]),
            ("geppio-i18n", &["serde_json"]),
        ],
    );
    assert_eq!(
        messages(&check_reachability(&reached)),
        vec![
            "src/geppio-platform/Cargo.toml: `geppio-platform` reaches `geppio-i18n` in the \
             resolved graph (docs/architecture/crates.md)",
            "src/geppio-platform/Cargo.toml: `geppio-platform` reaches `serde_json` in the \
             resolved graph (docs/architecture/crates.md)",
        ]
    );
}

/// The plugin engine never reaches the UI framework.
#[test]
fn the_plugin_engine_never_reaches_the_ui_framework() {
    let metadata = metadata(
        &[
            ("geppio-plugin-engine", &[]),
            ("helper", &[]),
            ("gpui", &[]),
        ],
        &["geppio-plugin-engine"],
        &[("geppio-plugin-engine", &["helper"]), ("helper", &["gpui"])],
    );
    assert_eq!(
        messages(&check_reachability(&metadata)),
        vec![
            "src/geppio-plugin-engine/Cargo.toml: `geppio-plugin-engine` reaches `gpui` in the \
             resolved graph (docs/architecture/crates.md)"
        ]
    );
}

/// No member, tests included, turns on a compiler of the engine's runtime.
#[test]
fn the_engine_runtime_has_no_compiler() {
    let mut metadata = metadata(&[("wasmtime", &[])], &[], &[]);
    metadata.features.insert(
        "wasmtime 0.0.0".to_owned(),
        vec!["runtime".to_owned(), "std".to_owned()],
    );
    assert!(check_no_compiler(&metadata).is_empty());
    metadata.features.insert(
        "wasmtime 0.0.0".to_owned(),
        vec![
            "cranelift".to_owned(),
            "runtime".to_owned(),
            "winch".to_owned(),
        ],
    );
    assert_eq!(
        messages(&check_no_compiler(&metadata)),
        vec![
            "Cargo.toml: `wasmtime` is resolved with its `cranelift` feature: the application \
             has no compiler (docs/architecture/crates.md)",
            "Cargo.toml: `wasmtime` is resolved with its `winch` feature: the application has \
             no compiler (docs/architecture/crates.md)",
        ]
    );
}
