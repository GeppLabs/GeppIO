//! The test build's plugins are in one file of the application, `src/geppio/src/test_plugins.rs`,
//! which no shipped executable holds. Three things keep it so, on the sources:
//!
//! - `main.rs` declares that module once, under the `automation` feature, no other file of the
//!   application does, and none brings its file in by its path, whatever it would call it;
//! - no other source of the workspace but the tests embeds a file of the engine's test plugins;
//! - no other source of the application but the tests names what gives a plugin a permission: a
//!   store of grants (`GrantStore`), its file (`GrantsFile`) or anything of the host's module
//!   `grant`, nor all of the host at once.
//!
//! What lets those plugins have their widgets is a value that only that module can make, so the
//! compiler holds the rest ([`super::plugins`] names the one place that asks for it).

use super::host::is_test_file;
use super::sources::{named_paths, tokens};
use crate::report::Violation;
use crate::rust_source::{self, line_of, literals_at};

const APPLICATION: &str = "src/geppio/src/";
/// The one file of the test build's plugins, and where it is declared.
const TEST_PLUGINS: &str = "src/geppio/src/test_plugins.rs";
const ROOT: &str = "src/geppio/src/main.rs";
const MODULE: &str = "test_plugins";
const DECLARED: &str = "#[cfg(feature = \"automation\")]\nmod test_plugins;\n";
/// What a path to the module's file ends with, as `#[path]` or `include!` has it.
const NAME: &str = "test_plugins.rs";
/// Where the engine has its test plugins, as a path to one of their files names it.
const FILES: &str = "tests/plugins";
/// What gives a permission, by any path.
const STORES: [&str; 2] = ["GrantStore", "GrantsFile"];
const HOST: &str = "geppio_plugin_host";

/// The violations of one source file.
pub fn check_test_plugins(path: &str, source: &str) -> Vec<Violation> {
    if !path.starts_with("src/") || is_test_file(path) {
        return Vec::new();
    }
    let mut violations = Vec::new();
    let named = literals_at(source);
    if path != TEST_PLUGINS {
        let named = named.iter();
        let embeds = named.filter(|(_, text)| text.replace('\\', "/").contains(FILES));
        violations.extend(embeds.map(|(line, _)| {
            let why = "only `test_plugins.rs` holds the files of the engine's test plugins: a \
                       shipped executable has none (docs/architecture/security.md)";
            Violation::at(path, *line, why)
        }));
    }
    let by_path = named.iter().filter(|(_, text)| text.ends_with(NAME));
    violations.extend(by_path.map(|(line, _)| {
        let why = "names the file of the test plugins by its path: only `mod test_plugins;` in \
                   `main.rs` brings it in, for the test build (docs/architecture/security.md)";
        Violation::at(path, *line, why)
    }));
    if !path.starts_with(APPLICATION) {
        return violations;
    }
    let code = rust_source::strip(source);
    let tokens = tokens(&code);
    if path != TEST_PLUGINS {
        violations.extend(gives(path, &code, &tokens));
    }
    let declared = tokens.windows(2);
    let declared = declared.filter(|pair| pair[0].1 == "mod" && pair[1].1 == MODULE);
    let declared: Vec<_> = declared.map(|pair| pair[1].0).collect();
    let as_it_is = source.replace("\r\n", "\n").matches(DECLARED).count() == 1;
    if !(declared.is_empty() || path == ROOT && declared.len() == 1 && as_it_is) {
        violations.extend(declared.into_iter().map(|offset| {
            let why = "`main.rs` alone declares `test_plugins`, once, right under \
                       `#[cfg(feature = \"automation\")]`: a shipped executable does not have it \
                       (docs/architecture/security.md)";
            Violation::at(path, line_of(&code, offset), why)
        }));
    }
    violations
}

/// Where the application names what gives a plugin a permission.
fn gives(path: &str, code: &str, tokens: &[(usize, &str)]) -> Vec<Violation> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for (index, (offset, token)) in tokens.iter().enumerate() {
        if STORES.contains(token) {
            found.push((*offset, format!("names `{token}`")));
        }
        if *token != HOST {
            continue;
        }
        match tokens.get(index + 1).map(|(_, token)| *token) {
            Some("as") => found.push((*offset, format!("renames `{HOST}`"))),
            Some("::") => {
                let named = named_paths(&tokens[index + 2..], &[]);
                let reach = named
                    .iter()
                    .filter(|name| ["*", "self", "grant"].contains(&name.as_str()));
                found.extend(reach.map(|name| (*offset, format!("names `{HOST}::{name}`"))));
            }
            _ => {}
        }
    }
    let said = |(offset, what)| {
        let why = format!(
            "the application {what} outside `test_plugins.rs`: no person can give a plugin a \
             permission here yet, and nothing else may (docs/architecture/security.md)"
        );
        Violation::at(path, line_of(code, offset), why)
    };
    found.into_iter().map(said).collect()
}
