//! Crate directions: which dependencies each workspace member may declare, and what the
//! resolved graph may reach. The table mirrors `docs/architecture/crates.md`; change both
//! together.

use crate::metadata::Metadata;
use crate::report::Violation;

/// Each workspace member and the dependencies it may declare (normal, dev and build alike).
pub const DIRECTIONS: &[(&str, &[&str])] = &[
    ("geppui-board", &[]),
    ("geppui", &["gpui", "geppui-board", "regex"]),
    ("geppio-core", &["geppui-board", "regex", "similar"]),
    (
        "geppio",
        &[
            "geppui",
            "geppio-core",
            "gpui",
            "gpui_platform",
            "serde",
            "serde_json",
            "alacritty_terminal",
        ],
    ),
    ("xtask", &["serde_json", "geppio-core"]),
    ("geppio-uitest", &["serde_json"]),
];

const CRATES_DOC: &str = "docs/architecture/crates.md";

/// The pure layout engine, which reaches no other package.
const LAYOUT_ENGINE: &str = "geppui-board";
/// The product model, which never reaches the UI framework.
const MODEL: &str = "geppio-core";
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
    }
    violations
}

/// The layout engine reaches nothing, the model never reaches the UI framework, and no
/// library reaches a product crate.
pub fn check_reachability(metadata: &Metadata) -> Vec<Violation> {
    let mut violations = Vec::new();
    for package in metadata.member_packages() {
        let reached = metadata.reachable_names(&package.id);
        let mut forbidden: Vec<&str> = Vec::new();
        if package.name == LAYOUT_ENGINE {
            forbidden.extend(reached.iter().map(String::as_str));
        }
        if package.name == MODEL && reached.contains(UI_FRAMEWORK) {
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
