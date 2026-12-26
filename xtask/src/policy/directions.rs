//! Crate directions: which dependencies each crate built from a path may declare (the
//! workspace members and the component libraries from GeppUI beside the repository), and what
//! the resolved graph may reach. The table mirrors `docs/architecture/crates.md`; change both
//! together.

use crate::metadata::Metadata;
use crate::report::Violation;

/// Each crate built from a path and the dependencies it may declare (normal, dev and build
/// alike): the three libraries, from `../GeppUI`, then the workspace members.
pub const DIRECTIONS: &[(&str, &[&str])] = &[
    ("geppui-board", &[]),
    ("geppui", &["gpui", "regex"]),
    ("geppui-board-view", &["geppui", "geppui-board", "gpui"]),
    ("geppio-i18n", &["serde_json"]),
    ("geppio-platform", &[ENGINE_RUNTIME]),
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
        ENGINE,
        &[
            "geppio-platform",
            ENGINE_RUNTIME,
            "miniz_oxide",
            "geppio-plugin-host",
            "geppio-plugin-api",
            "geppio-fs",
        ],
    ),
    ("geppio-plugin-ui", &["geppio-plugin-api", "geppui", "gpui"]),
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
        APP_CORE,
        &[
            "geppui",
            "geppio-core",
            "geppio-fs",
            "geppio-i18n",
            "geppio-platform",
            "geppio-plugin-api",
            "geppio-plugin-host",
            "gpui",
        ],
    ),
    (
        "geppio",
        &[
            "geppui",
            "geppui-board-view",
            APP_CORE,
            "geppio-i18n",
            "geppio-platform",
            "geppio-fs",
            "geppio-core",
            "geppio-plugin-api",
            "geppio-plugin-host",
            "geppio-plugin-ui",
            ENGINE,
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

/// The WebAssembly runtime that runs the plugin engine's module, without a compiler.
pub const ENGINE_RUNTIME: &str = "wasmtime";
/// The plugin engine's crate.
pub const ENGINE: &str = "geppio-plugin-engine";
/// The platform crate, which holds the workspace's only `unsafe` code: it reaches nothing but
/// the engine's runtime and what that reaches (its `engine` feature, the pinned module's
/// loader), and depends on `std` alone without it.
const PLATFORM: &str = "geppio-platform";
/// What the parts of the interface share: it never depends on the application or on a crate of
/// one part.
const APP_CORE: &str = "geppio-app-core";
/// The crates that reach no other package: the pure layout engine.
const LEAVES: [&str; 1] = ["geppui-board"];
/// The crates that never reach the UI framework: the model's and the plugin engine's.
const NO_UI_FRAMEWORK: [&str; 5] = [
    "geppio-format",
    "geppio-plugin-api",
    "geppio-plugin-host",
    "geppio-core",
    ENGINE,
];
/// Features of the engine's runtime that would put a compiler in the application.
const COMPILERS: [&str; 2] = ["cranelift", "winch"];
const UI_FRAMEWORK: &str = "gpui";
const LIBRARY_PREFIX: &str = "geppui";
const PRODUCT_PREFIX: &str = "geppio";

fn allowed(member: &str) -> Option<&'static [&'static str]> {
    DIRECTIONS
        .iter()
        .find(|(name, _)| *name == member)
        .map(|(_, allowed)| *allowed)
}

/// Every crate built from a path is in the table and declares only the dependencies it
/// allows.
pub fn check_declared(metadata: &Metadata) -> Vec<Violation> {
    let mut violations = Vec::new();
    for package in metadata.path_packages() {
        let Some(allowed) = allowed(&package.name) else {
            let kind = if metadata.is_member(package) {
                "workspace member"
            } else {
                "library"
            };
            violations.push(Violation::new(
                &package.manifest,
                format!(
                    "{kind} `{}` is not in the crate direction table ({CRATES_DOC})",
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

/// The leaves reach nothing, the platform crate nothing but the engine's runtime and what
/// that reaches, the model and the plugin engine never reach the UI framework, and no library
/// reaches a product crate.
pub fn check_reachability(metadata: &Metadata) -> Vec<Violation> {
    let runtime: Vec<String> = metadata
        .packages
        .iter()
        .filter(|package| package.name == ENGINE_RUNTIME)
        .flat_map(|package| {
            let mut names = metadata.reachable_names(&package.id);
            names.insert(package.name.clone());
            names
        })
        .collect();
    let mut violations = Vec::new();
    for package in metadata.path_packages() {
        let reached = metadata.reachable_names(&package.id);
        let mut forbidden: Vec<&str> = Vec::new();
        if LEAVES.contains(&package.name.as_str()) {
            forbidden.extend(reached.iter().map(String::as_str));
        }
        if package.name == PLATFORM {
            forbidden.extend(
                reached
                    .iter()
                    .map(String::as_str)
                    .filter(|name| !runtime.iter().any(|allowed| allowed == name)),
            );
        }
        if NO_UI_FRAMEWORK.contains(&package.name.as_str()) && reached.contains(UI_FRAMEWORK) {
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

/// The engine's runtime is resolved without a compiler for every member together, tests
/// included: the plugin engine's module is precompiled at build time, outside this workspace.
pub fn check_no_compiler(metadata: &Metadata) -> Vec<Violation> {
    let mut violations = Vec::new();
    for package in metadata
        .packages
        .iter()
        .filter(|package| package.name == ENGINE_RUNTIME)
    {
        let features = metadata.features.get(&package.id).into_iter().flatten();
        for feature in features.filter(|feature| COMPILERS.contains(&feature.as_str())) {
            violations.push(Violation::new(
                "Cargo.toml",
                format!(
                    "`{ENGINE_RUNTIME}` is resolved with its `{feature}` feature: the \
                     application has no compiler ({CRATES_DOC})"
                ),
            ));
        }
    }
    violations
}
