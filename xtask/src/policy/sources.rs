//! Rules over Rust sources and the tree: `unsafe` and FFI only in the platform module, the
//! terminal emulator crate's process and event-loop modules never named, and no cargo
//! configuration directory.

use crate::report::Violation;
use crate::rust_source::{self, find_word, is_identifier_char, line_of};
use crate::tree::Entry;

/// The only file that may contain `unsafe` code or FFI.
pub const PLATFORM_MODULE: &str = "src/geppio/src/platform.rs";

/// Folders whose `.rs` files the source rules read.
pub const SOURCE_FOLDERS: [&str; 4] = ["src/", "xtask/", "examples/", "uitest/"];

/// Identifiers that mark `unsafe` code or FFI.
const MARKER_WORDS: [&str; 3] = ["unsafe", "no_mangle", "export_name"];

/// The terminal emulator crate and its modules that start processes and threads; the
/// application uses only its grid and parser.
const TERMINAL_CRATE: &str = "alacritty_terminal";
const TERMINAL_FORBIDDEN_MODULES: [&str; 2] = ["tty", "event_loop"];

/// `unsafe`, `extern "ABI"`, `#[link...]`, `no_mangle` and `export_name` outside the
/// platform module.
pub fn check_unsafe(path: &str, source: &str) -> Vec<Violation> {
    if path == PLATFORM_MODULE {
        return Vec::new();
    }
    let code = rust_source::strip(source);
    let mut hits: Vec<(usize, &str)> = Vec::new();
    for word in MARKER_WORDS {
        hits.extend(
            find_word(&code, word)
                .into_iter()
                .map(|offset| (offset, word)),
        );
    }
    for offset in find_word(&code, "extern") {
        if code[offset + "extern".len()..]
            .trim_start()
            .starts_with('"')
        {
            hits.push((offset, "extern \""));
        }
    }
    hits.extend(
        link_attributes(&code)
            .into_iter()
            .map(|offset| (offset, "#[link")),
    );
    hits.sort_unstable();
    hits.into_iter()
        .map(|(offset, token)| {
            Violation::at(
                path,
                line_of(&code, offset),
                format!("`{token}` is allowed only in {PLATFORM_MODULE}"),
            )
        })
        .collect()
}

/// Offsets of attributes whose name starts with `link` (`#[link(...)]`, `#[link_name]`,
/// `#![link_args]`), spaces allowed between the tokens.
fn link_attributes(code: &str) -> Vec<usize> {
    let mut offsets = Vec::new();
    for (offset, _) in code.match_indices('#') {
        let rest = code[offset + 1..].trim_start();
        let rest = rest.strip_prefix('!').map_or(rest, str::trim_start);
        let Some(rest) = rest.strip_prefix('[') else {
            continue;
        };
        if rest.trim_start().starts_with("link") {
            offsets.push(offset);
        }
    }
    offsets
}

/// The terminal emulator crate's `tty` and `event_loop` modules, as a path or inside a
/// `use` group.
pub fn check_terminal_modules(path: &str, source: &str) -> Vec<Violation> {
    let code = rust_source::strip(source);
    let tokens = tokens(&code);
    let mut violations = Vec::new();
    for (index, (offset, token)) in tokens.iter().enumerate() {
        if *token != TERMINAL_CRATE || tokens.get(index + 1).map(|(_, t)| *t) != Some("::") {
            continue;
        }
        for module in named_after(&tokens[index + 2..]) {
            violations.push(Violation::at(
                path,
                line_of(&code, *offset),
                format!("`{TERMINAL_CRATE}::{module}` must not be used"),
            ));
        }
    }
    violations
}

/// The forbidden modules named right after `crate::`: directly, or as the first segment of
/// an item in a `{ ... }` group.
fn named_after<'a>(tokens: &[(usize, &'a str)]) -> Vec<&'a str> {
    let forbidden = |token: &str| TERMINAL_FORBIDDEN_MODULES.contains(&token);
    match tokens.first().map(|(_, token)| *token) {
        Some(token) if forbidden(token) => vec![token],
        Some("{") => {
            let mut found = Vec::new();
            let mut depth = 0usize;
            let mut previous = "{";
            for (_, token) in tokens {
                match *token {
                    "{" => depth += 1,
                    "}" => depth = depth.saturating_sub(1),
                    name if depth == 1
                        && (previous == "{" || previous == ",")
                        && forbidden(name) =>
                    {
                        found.push(name);
                    }
                    _ => {}
                }
                previous = token;
                if depth == 0 {
                    break;
                }
            }
            found
        }
        _ => Vec::new(),
    }
}

/// Identifiers, `::` and single punctuation characters, with their byte offsets.
fn tokens(code: &str) -> Vec<(usize, &str)> {
    let mut tokens = Vec::new();
    let mut characters = code.char_indices().peekable();
    while let Some((start, character)) = characters.next() {
        if character.is_whitespace() {
            continue;
        }
        let mut end = start + character.len_utf8();
        if is_identifier_char(character) {
            while let Some((index, next)) = characters.peek().copied() {
                if !is_identifier_char(next) {
                    break;
                }
                end = index + next.len_utf8();
                characters.next();
            }
        } else if character == ':' && characters.peek().map(|(_, next)| *next) == Some(':') {
            characters.next();
            end += 1;
        }
        tokens.push((start, &code[start..end]));
    }
    tokens
}

/// A `.cargo` entry anywhere in the tree would change how cargo builds.
pub fn check_cargo_configuration(entries: &[Entry]) -> Vec<Violation> {
    entries
        .iter()
        .filter(|entry| entry.path.rsplit('/').next() == Some(".cargo"))
        .map(|entry| {
            Violation::new(
                &entry.path,
                "cargo configuration directories are not allowed (docs/architecture/crates.md)",
            )
        })
        .collect()
}
