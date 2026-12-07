//! `check policy`: crate directions over the declared and the resolved graph, manifest
//! shape and pins, lockfile sources, the location of `unsafe` and FFI, pure crates that reach
//! no I/O or clock, a plugin host that reads no clock and reaches the file system only through
//! its grants file, record types that hold no value type of the JSON library, libraries that
//! name no product, and the absence of cargo configuration directories.

mod directions;
mod host;
mod libraries;
mod lockfiles;
mod manifests;
mod purity;
mod records;
mod sources;

pub use libraries::LIBRARY_FOLDERS;
pub use sources::SOURCE_FOLDERS;

use crate::metadata::Metadata;
use crate::report::Violation;
use crate::tree::Entry;

pub const ROOT_MANIFEST: &str = "Cargo.toml";
pub const CONSUMER_FOLDER: &str = "examples/geppui-consumer";
pub const CONSUMER_MANIFEST: &str = "examples/geppui-consumer/Cargo.toml";
pub const LOCKFILES: [&str; 2] = ["Cargo.lock", "examples/geppui-consumer/Cargo.lock"];

/// What `check policy` reads. A file that could not be found is `None`.
pub struct Inputs<'a> {
    pub metadata: &'a Metadata,
    pub root_manifest: Option<&'a str>,
    /// `(path, text)` of every workspace member's manifest.
    pub member_manifests: &'a [(String, Option<String>)],
    pub consumer_manifest: Option<&'a str>,
    /// `(path, text)` of each file in [`LOCKFILES`].
    pub lockfiles: &'a [(String, Option<String>)],
    pub entries: &'a [Entry],
    /// `(path, text)` of every `.rs` file under [`SOURCE_FOLDERS`].
    pub rust_sources: &'a [(String, String)],
}

pub fn check(inputs: &Inputs<'_>) -> Vec<Violation> {
    let mut violations = directions::check_declared(inputs.metadata);
    violations.extend(directions::check_reachability(inputs.metadata));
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
            Some(text) => violations.extend(manifests::check_member(path, text)),
            None => violations.push(missing(path)),
        }
    }
    match inputs.consumer_manifest {
        Some(text) => violations.extend(manifests::check_consumer(
            CONSUMER_MANIFEST,
            CONSUMER_FOLDER,
            text,
            pin.as_deref(),
        )),
        None => violations.push(missing(CONSUMER_MANIFEST)),
    }
    for (path, text) in inputs.lockfiles {
        match text {
            Some(text) => violations.extend(lockfiles::check_lockfile(path, text, pin.as_deref())),
            None => violations.push(missing(path)),
        }
    }
    violations.extend(sources::check_cargo_configuration(inputs.entries));
    for (path, text) in inputs.rust_sources {
        violations.extend(sources::check_unsafe(path, text));
        violations.extend(sources::check_terminal_modules(path, text));
        violations.extend(sources::check_model_disk(path, text));
        violations.extend(purity::check_pure(path, text));
        violations.extend(host::check_host(path, text));
        violations.extend(records::check_records(path, text));
    }
    violations.extend(purity::check_roots(inputs.rust_sources));
    violations.extend(purity::check_build_scripts(
        inputs.entries,
        inputs.member_manifests,
    ));
    let protocol = inputs
        .rust_sources
        .iter()
        .find(|(path, _)| path == crate::release_binary::PROTOCOL_MODULE)
        .map(|(_, text)| text.as_str());
    violations.extend(crate::release_binary::check_protocol(protocol));
    let samples = inputs
        .rust_sources
        .iter()
        .find(|(path, _)| path == crate::release_binary::SAMPLES_MODULE)
        .map(|(_, text)| text.as_str());
    violations.extend(crate::release_binary::check_samples(samples));
    violations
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

fn missing(path: &str) -> Violation {
    Violation::new(path, "file not found")
}

#[cfg(test)]
mod tests;
