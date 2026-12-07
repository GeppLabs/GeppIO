//! The pure crates: the strict reading rules and the plugin contract reach no file, network,
//! process, environment, thread, clock or standard stream, and read no file when they are
//! built.
//!
//! The compiler enforces most of it: each pure crate's root holds
//! `#![cfg_attr(not(test), no_std)]` (checked here), so its code outside the unit tests cannot
//! name `std` at all. These rules cover what the compiler would still let through, in every
//! Rust file under the crates' `src/` folders, their unit tests included (the `tests/` folders,
//! whose recorded results are read from disk, are not scanned). On the code with comments and
//! literals removed, each of these is a violation:
//!
//! - an `extern crate` other than `alloc` and `core` (`extern crate std` brings `std` back);
//! - `std` renamed: `use std as x`, `use ::std as x`, or `self` in a group of `std`;
//! - a path through `std` to `*`, `fs`, `net`, `process`, `env`, `thread`, `io`, `os`,
//!   `path`, or to `time` other than through `time::Duration`;
//! - the printing macros `print!`, `println!`, `eprint!`, `eprintln!` and `dbg!`;
//! - the build-time readers `include!`, `include_str!`, `include_bytes!`, `env!` and
//!   `option_env!`, and a `path` attribute, also inside `cfg_attr`;
//! - a call of a method of `Path` that touches the disk (`exists`, `try_exists`, `metadata`,
//!   `symlink_metadata`, `read_dir`, `read_link`, `canonicalize`, `is_file`, `is_dir`,
//!   `is_symlink`), whatever its receiver.
//!
//! And no pure crate has a build script: no `build.rs` beside its manifest and no `build` key
//! in its `[package]` (a build script is code that runs at build time with all of `std`).

use super::sources::{named_paths, tokens};
use crate::manifest::Manifest;
use crate::report::Violation;
use crate::rust_source::{self, line_of};
use crate::tree::Entry;

/// The pure crates' folders of sources.
pub const PURE_SOURCES: [&str; 2] = ["src/geppio-format/src/", "src/geppio-plugin-api/src/"];
/// The attribute each pure crate's root holds.
pub const NO_STD: &str = "#![cfg_attr(not(test), no_std)]";
/// The crates `extern crate` may name.
const EXTERN_ALLOWED: [&str; 2] = ["alloc", "core"];
/// What a pure crate never names in `std`.
const IMPURE: [&str; 16] = [
    "*",
    "self",
    "fs",
    "net",
    "process",
    "env",
    "thread",
    "io",
    "os",
    "path",
    "time",
    "time::*",
    "time::self",
    "time::Instant",
    "time::SystemTime",
    "time::UNIX_EPOCH",
];
/// The modules of `std` a pure crate may reach only in part ([`IMPURE`]).
const PARTLY_PURE: [&str; 1] = ["time"];
/// Macros that print or read at build time.
const MACROS: [&str; 10] = [
    "print",
    "println",
    "eprint",
    "eprintln",
    "dbg",
    "include",
    "include_str",
    "include_bytes",
    "env",
    "option_env",
];
/// Methods of `Path` that touch the disk.
pub(super) const DISK_METHODS: [&str; 10] = [
    "exists",
    "try_exists",
    "metadata",
    "symlink_metadata",
    "read_dir",
    "read_link",
    "canonicalize",
    "is_file",
    "is_dir",
    "is_symlink",
];
const RULE: &str = "it reaches no file, network, process, environment, thread, clock or \
                    standard stream (docs/architecture/crates.md)";

fn is_pure(path: &str) -> bool {
    PURE_SOURCES.iter().any(|folder| path.starts_with(folder))
}

