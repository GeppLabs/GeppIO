mod directions;
mod engine;
mod host;
mod libraries;
mod lockfiles;
mod manifests;
mod purity;
mod records;
mod sources;

use super::*;
use crate::metadata::Package;

/// Metadata with `packages` (name, declared dependencies), the first `members` of them in the
/// workspace, and resolved `edges` by package name.
fn metadata(packages: &[(&str, &[&str])], members: &[&str], edges: &[(&str, &[&str])]) -> Metadata {
    let id = |name: &str| format!("{name} 0.0.0");
    Metadata {
        packages: packages
            .iter()
            .map(|(name, dependencies)| Package {
                id: id(name),
                name: (*name).to_owned(),
                manifest: format!("src/{name}/Cargo.toml"),
                dependencies: dependencies.iter().map(|d| (*d).to_owned()).collect(),
                runtime: dependencies.iter().map(|d| (*d).to_owned()).collect(),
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
        consumer_manifest: None,
        engine_manifests: &engine,
        lockfiles: &lockfiles,
        entries: &[],
        rust_sources: &[],
    };
    assert_eq!(
        messages(&check(&inputs)),
        vec![
            "Cargo.toml: file not found",
            "src/a/Cargo.toml: file not found",
            "examples/geppui-consumer/Cargo.toml: file not found",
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
            "src/geppio/src/channel/protocol.rs: file not found",
            "src/geppio-core/src/workbench/samples.rs: file not found",
        ]
    );
}
