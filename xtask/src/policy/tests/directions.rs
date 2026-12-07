use super::super::directions::*;
use super::{messages, metadata};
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

#[test]
fn a_dependency_the_table_does_not_allow_fails() {
    let metadata = metadata(
        &[
            ("geppui", &["gpui", "serde"]),
            ("geppio-core", &["gpui"]),
            ("geppui-board", &["regex"]),
            ("serde", &["geppui"]),
        ],
        &["geppui", "geppio-core", "geppui-board"],
        &[],
    );
    assert_eq!(
        messages(&check_declared(&metadata)),
        vec![
            "src/geppio-core/Cargo.toml: `geppio-core` may not depend on `gpui` \
             (docs/architecture/crates.md)",
            "src/geppui/Cargo.toml: `geppui` may not depend on `serde` \
             (docs/architecture/crates.md)",
            "src/geppui-board/Cargo.toml: `geppui-board` may not depend on `regex` \
             (docs/architecture/crates.md)",
        ]
    );
}

#[test]
fn a_clean_resolved_graph_passes() {
    let metadata = metadata(
        &[
            ("geppui-board", &[]),
            ("geppui", &[]),
            ("geppio-core", &[]),
            ("gpui", &[]),
            ("regex", &[]),
        ],
        &["geppui-board", "geppui", "geppio-core"],
        &[
            ("geppui", &["geppui-board", "gpui"]),
            ("geppio-core", &["geppui-board", "regex"]),
        ],
    );
    assert!(check_reachability(&metadata).is_empty());
}

#[test]
fn forbidden_reachability_fails_even_through_other_packages() {
    let metadata = metadata(
        &[
            ("geppui-board", &[]),
            ("geppui", &[]),
            ("geppio-core", &[]),
            ("gpui", &[]),
            ("helper", &[]),
            ("regex", &[]),
        ],
        &["geppui-board", "geppui", "geppio-core"],
        &[
            ("geppui-board", &["regex"]),
            ("geppio-core", &["helper"]),
            ("helper", &["gpui"]),
            ("geppui", &["helper", "geppio-core"]),
        ],
    );
    assert_eq!(
        messages(&check_reachability(&metadata)),
        vec![
            "src/geppio-core/Cargo.toml: `geppio-core` reaches `gpui` in the resolved graph \
             (docs/architecture/crates.md)",
            "src/geppui/Cargo.toml: `geppui` reaches `geppio-core` in the resolved graph \
             (docs/architecture/crates.md)",
            "src/geppui-board/Cargo.toml: `geppui-board` reaches `regex` in the resolved graph \
             (docs/architecture/crates.md)",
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

/// The platform crate is a leaf: it declares nothing and reaches nothing, not even another
/// workspace crate.
#[test]
fn the_platform_crate_is_a_leaf() {
    let declared = metadata(
        &[("geppio-platform", &["geppio-core"]), ("geppio-core", &[])],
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
    let reached = metadata(
        &[("geppio-platform", &[]), ("geppio-i18n", &[])],
        &["geppio-platform"],
        &[("geppio-platform", &["geppio-i18n"])],
    );
    assert_eq!(
        messages(&check_reachability(&reached)),
        vec![
            "src/geppio-platform/Cargo.toml: `geppio-platform` reaches `geppio-i18n` in the \
             resolved graph (docs/architecture/crates.md)"
        ]
    );
}
