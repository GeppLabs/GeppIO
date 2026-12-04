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
