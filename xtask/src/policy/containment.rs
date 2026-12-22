//! A library's code stays in its own folder. The rules of GeppUI's libraries (no `unsafe`, the
//! crate directions, no product name, no catalog text, the size limit) are read from the files
//! under each library's folder ([`LIBRARIES`]). Cargo and the compiler can also take code from
//! elsewhere, and no rule would read it. So a library is its `src/lib.rs` and what its folder
//! holds:
//!
//! - as cargo resolved it ([`check_targets`]): exactly one library target, `src/lib.rs`, of the
//!   plain crate type; no build script, no `links`, no macro crate, no program and no target of
//!   another kind. Its tests, benchmarks and examples lie in its folder too;
//! - in its sources ([`check_source`]), comments and strings left out: no `path` attribute, also
//!   inside `cfg_attr`; no `include!`; `include_str!` and `include_bytes!` only with one literal
//!   path that stays in the folder, without `..` where it is written raw or in a macro's
//!   definition; none of the three under another name;
//! - in its tree ([`check_tree`]): no entry the walk skips ([`tree::is_skipped`]) and no Rust
//!   file these checks would not take for one.
//!
//! Not followed, and left to review: what a macro puts together from its variables (an
//! attribute, the name of another macro), a file that a dependency's macro reads, and the code
//! in documentation examples, which only a test run compiles.

use super::manifests::stays_inside;
use super::purity::path_attribute;
use super::sources::tokens;
use crate::metadata::{Metadata, Package};
use crate::report::Violation;
use crate::rust_source::{self, Literal, line_of};
use crate::sibling::{LIBRARIES, SOURCES};
use crate::tree::{self, Entry};

/// How every violation ends.
const RULE: &str = "these checks read a library's code only in its own folder \
                    (docs/architecture/crates.md)";
/// The macros that read a file while the library is compiled.
const READERS: [&str; 3] = ["include", "include_str", "include_bytes"];
const OPENING: [&str; 3] = ["(", "[", "{"];
const CLOSING: [&str; 3] = [")", "]", "}"];
/// The one extension of the files the source rules read.
const RUST: &str = "rs";

/// Each library as cargo resolved it, in whatever form its manifest is written.
pub fn check_targets(metadata: &Metadata) -> Vec<Violation> {
    let packages = metadata.path_packages();
    let mut violations = Vec::new();
    for (name, folder) in LIBRARIES {
        for package in packages.iter().filter(|package| package.name == name) {
            for what in target_findings(package, folder) {
                violations.push(Violation::new(
                    &package.manifest,
                    format!("`{name}` {what}; {RULE}"),
                ));
            }
        }
    }
    violations
}

/// What `package`, the library of `folder`, builds or links besides its `src/lib.rs`.
fn target_findings(package: &Package, folder: &str) -> Vec<String> {
    let root = format!("{folder}/src/lib.rs");
    let mut found = Vec::new();
    if let Some(library) = &package.links {
        found.push(format!(
            "links the native library `{library}`: remove `links` from its manifest"
        ));
    }
    let mut libraries = 0usize;
    for target in &package.targets {
        let kind: Vec<&str> = target.kind.iter().map(String::as_str).collect();
        let source = &target.src_path;
        match kind.as_slice() {
            ["lib"] => {
                libraries += 1;
                if *source != root {
                    found.push(format!(
                        "is built from `{source}`, not from `{root}`: remove `path` from `[lib]`"
                    ));
                }
            }
            [own @ ("test" | "bench" | "example")] => {
                if !lies_in(folder, source) {
                    found.push(format!(
                        "has the {own} `{}` in `{source}`: move that file into `{folder}`",
                        target.name
                    ));
                }
            }
            ["custom-build"] => found.push(format!(
                "has a build script, `{source}`: remove it, since it runs code of its own in \
                 every build"
            )),
            ["proc-macro"] => found.push(
                "is a macro crate, whose code runs in the compiler: remove `proc-macro` from \
                 `[lib]`"
                    .to_owned(),
            ),
            ["bin"] => found.push(format!(
                "has the program `{}`: move it to a crate of its own in GeppUI",
                target.name
            )),
            _ => found.push(format!(
                "has a target of kind `{}`: a library's only kind is `lib`, without `crate-type`",
                kind.join("`, `")
            )),
        }
    }
    if libraries != 1 && found.is_empty() {
        found.push(format!("must have exactly one library target, `{root}`"));
    }
    found
}

/// Whether the file at `path`, which may hold a `..`, lies in `folder`.
fn lies_in(folder: &str, path: &str) -> bool {
    path.strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| stays_inside("", rest))
}

