mod asks;
mod containment;
mod directions;
mod engine;
mod grant;
mod host;
mod layers;
mod libraries;
mod lockfiles;
mod manifests;
mod plugins;
mod projects;
mod purity;
mod readable;
mod records;
mod rings;
mod sources;
mod test_plugins;
mod titles;

use super::*;
use crate::metadata::Package;

/// Metadata with `packages` (name, declared dependencies), the first `members` of them in the
/// workspace, and resolved `edges` by package name. Members are built from a path; the other
/// packages come from a registry unless [`beside`] makes them libraries.
fn metadata(packages: &[(&str, &[&str])], members: &[&str], edges: &[(&str, &[&str])]) -> Metadata {
    let id = |name: &str| format!("{name} 0.0.0");
    Metadata {
        packages: packages
            .iter()
            .map(|(name, dependencies)| Package {
                id: id(name),
                name: (*name).to_owned(),
                manifest: format!("src/{name}/Cargo.toml"),
                local: members.contains(name),
                dependencies: dependencies.iter().map(|d| (*d).to_owned()).collect(),
                runtime: dependencies.iter().map(|d| (*d).to_owned()).collect(),
                targets: Vec::new(),
                links: None,
            })
            .collect(),
        members: members.iter().map(|name| id(name)).collect(),
        graph: edges
            .iter()
            .map(|(from, to)| (id(from), to.iter().map(|name| id(name)).collect()))
            .collect(),
        features: Default::default(),
    }
}

/// `metadata` with the packages named `libraries` built from a path beside the repository, in
/// GeppUI's folder, as cargo reports the component libraries.
fn beside(mut metadata: Metadata, libraries: &[&str]) -> Metadata {
    for package in &mut metadata.packages {
        if libraries.contains(&package.name.as_str()) {
            package.local = true;
            package.manifest = format!("../GeppUI/src/{}/Cargo.toml", package.name);
        }
    }
    metadata
}

fn messages(violations: &[Violation]) -> Vec<String> {
    violations.iter().map(Violation::to_string).collect()
}

#[test]
fn missing_files_are_violations() {
    let metadata = Metadata::default();
    let members = vec![("src/a/Cargo.toml".to_owned(), None)];
    let engine = vec![(ENGINE_MODULE_MANIFEST.to_owned(), None)];
    let lockfiles = vec![("Cargo.lock".to_owned(), None)];
    let inputs = Inputs {
        metadata: &metadata,
        root_manifest: None,
        member_manifests: &members,
        engine_manifests: &engine,
        lockfiles: &lockfiles,
        entries: &[],
        library_entries: &[],
        rust_sources: &[],
        test_manifests: &[],
    };
    assert_eq!(
        messages(&check(&inputs)),
        vec![
            "Cargo.toml: file not found",
            "src/a/Cargo.toml: file not found",
            "src/geppio-plugin-engine/module/Cargo.toml: file not found",
            "Cargo.lock: file not found",
            "src/geppio-format/src/lib.rs: the root of a pure crate must hold \
             `#![cfg_attr(not(test), no_std)]`; it reaches no file, network, process, \
             environment, thread, clock or standard stream (docs/architecture/crates.md)",
            "src/geppio-plugin-api/src/lib.rs: the root of a pure crate must hold \
             `#![cfg_attr(not(test), no_std)]`; it reaches no file, network, process, \
             environment, thread, clock or standard stream (docs/architecture/crates.md)",
            "src/geppio-plugin-engine/module/guest/src/lib.rs: the engine module's root must \
             refuse every target but WebAssembly with `#[cfg(not(target_arch = \"wasm32\"))]` \
             and `compile_error!(\"the engine's module is built for WebAssembly only\");`",
            "src/geppio/src/main.rs: `main` must call `guard_time_zone_places` before it names \
             `gpui_platform`: the framework's time library may otherwise open a file another \
             account chose",
            "src/geppio/src/channel/protocol.rs: file not found",
            "src/geppio-core/src/workbench/samples.rs: file not found",
            "src/geppio-plugin-engine/tests/plugins: no manifest of a test plugin found",
        ]
    );
}

/// What cargo resolved, not what the root manifest says: a path package outside the repository
/// is refused unless it is one of GeppUI's libraries at its own folder, by its own name.
#[test]
fn only_geppui_libraries_are_built_from_outside_the_repository() {
    let packages: [(&str, &[&str]); 6] = [
        ("geppio-core", &[]),
        ("geppui", &[]),
        ("geppio-format", &[]),
        ("geppui-board", &[]),
        ("regex", &[]),
        ("geppui-board-view", &[]),
    ];
    let mut metadata = beside(
        metadata(&packages, &["geppio-core", "geppio-format"], &[]),
        &["geppui", "geppui-board", "geppui-board-view"],
    );
    assert!(check_locations(&metadata).is_empty());
    for package in &mut metadata.packages {
        package.manifest = match package.name.as_str() {
            "geppio-format" => "../Elsewhere/geppio-format/Cargo.toml".to_owned(),
            "geppui-board" => "../GeppUI/src/geppui-board-view/Cargo.toml".to_owned(),
            "geppui-board-view" => "C:/Elsewhere/geppui-board-view/Cargo.toml".to_owned(),
            // A registry package is not built from a path: where it lies is cargo's.
            "regex" => "../registry/regex/Cargo.toml".to_owned(),
            _ => continue,
        };
    }
    assert_eq!(
        messages(&check_locations(&metadata)),
        vec![
            "../Elsewhere/geppio-format/Cargo.toml: `geppio-format` is built from outside this \
             repository: only GeppUI's libraries may be, each from \
             `../GeppUI/src/<its name>/Cargo.toml`",
            "../GeppUI/src/geppui-board-view/Cargo.toml: `geppui-board` is built from outside \
             this repository: only GeppUI's libraries may be, each from \
             `../GeppUI/src/<its name>/Cargo.toml`",
            "C:/Elsewhere/geppui-board-view/Cargo.toml: `geppui-board-view` is built from \
             outside this repository: only GeppUI's libraries may be, each from \
             `../GeppUI/src/<its name>/Cargo.toml`",
        ]
    );
}
