//! The application starts its plugins in one place, which decides what they may be given: in the
//! sources of `geppio`, only `plugins_start.rs` names the plugin engine (`geppio_plugin_engine`),
//! what the application forbids (`Policy`) and what the plugins' thread starts with
//! (`geppio_app_core::plugins::Start`). In every other file but the tests, on the code with
//! comments and literals removed, each of these is a violation:
//!
//! - the engine's crate, or `Policy`, named in any way;
//! - a path into `geppio_app_core` to `plugins::Start`, or to anything that holds it: `*`, `self`,
//!   the module `plugins` named whole; and that crate renamed.
//!
//! A file in the folder `plugins_start/` that is no test is one as it is: as a part of that module
//! it would reach all of it without a name of these.

use super::host::is_test_file;
use super::sources::{named_paths, tokens};
use crate::report::Violation;
use crate::rust_source::{self, line_of};

/// The application's sources.
const APPLICATION: &str = "src/geppio/src/";
/// Where the application starts its plugins.
const START: &str = "src/geppio/src/plugins_start.rs";
/// Where the parts of that module would be: its tests alone are there.
const BESIDE: &str = "src/geppio/src/plugins_start/";
const ENGINE: &str = "geppio_plugin_engine";
const FORBIDS: &str = "Policy";
const PARTS: &str = "geppio_app_core";
/// What reaches the start of the plugins' thread in [`PARTS`].
const REACH: [&str; 6] = [
    "*",
    "self",
    "plugins",
    "plugins::*",
    "plugins::self",
    "plugins::Start",
];

/// The violations of one source file of the application (none elsewhere).
pub fn check_plugins(path: &str, source: &str) -> Vec<Violation> {
    if !path.starts_with(APPLICATION) || path == START || is_test_file(path) {
        return Vec::new();
    }
    if path.starts_with(BESIDE) {
        let why = "only tests belong beside `plugins_start.rs`, the one place that starts \
                   plugins and decides what they may be given: a part of it would do both unseen \
                   (docs/architecture/crates.md)";
        return vec![Violation::new(path, why)];
    }
    let code = rust_source::strip(source);
    let tokens = tokens(&code);
    let mut found: Vec<(usize, String)> = Vec::new();
    for (index, (offset, token)) in tokens.iter().enumerate() {
        match *token {
            ENGINE | FORBIDS => found.push((*offset, format!("names `{token}`"))),
            PARTS => match tokens.get(index + 1).map(|(_, token)| *token) {
                Some("as") => found.push((*offset, format!("renames `{PARTS}`"))),
                Some("::") => {
                    let named = named_paths(&tokens[index + 2..], &["plugins"]);
                    let reach = named.iter().filter(|name| REACH.contains(&name.as_str()));
                    found.extend(reach.map(|name| (*offset, format!("names `{PARTS}::{name}`"))));
                }
                _ => {}
            },
            _ => {}
        }
    }
    found
        .into_iter()
        .map(|(offset, what)| {
            Violation::at(
                path,
                line_of(&code, offset),
                format!(
                    "the application {what} outside `plugins_start.rs`, the one place that starts \
                     plugins and decides what they may be given (docs/architecture/crates.md)"
                ),
            )
        })
        .collect()
}