/// The violations of one Rust file of a library (none elsewhere).
pub fn check_source(path: &str, source: &str) -> Vec<Violation> {
    let Some(place) = Place::of(path) else {
        return Vec::new();
    };
    let (code, literals) = rust_source::scan(source);
    let tokens = tokens(&code);
    let next = |index: usize, step: usize| tokens.get(index + step).map(|(_, token)| *token);
    let mut violations = Vec::new();
    let mut macro_end = 0;
    for (index, (offset, token)) in tokens.iter().enumerate() {
        let what = match *token {
            "#" => path_attribute(&tokens[index..])
                .map(|uses| format!("{uses}: put the module's file where its `mod` looks for it")),
            "macro_rules" if next(index, 1) == Some("!") => {
                macro_end = macro_end.max(group_end(&tokens, index));
                None
            }
            name if READERS.contains(&name) => match next(index, 1) {
                Some("as") => Some(format!("gives `{name}!` another name: call it by its own")),
                // Whatever stands for the argument, a macro's variable too; not `include != x`.
                Some("!") if next(index, 2) != Some("=") => {
                    let argument = sole_literal(&tokens[index + 1..], &literals);
                    outside_read(name, argument, index < macro_end, &place)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(what) = what {
            violations.push(Violation::at(
                path,
                line_of(&code, *offset),
                format!("the library {what}; {RULE}"),
            ));
        }
    }
    violations
}

/// Where a library's file lies: the library's folder and the file's own folder below it.
struct Place<'a> {
    library: &'a str,
    folder: &'a str,
}

impl<'a> Place<'a> {
    /// `None` for a file that is no library's. A file directly under [`SOURCES`], in no
    /// library's folder, has that folder for its library's.
    fn of(path: &'a str) -> Option<Self> {
        let below = path.strip_prefix(SOURCES)?;
        let name = below.split_once('/').map_or("", |(name, _)| name);
        let (library, file) = path.split_at(SOURCES.len() + name.len());
        Some(Self {
            library,
            folder: file.rsplit_once('/').map_or("", |(folder, _)| folder),
        })
    }
}

/// The index of the token that closes the first group opened at or after `tokens[from]`.
fn group_end(tokens: &[(usize, &str)], from: usize) -> usize {
    let mut depth = 0usize;
    for (index, (_, token)) in tokens.iter().enumerate().skip(from) {
        if OPENING.contains(token) {
            depth += 1;
        } else if CLOSING.contains(token) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return index;
            }
        }
    }
    tokens.len()
}

/// The string literal that is the whole argument of a macro call, a final comma aside; `call`
/// starts at the call's `!`.
fn sole_literal<'a>(call: &[(usize, &str)], literals: &'a [Literal]) -> Option<&'a Literal> {
    let token = |index: usize| call.get(index).map(|(_, token)| *token);
    // The `!`, the opening delimiter and the literal, which the code keeps as two quotes.
    let (offset, _) = call.get(2)?;
    let literal = literals.iter().find(|literal| literal.offset == *offset)?;
    let close = if token(4) == Some(",") { 5 } else { 4 };
    token(close)
        .is_some_and(|close| CLOSING.contains(&close))
        .then_some(literal)
}

/// What is wrong with a call of the reader `name`, whose whole argument is the literal
/// `argument` (`None` for any other argument), in the file at `place`.
fn outside_read(
    name: &str,
    argument: Option<&Literal>,
    in_macro: bool,
    place: &Place<'_>,
) -> Option<String> {
    if name == "include" {
        return Some("uses `include!`: make the file a module, with `mod`".to_owned());
    }
    let climbs = |literal: &Literal| literal.value.split(['/', '\\']).any(|part| part == "..");
    let Some(literal) = argument.filter(|literal| !(literal.raw && climbs(literal))) else {
        return Some(format!(
            "calls `{name}!` with a path these checks do not follow: give it one plain string \
             literal, without `concat!`, `env!`, a macro's variable or a raw string with `..`"
        ));
    };
    // The compiler starts such a path at the file that uses the macro, not at this one.
    if in_macro && climbs(literal) {
        return Some(format!(
            "calls `{name}!` with `..` in a macro's definition, where the path starts at each \
             file that uses the macro: call it outside the macro"
        ));
    }
    (!stays_inside(place.folder, &literal.value)).then(|| {
        format!(
            "reads `{}` with `{name}!`, outside `{}`: move that file into the library's folder",
            literal.value, place.library
        )
    })
}

/// The entries of the libraries' folders that the other rules would pass over: `entries` are
/// those under [`SOURCES`], the ones the walk skips included.
pub fn check_tree(entries: &[Entry]) -> Vec<Violation> {
    entries
        .iter()
        .filter_map(|entry| {
            let what = if tree::is_skipped(&entry.path) {
                "the checks skip every entry with this name: move it out of the libraries' folders"
            } else if entry.is_file() && is_misnamed_rust(entry) {
                "a module's file on a system that ignores letter case, but not one the checks \
                 read: write its extension `.rs`"
            } else {
                return None;
            };
            Some(Violation::new(&entry.path, format!("{what}; {RULE}")))
        })
        .collect()
}

/// Whether the extension of `entry` is `rs` in another letter case.
fn is_misnamed_rust(entry: &Entry) -> bool {
    entry
        .extension()
        .is_some_and(|extension| extension != RUST && extension.eq_ignore_ascii_case(RUST))
}
