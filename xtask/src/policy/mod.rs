//! `check policy`: crate directions over the declared and the resolved graph, manifest
//! shape and pins, lockfile sources, the location of `unsafe` and FFI, pure crates that reach
//! no I/O or clock, a plugin host that reads no clock and reaches the file system only through
//! its grants file, an application that starts its plugins in one place and holds the test build's
//! in another that nothing shipped has, record types that hold
//! no value type of the JSON library, libraries that name no product and hold all their code in
//! their own folders, Rust files that these checks read as the compiler does, messages of the
//! interface said through the library's one way, paint priorities set only by the library's layer
//! stack, focus rings drawn by the library's ring alone, the file of the project list named by its
//! one module, the questions by which a person allows something asked by one module, the grant on the
//! open folder taken and brought back by the Explorer alone, the title of a widget without whose it
//! is read by one module, and the absence of cargo configuration directories. The libraries' files
//! are GeppUI's, beside the repository ([`crate::sibling`]).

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
mod test_support;
mod titles;

pub use engine::{ENGINE_MODULE_MANIFEST, ENGINE_MODULE_MEMBERS};
pub use manifests::{UI_FRAMEWORK_CRATES, check_lines, framework_release};
pub use sources::SOURCE_FOLDERS;
pub use test_support::check_workspace_features;

use crate::metadata::Metadata;
use crate::report::Violation;
use crate::tree::Entry;

pub const ROOT_MANIFEST: &str = "Cargo.toml";
/// The workspace's lockfile and the plugin engine module's. GeppUI's lockfiles are checked by
/// GeppUI's own checks; this workspace's lockfile resolves the libraries' dependencies.
pub const LOCKFILES: [&str; 2] = ["Cargo.lock", "src/geppio-plugin-engine/module/Cargo.lock"];

/// What `check policy` reads. A file that could not be found is `None`.
pub struct Inputs<'a> {
    pub metadata: &'a Metadata,
    pub root_manifest: Option<&'a str>,
    /// `(path, text)` of the manifest of every crate built from a path: the workspace members
    /// and the libraries beside the repository.
    pub member_manifests: &'a [(String, Option<String>)],
    /// `(path, text)` of the plugin engine module's root manifest and of its members'.
    pub engine_manifests: &'a [(String, Option<String>)],
    /// `(path, text)` of each file in [`LOCKFILES`].
    pub lockfiles: &'a [(String, Option<String>)],
    pub entries: &'a [Entry],
    /// The entries under [`crate::sibling::SOURCES`], the ones the walk skips included.
    pub library_entries: &'a [Entry],
    /// `(path, text)` of every `.rs` file under [`SOURCE_FOLDERS`] and of the libraries'
    /// (under [`crate::sibling::SOURCES`]).
    pub rust_sources: &'a [(String, String)],
    /// `(path, text)` of the manifest of every test plugin.
    pub test_manifests: &'a [(String, String)],
}

/// The UI framework's release, when its two crates are pinned at one in the root manifest.
pub fn framework_pin(root_manifest: &str) -> Option<String> {
    manifests::check_root(ROOT_MANIFEST, root_manifest).1
}

