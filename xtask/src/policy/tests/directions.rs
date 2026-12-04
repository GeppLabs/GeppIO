use super::super::directions::*;
use super::{messages, metadata};

/// The workspace as documented: every member declares exactly what the table allows.
fn documented() -> Vec<(&'static str, &'static [&'static str])> {
    DIRECTIONS.to_vec()
}

#[test]
fn the_documented_directions_pass() {
    let packages = documented();
    let members: Vec<&str> = packages.iter().map(|(name, _)| *name).collect();
    let metadata = metadata(&packages, &members, &[]);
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
