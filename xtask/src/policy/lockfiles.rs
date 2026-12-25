//! Lockfile sources: every package comes from the crates.io registry, or from a path (which has
//! no source). This is part of the dependency policy: a git source, or another registry, is an
//! owner decision and changes this rule. The UI framework is in a lockfile once, at the release
//! the root manifest pins. The rules read a lockfile line by line, so every line has a form
//! cargo writes.

use super::manifests::UI_FRAMEWORK_CRATES;
use crate::manifest;
use crate::report::Violation;

pub const REGISTRY_SOURCE: &str = "registry+https://github.com/rust-lang/crates.io-index";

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

/// One `[[package]]` of a lockfile.
struct Package {
    /// The line of its header.
    line: usize,
    name: String,
    version: String,
    /// It has a `source`: it is not built from a path.
    sourced: bool,
}

fn packages(text: &str) -> Vec<Package> {
    let mut found = Vec::new();
    let mut current: Option<(usize, Option<String>, Option<String>, bool)> = None;
    let mut finish = |entry: Option<(usize, Option<String>, Option<String>, bool)>| {
        if let Some((line, Some(name), Some(version), sourced)) = entry {
            found.push(Package {
                line,
                name,
                version,
                sourced,
            });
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

/// In a lockfile outside the workspace (the engine module's), every workspace crate it records
/// has the workspace's version: one recorded at an older version makes its locked build fail,
/// so the lockfile is refreshed in the change that bumps the version.
pub fn check_member_versions(
    path: &str,
    text: &str,
    members: &[&str],
    version: &str,
) -> Vec<Violation> {
    let folder = path.strip_suffix("/Cargo.lock").unwrap_or(path);
    packages(text)
        .into_iter()
        .filter(|own| !own.sourced && members.contains(&own.name.as_str()))
        .filter(|own| own.version != version)
        .map(|own| {
            let (name, recorded) = (own.name, own.version);
            Violation::at(
                path,
                own.line,
                format!(
                    "`{name}` is recorded at `{recorded}`, the workspace is at `{version}`: \
                     refresh it with `cargo metadata --format-version 1 --offline \
                     --manifest-path {folder}/Cargo.toml`"
                ),
            )
        })
        .collect()
}

/// Whether `line` has a form cargo writes in a lockfile without a `[patch]`. Cargo reads others
/// too (a key in quotes, an indented one, a package written as an inline table), and there a
/// source would pass unseen by the rules that go line by line.
fn has_a_form_of_cargo(line: &str) -> bool {
    let string = |value: &str| value.starts_with('"') && manifest::string(value).is_some();
    if let Some(item) = line.strip_prefix(' ') {
        return item.strip_suffix(',').is_some_and(string);
    }
    match line.split_once(" = ") {
        Some(("version", "4")) => true,
        Some(("name" | "version" | "source" | "checksum", value)) => string(value),
        _ => matches!(line, "" | "[[package]]" | "dependencies = [" | "]") || line.starts_with('#'),
    }
}

/// Every line of the lockfile at `path` has a form cargo writes, every `source` is the
/// registry's, and the UI framework's crates are at `pin`, the release of the root manifest:
/// one at another release is a second copy of the framework in the same program.
pub fn check_lockfile(path: &str, text: &str, pin: Option<&str>) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let source = line.strip_prefix("source = ").map(manifest::string);
        let problem = match source {
            Some(None) => "unreadable `source`".to_owned(),
            Some(Some(source)) if source != REGISTRY_SOURCE => format!(
                "source `{source}` is not allowed: every package comes from the crates.io \
                 registry"
            ),
            _ if !has_a_form_of_cargo(line) => format!(
                "`{line}` is not a line cargo writes in a lockfile: the rules read only its own \
                 layout"
            ),
            _ => continue,
        };
        violations.push(Violation::at(path, index + 1, problem));
    }
    let Some(pin) = pin else {
        return violations;
    };
    for own in packages(text) {
        if UI_FRAMEWORK_CRATES.contains(&own.name.as_str()) && own.version != pin {
            violations.push(Violation::at(
                path,
                own.line,
                format!(
                    "`{}` is at {}, the root manifest pins {pin}: a program has one copy of \
                     the UI framework",
                    own.name, own.version
                ),
            ));
        }
    }
    violations
}
