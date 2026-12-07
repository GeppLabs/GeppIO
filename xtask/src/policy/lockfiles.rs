//! Lockfile sources: the crates.io registry, or one of the git repositories below. This is
//! part of the dependency policy: a new git source is an owner decision and is added here in
//! the same change as its lockfile entry.

use super::manifests::UI_FRAMEWORK_REPOSITORY;
use crate::manifest;
use crate::report::Violation;

pub const REGISTRY_SOURCE: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// The git repositories the two lockfiles may take packages from: the UI framework and the
/// repositories it pins for its own dependencies.
pub const GIT_SOURCES: &[&str] = &[
    UI_FRAMEWORK_REPOSITORY,
    "https://github.com/gfx-rs/wgpu",
    "https://github.com/zed-industries/font-kit",
    "https://github.com/zed-industries/oo7",
    "https://github.com/zed-industries/scap",
    "https://github.com/zed-industries/wasm_thread",
];

/// The crates that compile WebAssembly to machine code: the code generator and the runtime's
/// compiler back ends. They belong to the engine module's own workspace (its build-time
/// precompiler) and never to the application's lockfile.
pub const COMPILER_CRATES: [&str; 8] = [
    "cranelift-codegen",
    "cranelift-frontend",
    "cranelift-native",
    "wasmtime-internal-cranelift",
    "wasmtime-internal-winch",
    "wasmtime-cranelift",
    "wasmtime-winch",
    "winch-codegen",
];

/// No package of the lockfile at `path` is a compiler crate ([`COMPILER_CRATES`]).
pub fn check_no_compiler_crates(path: &str, text: &str) -> Vec<Violation> {
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let name = manifest::string(line.strip_prefix("name = ")?)?;
            COMPILER_CRATES.contains(&name.as_str()).then(|| {
                Violation::at(
                    path,
                    index + 1,
                    format!(
                        "`{name}` compiles WebAssembly to machine code: the application has no \
                         compiler, only the engine module's precompiler does"
                    ),
                )
            })
        })
        .collect()
}

/// The packages of a lockfile without a `source` (the path packages), as `(line of the
/// name, name, version)`.
fn path_packages(text: &str) -> Vec<(usize, String, String)> {
    let mut found = Vec::new();
    let mut current: Option<(usize, Option<String>, Option<String>, bool)> = None;
    let mut finish = |entry: Option<(usize, Option<String>, Option<String>, bool)>| {
        if let Some((line, Some(name), Some(version), false)) = entry {
            found.push((line, name, version));
        }
    };
    for (index, line) in text.lines().enumerate() {
        if line == "[[package]]" {
            finish(current.take());
            current = Some((index + 1, None, None, false));
            continue;
        }
        let Some((_, name, version, sourced)) = current.as_mut() else {
            continue;
        };
        if let Some(value) = line.strip_prefix("name = ") {
            *name = manifest::string(value);
        } else if let Some(value) = line.strip_prefix("version = ") {
            *version = manifest::string(value);
        } else if line.starts_with("source = ") {
            *sourced = true;
        } else if line.starts_with('[') {
            finish(current.take());
        }
    }
    finish(current.take());
    found
}

/// In a lockfile outside the workspace (the example's, the engine module's), every workspace
/// crate it records has the workspace's version: one recorded at an older version makes its
/// locked build fail, so the lockfile is refreshed in the change that bumps the version.
pub fn check_member_versions(
    path: &str,
    text: &str,
    members: &[&str],
    version: &str,
) -> Vec<Violation> {
    let folder = path.strip_suffix("/Cargo.lock").unwrap_or(path);
    path_packages(text)
        .into_iter()
        .filter(|(_, name, recorded)| members.contains(&name.as_str()) && recorded != version)
        .map(|(line, name, recorded)| {
            Violation::at(
                path,
                line,
                format!(
                    "`{name}` is recorded at `{recorded}`, the workspace is at `{version}`: \
                     refresh it with `cargo metadata --format-version 1 --offline \
                     --manifest-path {folder}/Cargo.toml`"
                ),
            )
        })
        .collect()
}

/// Every `source = "..."` line of the lockfile at `path`. `pin` is the UI framework commit
/// from the root manifest; its packages must carry exactly that commit.
pub fn check_lockfile(path: &str, text: &str, pin: Option<&str>) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let Some(value) = line.strip_prefix("source = ") else {
            continue;
        };
        let line = index + 1;
        let Some(source) = manifest::string(value) else {
            violations.push(Violation::at(path, line, "unreadable `source`"));
            continue;
        };
        if source == REGISTRY_SOURCE {
            continue;
        }
        let Some(git) = source.strip_prefix("git+") else {
            violations.push(Violation::at(
                path,
                line,
                format!("source `{source}` is not allowed"),
            ));
            continue;
        };
        let (location, commit) = git.split_once('#').unwrap_or((git, ""));
        let (url, query) = location.split_once('?').unwrap_or((location, ""));
        if !GIT_SOURCES.contains(&url) {
            violations.push(Violation::at(
                path,
                line,
                format!("git source `{url}` is not in the allowed list"),
            ));
        } else if url == UI_FRAMEWORK_REPOSITORY
            && let Some(pin) = pin
            && (query != format!("rev={pin}") || commit != pin)
        {
            violations.push(Violation::at(
                path,
                line,
                format!("UI framework source `{source}` is not at the pinned commit {pin}"),
            ));
        }
    }
    violations
}