pub fn check(inputs: &Inputs<'_>) -> Vec<Violation> {
    let mut violations = check_locations(inputs.metadata);
    violations.extend(containment::check_targets(inputs.metadata));
    violations.extend(containment::check_tree(inputs.library_entries));
    violations.extend(readable::check_editions(inputs.metadata));
    violations.extend(directions::check_declared(inputs.metadata));
    violations.extend(directions::check_reachability(inputs.metadata));
    violations.extend(directions::check_no_compiler(inputs.metadata));
    let pin = match inputs.root_manifest {
        Some(text) => {
            let (found, pin) = manifests::check_root(ROOT_MANIFEST, text);
            violations.extend(found);
            violations.extend(library_names(text, inputs));
            pin
        }
        None => {
            violations.push(missing(ROOT_MANIFEST));
            None
        }
    };
    for (path, text) in inputs.member_manifests {
        match text {
            Some(text) => {
                violations.extend(manifests::check_member(path, text));
                violations.extend(engine::check_runtime_features(path, text));
            }
            None => violations.push(missing(path)),
        }
    }
    for (path, text) in inputs.engine_manifests {
        let Some(text) = text else {
            violations.push(missing(path));
            continue;
        };
        violations.extend(readable::check_manifest_edition(path, text));
        if path == ENGINE_MODULE_MANIFEST {
            violations.extend(engine::check_root(text));
        } else {
            let allowed = ENGINE_MODULE_MEMBERS
                .iter()
                .find(|(member, _)| member == path)
                .map_or(&[][..], |(_, allowed)| *allowed);
            violations.extend(engine::check_engine_member(path, allowed, text));
        }
    }
    let version = inputs.root_manifest.and_then(workspace_version);
    let members: Vec<&str> = inputs
        .metadata
        .member_packages()
        .into_iter()
        .map(|package| package.name.as_str())
        .collect();
    for (path, text) in inputs.lockfiles {
        let Some(text) = text else {
            violations.push(missing(path));
            continue;
        };
        violations.extend(lockfiles::check_lockfile(path, text, pin.as_deref()));
        if path == ROOT_LOCKFILE {
            violations.extend(lockfiles::check_no_compiler_crates(path, text));
        } else if let Some(version) = version.as_deref() {
            violations.extend(lockfiles::check_member_versions(
                path, text, &members, version,
            ));
        }
    }
    violations.extend(sources::check_cargo_configuration(inputs.entries));
    for (path, text) in inputs.rust_sources {
        violations.extend(readable::check_readable(path, text));
        violations.extend(sources::check_unsafe(path, text));
        violations.extend(sources::check_terminal_modules(path, text));
        violations.extend(sources::check_model_disk(path, text));
        violations.extend(sources::check_messages(path, text));
        violations.extend(layers::check_paint_priorities(path, text));
        violations.extend(rings::check_focus_rings(path, text));
        violations.extend(projects::check_project_list(path, text));
        violations.extend(asks::check_questions(path, text));
        violations.extend(grant::check_grant(path, text));
        violations.extend(containment::check_source(path, text));
        violations.extend(purity::check_pure(path, text));
        violations.extend(host::check_host(path, text));
        violations.extend(plugins::check_plugins(path, text));
        violations.extend(test_plugins::check_test_plugins(path, text));
        violations.extend(titles::check_titles(path, text));
        violations.extend(records::check_records(path, text));
    }
    violations.extend(purity::check_roots(inputs.rust_sources));
    violations.extend(sources::check_engine_module_guard(inputs.rust_sources));
    violations.extend(sources::check_time_zone_guard(inputs.rust_sources));
    violations.extend(purity::check_build_scripts(
        inputs.entries,
        inputs.member_manifests,
    ));
    let source = |module: &str| {
        let mut sources = inputs.rust_sources.iter();
        let own = sources.find(|(path, _)| path == module);
        own.map(|(_, text)| text.as_str())
    };
    let markers = crate::release_binary::check_markers(source, inputs.test_manifests);
    violations.extend(markers);
    violations
}

/// Every crate cargo builds from a path lies inside the repository, except GeppUI's three
/// libraries, each from exactly `../GeppUI/src/<its name>/Cargo.toml`: what the root manifest
/// says is checked against what cargo resolved, whatever GeppUI's own manifests name.
fn check_locations(metadata: &Metadata) -> Vec<Violation> {
    let library = |name: &str, manifest: &str| {
        crate::sibling::LIBRARIES
            .iter()
            .any(|(library, folder)| *library == name && manifest == format!("{folder}/Cargo.toml"))
    };
    metadata
        .path_packages()
        .into_iter()
        .filter(|package| {
            !manifests::stays_inside("", &package.manifest)
                && !library(&package.name, &package.manifest)
        })
        .map(|package| {
            Violation::new(
                &package.manifest,
                format!(
                    "`{}` is built from outside this repository: only GeppUI's libraries may \
                     be, each from `../GeppUI/src/<its name>/Cargo.toml`",
                    package.name
                ),
            )
        })
        .collect()
}

/// The libraries' files that name the product ([`libraries`]).
fn library_names(root_manifest: &str, inputs: &Inputs<'_>) -> Vec<Violation> {
    let names = libraries::product_names(root_manifest);
    if names.is_empty() {
        return vec![Violation::new(
            ROOT_MANIFEST,
            "`[workspace.package] repository` must be a URL ending in the owner and the name \
             the libraries must not mention",
        )];
    }
    let manifests: Vec<(String, String)> = inputs
        .member_manifests
        .iter()
        .filter_map(|(path, text)| Some((path.clone(), text.clone()?)))
        .collect();
    let mut violations = libraries::check(&names, inputs.rust_sources);
    violations.extend(libraries::check(&names, &manifests));
    violations
}

/// The root lockfile, which cargo keeps at the workspace's version itself.
const ROOT_LOCKFILE: &str = "Cargo.lock";

/// `[workspace.package].version` of the root manifest.
fn workspace_version(root_manifest: &str) -> Option<String> {
    let manifest = crate::manifest::Manifest::parse(root_manifest);
    crate::manifest::string(manifest.table("workspace.package")?.get("version")?)
}

fn missing(path: &str) -> Violation {
    Violation::new(path, "file not found")
}

#[cfg(test)]
mod tests;
