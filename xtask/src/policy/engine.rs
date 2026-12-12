//! The plugin engine's module (`src/geppio-plugin-engine/module`): a workspace of its own,
//! outside the application's, with its own lockfile. Its root manifest has only its allowed
//! tables and exact pins (registry versions, or paths inside the repository; no git source);
//! each member takes its dependencies from that workspace, with the workspace's lints, and
//! names only the dependencies listed for it: the module only the JavaScript engine, the
//! precompiler only the WebAssembly runtime (with its compiler) and the platform crate, whose
//! configuration and pin it shares with the application.

use super::manifests::{check_member, check_shape, check_table_dependency, check_version};
use crate::manifest::{self, Manifest};
use crate::report::Violation;

/// The module workspace's folder and root manifest.
pub const ENGINE_MODULE_FOLDER: &str = "src/geppio-plugin-engine/module";
pub const ENGINE_MODULE_MANIFEST: &str = "src/geppio-plugin-engine/module/Cargo.toml";
/// Its members' manifests and the dependencies each may name.
pub const ENGINE_MODULE_MEMBERS: [(&str, &[&str]); 2] = [
    (
        "src/geppio-plugin-engine/module/guest/Cargo.toml",
        &["rquickjs"],
    ),
    (
        "src/geppio-plugin-engine/module/precompile/Cargo.toml",
        &["wasmtime", "geppio-platform"],
    ),
];
const ROOT_TABLES: &[&str] = &[
    "workspace",
    "workspace.package",
    "workspace.dependencies",
    "workspace.lints.rust",
    "workspace.lints.clippy",
    "profile.dev",
    "profile.release",
    "profile.tool",
];
const DEPENDENCY_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
/// The WebAssembly runtime's crate.
const RUNTIME: &str = super::directions::ENGINE_RUNTIME;

/// The module workspace's root manifest.
pub fn check_root(text: &str) -> Vec<Violation> {
    let path = ENGINE_MODULE_MANIFEST;
    let manifest = Manifest::parse(text);
    let mut violations = check_shape(path, &manifest, ROOT_TABLES, &[]);
    let entries = manifest
        .table("workspace.dependencies")
        .map(|table| table.entries.as_slice())
        .unwrap_or_default();
    let mut revisions = Vec::new();
    for entry in entries {
        match manifest::string(&entry.value) {
            Some(version) => check_version(path, entry, &version, &mut violations),
            None => check_table_dependency(
                path,
                ENGINE_MODULE_FOLDER,
                &[],
                entry,
                &mut revisions,
                &mut violations,
            ),
        }
    }
    violations
}

/// One member's manifest at `path`, which may name `allowed` only.
pub fn check_engine_member(path: &str, allowed: &[&str], text: &str) -> Vec<Violation> {
    let mut violations = check_member(path, text);
    let manifest = Manifest::parse(text);
    for table in manifest
        .tables
        .iter()
        .filter(|table| DEPENDENCY_TABLES.contains(&table.name.as_str()))
    {
        for entry in &table.entries {
            let name = entry.key.strip_suffix(".workspace").unwrap_or(&entry.key);
            if !allowed.contains(&name) {
                violations.push(Violation::at(
                    path,
                    entry.line,
                    format!(
                        "the engine module's `{name}` is not among its approved dependencies \
                         ({})",
                        allowed.join(", ")
                    ),
                ));
            }
        }
    }
    violations
}

/// In the application's workspace, a member takes the WebAssembly runtime exactly as the root
/// manifest pins it, with no feature of its own, and none of its own features turns one of the
/// runtime's on (`wasmtime/…`, `wasmtime?/…`): the run-time features the engine's tests load
/// the module with are the ones the application will have, and no feature brings a compiler or
/// another of the runtime's parts in.
pub fn check_runtime_features(path: &str, text: &str) -> Vec<Violation> {
    let manifest = Manifest::parse(text);
    let mut violations = Vec::new();
    let prefixes = [format!("{RUNTIME}/"), format!("{RUNTIME}?/")];
    for entry in manifest
        .table("features")
        .map(|table| table.entries.as_slice())
        .unwrap_or_default()
    {
        let enabled = manifest::string_array(&entry.value).unwrap_or_default();
        for feature in enabled.iter().filter(|feature| {
            prefixes
                .iter()
                .any(|prefix| feature.starts_with(prefix.as_str()))
        }) {
            violations.push(Violation::at(
                path,
                entry.line,
                format!(
                    "feature `{}` turns on `{feature}`: `{RUNTIME}` has the root manifest's \
                     features only",
                    entry.key
                ),
            ));
        }
    }
    for table in manifest
        .tables
        .iter()
        .filter(|table| DEPENDENCY_TABLES.contains(&table.name.as_str()))
    {
        for entry in table.entries.iter().filter(|entry| entry.key == RUNTIME) {
            let features = manifest::inline_table(&entry.value)
                .into_iter()
                .flatten()
                .any(|(key, _)| key == "features");
            if features {
                violations.push(Violation::at(
                    path,
                    entry.line,
                    format!(
                        "`{RUNTIME}` is taken with the root manifest's features only, so its \
                         tests run what the application will"
                    ),
                ));
            }
        }
    }
    violations
}
