//! Crate directions: which dependencies each workspace member may declare, and what the
//! resolved graph may reach. The table mirrors `docs/architecture/crates.md`; change both
//! together.

use crate::metadata::Metadata;
use crate::report::Violation;

/// Each workspace member and the dependencies it may declare (normal, dev and build alike).
pub const DIRECTIONS: &[(&str, &[&str])] = &[
    ("geppui-board", &[]),
    ("geppui", &["gpui", "regex"]),
    ("geppui-board-view", &["geppui", "geppui-board", "gpui"]),
    ("geppio-i18n", &["serde_json"]),
    ("geppio-platform", &[]),
    ("geppio-fs", &["geppio-platform"]),
    ("geppio-format", &["serde", "serde_json"]),
    (
        "geppio-plugin-api",
        &["geppio-format", "serde", "serde_json"],
    ),
    (
        "geppio-plugin-host",
        &[
            "geppio-plugin-api",
            "geppio-format",
            "geppio-fs",
            "serde",
            "serde_json",
        ],
    ),
    (
        "geppio-core",
        &[
            "geppui-board",
            "geppio-i18n",
            "geppio-fs",
            "geppio-format",
            "regex",
            "serde",
            "serde_json",
            "similar",
        ],
    ),
    (
        "geppio",
        &[
            "geppui",
            "geppui-board-view",
            "geppio-i18n",
            "geppio-platform",
            "geppio-fs",
            "geppio-core",
            "gpui",
            "gpui_platform",
            "serde",
            "serde_json",
            "alacritty_terminal",
        ],
    ),
    (
        "xtask",
        &["serde", "serde_json", "geppio-core", "geppio-plugin-api"],
    ),
    ("geppio-uitest", &["serde_json"]),
];

/// Members that link only `std` at run time: what they declare is for building or testing
/// them (the text catalogs are read by a build script).
pub const STD_AT_RUN_TIME: &[&str] = &["geppio-i18n"];

const CRATES_DOC: &str = "docs/architecture/crates.md";

/// The members that reach no other package: the pure layout engine and the platform crate,
/// which holds the workspace's only `unsafe` code and depends on `std` alone.
const LEAVES: [&str; 2] = ["geppui-board", "geppio-platform"];
/// The model's crates, which never reach the UI framework.
const MODEL: [&str; 4] = [
    "geppio-format",
    "geppio-plugin-api",
    "geppio-plugin-host",
    "geppio-core",
];
const UI_FRAMEWORK: &str = "gpui";
const LIBRARY_PREFIX: &str = "geppui";
const PRODUCT_PREFIX: &str = "geppio";

fn allowed(member: &str) -> Option<&'static [&'static str]> {
    DIRECTIONS
        .iter()
        .find(|(name, _)| *name == member)
        .map(|(_, allowed)| *allowed)
}

/// Every member is in the table and declares only the dependencies it allows.
pub fn check_declared(metadata: &Metadata) -> Vec<Violation> {
    let mut violations = Vec::new();
    for package in metadata.member_packages() {
        let Some(allowed) = allowed(&package.name) else {
            violations.push(Violation::new(
                &package.manifest,
                format!(
                    "workspace member `{}` is not in the crate direction table ({CRATES_DOC})",
                    package.name
                ),
            ));
            continue;
        };
        for dependency in &package.dependencies {
            // A dev-dependency on the member itself only turns on its own features for its
            // tests (the model's sample widgets).
            if *dependency == package.name {
                continue;
            }
            if !allowed.contains(&dependency.as_str()) {
                violations.push(Violation::new(
                    &package.manifest,
                    format!(
                        "`{}` may not depend on `{dependency}` ({CRATES_DOC})",
                        package.name
                    ),
                ));
            }
        }
        if STD_AT_RUN_TIME.contains(&package.name.as_str()) {
            for dependency in &package.runtime {
                violations.push(Violation::new(
                    &package.manifest,
                    format!(
                        "`{}` links only `std` at run time; `{dependency}` may be a build or dev \
                         dependency only ({CRATES_DOC})",
                        package.name
                    ),
                ));
            }
        }
    }
    violations
}

/// The leaves reach nothing, the model never reaches the UI framework, and no library
/// reaches a product crate.
pub fn check_reachability(metadata: &Metadata) -> Vec<Violation> {
    let mut violations = Vec::new();
    for package in metadata.member_packages() {
        let reached = metadata.reachable_names(&package.id);
        let mut forbidden: Vec<&str> = Vec::new();
        if LEAVES.contains(&package.name.as_str()) {
            forbidden.extend(reached.iter().map(String::as_str));
        }
        if MODEL.contains(&package.name.as_str()) && reached.contains(UI_FRAMEWORK) {
            forbidden.push(UI_FRAMEWORK);
        }
        if package.name.starts_with(LIBRARY_PREFIX) {
            forbidden.extend(
                reached
                    .iter()
                    .map(String::as_str)
                    .filter(|name| name.starts_with(PRODUCT_PREFIX)),
            );
        }
        forbidden.sort_unstable();
        forbidden.dedup();
        for name in forbidden {
            violations.push(Violation::new(
                &package.manifest,
                format!(
                    "`{}` reaches `{name}` in the resolved graph ({CRATES_DOC})",
                    package.name
                ),
            ));
        }
    }
    violations
}