/// The violations of one source file of a pure crate (none elsewhere).
pub fn check_pure(path: &str, source: &str) -> Vec<Violation> {
    if !is_pure(path) {
        return Vec::new();
    }
    let code = rust_source::strip(source);
    let tokens = tokens(&code);
    let next = |index: usize, step: usize| tokens.get(index + step).map(|(_, token)| *token);
    let mut found: Vec<(usize, String)> = Vec::new();
    for (index, (offset, token)) in tokens.iter().enumerate() {
        let offset = *offset;
        match *token {
            "extern" if next(index, 1) == Some("crate") => {
                let name = next(index, 2).unwrap_or_default();
                if !EXTERN_ALLOWED.contains(&name) {
                    found.push((offset, format!("names `extern crate {name}`")));
                }
            }
            "std" if next(index, 1) == Some("as") => {
                found.push((offset, "renames `std`".to_owned()));
            }
            "std" if next(index, 1) == Some("::") => {
                for name in named_paths(&tokens[index + 2..], &PARTLY_PURE)
                    .into_iter()
                    .filter(|name| IMPURE.contains(&name.as_str()))
                {
                    found.push((offset, format!("names `std::{name}`")));
                }
            }
            "#" => {
                if let Some(attribute) = path_attribute(&tokens[index..]) {
                    found.push((offset, attribute));
                }
            }
            name if MACROS.contains(&name) && next(index, 1) == Some("!") => {
                let before = index
                    .checked_sub(1)
                    .and_then(|i| tokens.get(i))
                    .map(|t| t.1);
                if before != Some("macro_rules") {
                    found.push((offset, format!("uses `{name}!`")));
                }
            }
            "." => {
                let method = next(index, 1).unwrap_or_default();
                if DISK_METHODS.contains(&method) && next(index, 2) == Some("(") {
                    found.push((offset, format!("calls `.{method}()`")));
                }
            }
            _ => {}
        }
    }
    found
        .into_iter()
        .map(|(offset, what)| {
            Violation::at(
                path,
                line_of(&code, offset),
                format!("a pure crate {what}; {RULE}"),
            )
        })
        .collect()
}

/// `Some` when the attribute starting at `tokens[0]` (`#`, an optional `!`, then `[`) holds a
/// `path = ...` item, directly or inside `cfg_attr`.
pub(super) fn path_attribute(tokens: &[(usize, &str)]) -> Option<String> {
    let open = match tokens.get(1).map(|t| t.1) {
        Some("[") => 1,
        Some("!") if tokens.get(2).map(|t| t.1) == Some("[") => 2,
        _ => return None,
    };
    let mut depth = 0usize;
    for (index, (_, token)) in tokens.iter().enumerate().skip(open) {
        match *token {
            "[" | "(" => depth += 1,
            "]" | ")" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return None;
                }
            }
            "path" if tokens.get(index + 1).map(|t| t.1) == Some("=") => {
                return Some("uses a `path` attribute".to_owned());
            }
            _ => {}
        }
    }
    None
}

/// No pure crate has a build script: no `build.rs` in its folder (cargo runs one without a
/// `build` key) and no `build` key in its manifest's `[package]` (or a dotted `package.build`).
pub fn check_build_scripts(
    entries: &[Entry],
    member_manifests: &[(String, Option<String>)],
) -> Vec<Violation> {
    let message = format!("a pure crate has no build script; {RULE}");
    let mut violations = Vec::new();
    for folder in PURE_SOURCES {
        let root = folder.strip_suffix("src/").unwrap_or(folder);
        let script = format!("{root}build.rs");
        if entries.iter().any(|entry| entry.path == script) {
            violations.push(Violation::new(&script, &message));
        }
        let path = format!("{root}Cargo.toml");
        let Some((_, Some(text))) = member_manifests.iter().find(|(p, _)| *p == path) else {
            continue;
        };
        let manifest = Manifest::parse(text);
        let package = manifest
            .table("package")
            .map(|table| table.entries.as_slice())
            .unwrap_or_default();
        let keys = package.iter().filter(|entry| entry.key == "build").chain(
            manifest
                .top
                .iter()
                .filter(|entry| entry.key == "package.build"),
        );
        for entry in keys {
            violations.push(Violation::at(&path, entry.line, &message));
        }
    }
    violations
}

/// Each pure crate's root, `lib.rs`, holds [`NO_STD`]: outside its tests the compiler refuses
/// any use of `std`.
pub fn check_roots(sources: &[(String, String)]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for folder in PURE_SOURCES {
        let root = format!("{folder}lib.rs");
        let holds = sources.iter().any(|(path, text)| {
            *path == root
                && rust_source::strip(text)
                    .lines()
                    .any(|line| line.trim() == NO_STD)
        });
        if !holds {
            violations.push(Violation::new(
                &root,
                format!("the root of a pure crate must hold `{NO_STD}`; {RULE}"),
            ));
        }
    }
    violations
}
