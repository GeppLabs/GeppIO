//! The plugin host (`geppio-plugin-host`) reads no clock and reaches no environment, process,
//! network, thread or standard stream: every time it acts on is the caller's, and its effects
//! go through the broker. Only the modules of its two files (`grants_file/`, the grants, and
//! `data_file/`, plugins' own data) reach the file system, and only they construct or name the
//! real disk.
//!
//! In every Rust file under the crate's `src/` folder, unit tests included, on the code with
//! comments and literals removed, each of these is a violation:
//!
//! - `std` renamed (`use std as x`, `self` in a group of `std`) or a path through `std` to `*`,
//!   `env`, `process`, `net`, `os`, `io`, `thread`, or to `time` other than through
//!   `time::Duration`;
//! - the printing macros and the build-time readers (`include!`, `include_str!`,
//!   `include_bytes!`, `env!`, `option_env!`), and a `path` attribute.
//!
//! Outside `grants_file/` and `data_file/`, also:
//!
//! - a path through `std` to `fs`, and a call of a method of `Path` that touches the disk;
//! - the real disk named (`RealDisk`);
//! - a path into the path authority (`geppio_fs`) other than to its `Disk` bound, its errors
//!   (`FsError`), its `limits` and its two modules that only judge a text (`name` and
//!   `path::native`), the crate renamed or named whole; in a test file (one under
//!   a `tests/` folder or named `tests.rs` or `*_tests.rs`), also its in-memory disk
//!   (`disk::memory`), its data folder (`Profile`, `profile`) and its writer (`Writer`), which
//!   the tests run on that disk.
//!
//! So outside the files' modules the code holds no disk: it names `Disk` only to carry the
//! files, which are generic over the disk, and the compiler lets nothing reach a disk through a
//! bound alone.

use super::purity::{DISK_METHODS, path_attribute};
use super::sources::{named_paths, tokens};
use crate::report::Violation;
use crate::rust_source::{self, line_of};

/// The plugin host's sources.
pub const HOST_SOURCES: &str = "src/geppio-plugin-host/src/";
/// The modules of the plugin host that reach the file system: its grants file, and plugins'
/// own data.
pub const FILE_MODULES: [&str; 2] = [
    "src/geppio-plugin-host/src/grants_file/",
    "src/geppio-plugin-host/src/data_file/",
];
/// The path authority.
const PATH_AUTHORITY: &str = "geppio_fs";
/// What the plugin host never names in `std`.
const NEVER: [&str; 14] = [
    "*",
    "self",
    "env",
    "process",
    "net",
    "os",
    "io",
    "thread",
    "time",
    "time::*",
    "time::self",
    "time::Instant",
    "time::SystemTime",
    "time::UNIX_EPOCH",
];
/// What only the grants file's module names in `std`.
const FILES: [&str; 1] = ["fs"];
/// The modules of `std` the plugin host may reach only in part.
const PARTLY_STD: [&str; 1] = ["time"];
/// What the plugin host names in the path authority outside the grants file's module.
const MAY_NAME: [&str; 5] = ["Disk", "FsError", "limits", "name", "path::native"];
/// What its test files also name there.
const TESTS_MAY_NAME: [&str; 4] = ["disk::memory", "Profile", "profile", "Writer"];
/// The modules of the path authority reached only in part.
const PARTLY_FS: [&str; 2] = ["disk", "path"];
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
const RULE: &str = "it reads no clock and reaches no environment, process, network, thread or \
                    standard stream, and only `grants_file/` and `data_file/` reach the file \
                    system; of `geppio_fs` the rest names only `Disk`, `FsError`, `limits`, \
                    `name` and `path::native` (docs/architecture/crates.md)";

/// Whether the file at `path` holds tests only, by its name or its folder's.
pub(super) fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    path.contains("/tests/") || name == "tests.rs" || name.ends_with("_tests.rs")
}

/// The violations of one source file of the plugin host (none elsewhere).
pub fn check_host(path: &str, source: &str) -> Vec<Violation> {
    if !path.starts_with(HOST_SOURCES) {
        return Vec::new();
    }
    let files = FILE_MODULES.iter().any(|module| path.starts_with(module));
    let test = is_test_file(path);
    let code = rust_source::strip(source);
    let tokens = tokens(&code);
    let next = |index: usize, step: usize| tokens.get(index + step).map(|(_, token)| *token);
    let mut found: Vec<(usize, String)> = Vec::new();
    for (index, (offset, token)) in tokens.iter().enumerate() {
        let offset = *offset;
        match *token {
            "std" if next(index, 1) == Some("as") => {
                found.push((offset, "renames `std`".to_owned()));
            }
            "std" if next(index, 1) == Some("::") => {
                for name in named_paths(&tokens[index + 2..], &PARTLY_STD) {
                    let never = NEVER.contains(&name.as_str());
                    if never || (!files && FILES.contains(&name.as_str())) {
                        found.push((offset, format!("names `std::{name}`")));
                    }
                }
            }
            PATH_AUTHORITY if !files => {
                let named = match next(index, 1) {
                    Some("::") => named_paths(&tokens[index + 2..], &PARTLY_FS),
                    _ => vec!["*".to_owned()],
                };
                for name in named.into_iter().filter(|name| {
                    !MAY_NAME.contains(&name.as_str())
                        && !(test && TESTS_MAY_NAME.contains(&name.as_str()))
                }) {
                    found.push((offset, format!("names `{PATH_AUTHORITY}::{name}`")));
                }
            }
            "RealDisk" if !files => {
                found.push((offset, "names the real disk".to_owned()));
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
            "." if !files => {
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
                format!("the plugin host {what}; {RULE}"),
            )
        })
        .collect()
}
