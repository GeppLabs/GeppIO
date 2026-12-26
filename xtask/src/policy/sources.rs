//! Rules over Rust sources and the tree: `unsafe` and FFI only in the platform crate, the
//! terminal emulator crate's process and event-loop modules never named, the model naming
//! only the size limits and file names of the path authority, the interface's messages said
//! through the library's one way, what `main` settles before the UI framework starts, and no
//! cargo configuration directory. The pure crates' rules are in `purity`, the record types' in
//! `records`.

use crate::report::Violation;
use crate::rust_source::{self, find_word, is_identifier_char, line_of};
use crate::tree::Entry;

/// The only folder whose Rust files may contain `unsafe` code or FFI, or lower the
/// workspace's `unsafe_code` lint: the platform crate's sources.
pub const PLATFORM_SOURCES: &str = "src/geppio-platform/src/";
/// The one recorded exception: the plugin engine's module, Rust compiled only to WebAssembly
/// and run only inside the sandbox, outside the workspace. Its C exports, the buffers the host
/// writes into and its bytecode loader are `unsafe` code that can reach the instance's own
/// linear memory and nothing of the host. Its root refuses any other target
/// ([`ENGINE_MODULE_GUARD`]).
pub const ENGINE_MODULE_SOURCES: &str = "src/geppio-plugin-engine/module/guest/src/";
/// The engine module's root, which holds [`ENGINE_MODULE_GUARD`].
pub const ENGINE_MODULE_ROOT: &str = "src/geppio-plugin-engine/module/guest/src/lib.rs";
/// The lines that make the engine module fail to compile for anything but WebAssembly.
pub const ENGINE_MODULE_GUARD: [&str; 2] = [
    "#[cfg(not(target_arch = \"wasm32\"))]",
    "compile_error!(\"the engine's module is built for WebAssembly only\");",
];

/// Folders whose `.rs` files the source rules read.
pub const SOURCE_FOLDERS: [&str; 4] = ["src/", "xtask/", "examples/", "uitest/"];

/// Identifiers that mark `unsafe` code or FFI. `global_asm` is machine code that needs no
/// `unsafe` word, and its directives can read a file from anywhere.
const MARKER_WORDS: [&str; 4] = ["unsafe", "no_mangle", "export_name", "global_asm"];
/// Lint levels that would let `unsafe` code compile where the workspace denies it.
const LOWERING_LEVELS: [&str; 3] = ["allow", "warn", "expect"];

/// The terminal emulator crate and its modules that start processes and threads; the
/// application uses only its grid and parser.
const TERMINAL_CRATE: &str = "alacritty_terminal";
const TERMINAL_FORBIDDEN_MODULES: [&str; 2] = ["tty", "event_loop"];

/// The model's sources, which perform no I/O.
const MODEL_SOURCES: &str = "src/geppio-core/";
/// The path authority, and the only parts of it the model may name: its pure rules and types
/// for names, relative paths and the drive paths a person picks, the size limit of each file
/// kind and the data folder's file names; never a disk, the data folder, a granted root or the
/// writer. Inside `path`, only the items listed with their module.
const PATH_AUTHORITY: &str = "geppio_fs";
const MODEL_MAY_NAME: [&str; 10] = [
    "limits",
    "ProfileFile",
    "name",
    "FileName",
    "NameError",
    "ListedName",
    "RelPath",
    "path::native",
    "path::MAX_UNITS",
    "path::RelPath",
];
/// The modules of the path authority the model may reach only in part ([`MODEL_MAY_NAME`]).
const PARTLY_NAMED: [&str; 1] = ["path"];

/// The sources that draw the application's messages: its own and what the parts of its interface
/// share. And those that draw a plugin's area, which has none.
const INTERFACE_SOURCES: [&str; 3] = [
    "src/geppio/src/",
    "src/geppio-app-core/src/",
    "src/geppio-plugin-ui/src/",
];
/// The roles of a message. Alone they say nothing: `geppui::Announce` gives the role, the name
/// and the setting together.
const MESSAGE_ROLES: [&str; 2] = ["Status", "Alert"];
/// The method that gives an element the setting alone.
const MESSAGE_SETTING: &str = "accessible_live";

/// The application's start, and the two names [`check_time_zone_guard`] looks for in it.
const APPLICATION_MAIN: &str = "src/geppio/src/main.rs";
const TIME_ZONE_GUARD: &str = "guard_time_zone_places";
const FRAMEWORK_PLATFORM: &str = "gpui_platform";

/// `unsafe`, `extern "ABI"`, `#[link...]`, `no_mangle`, `export_name`, `global_asm` and a lint
/// attribute that allows, warns or expects `unsafe_code`, outside the platform crate (and the
/// engine module, [`ENGINE_MODULE_SOURCES`]).
pub fn check_unsafe(path: &str, source: &str) -> Vec<Violation> {
    if path.starts_with(PLATFORM_SOURCES) || path.starts_with(ENGINE_MODULE_SOURCES) {
        return Vec::new();
    }
    let code = rust_source::strip(source);
    let mut hits: Vec<(usize, String)> = Vec::new();
    for word in MARKER_WORDS {
        hits.extend(
            find_word(&code, word)
                .into_iter()
                .map(|offset| (offset, word.to_owned())),
        );
    }
    for offset in find_word(&code, "extern") {
        if code[offset + "extern".len()..]
            .trim_start()
            .starts_with('"')
        {
            hits.push((offset, "extern \"".to_owned()));
        }
    }
    hits.extend(
        link_attributes(&code)
            .into_iter()
            .map(|offset| (offset, "#[link".to_owned())),
    );
    hits.extend(lowered_unsafe_lint(&code));
    hits.sort_unstable();
    hits.into_iter()
        .map(|(offset, token)| {
            Violation::at(
                path,
                line_of(&code, offset),
                format!("`{token}` is allowed only in {PLATFORM_SOURCES}"),
            )
        })
        .collect()
}

/// Each `unsafe_code` named inside an `allow`, `warn` or `expect` lint attribute (directly or
/// inside `cfg_attr`), with that level: the workspace's `deny` lowered. `deny` and `forbid`
/// pass.
fn lowered_unsafe_lint(code: &str) -> Vec<(usize, String)> {
    find_word(code, "unsafe_code")
        .into_iter()
        .filter_map(|offset| {
            let level = enclosing_call(&code[..offset])?;
            LOWERING_LEVELS
                .contains(&level)
                .then(|| (offset, format!("{level}(unsafe_code)")))
        })
        .collect()
}

/// The identifier before the innermost `(` still open at the end of `text`, such as `allow`
/// in `#![allow(dead_code, `.
fn enclosing_call(text: &str) -> Option<&str> {
    let mut depth = 0usize;
    for (index, character) in text.char_indices().rev() {
        match character {
            ')' => depth += 1,
            '(' if depth == 0 => {
                let head = text[..index].trim_end();
                let start = head
                    .char_indices()
                    .rev()
                    .take_while(|(_, c)| is_identifier_char(*c))
                    .last()
                    .map_or(head.len(), |(i, _)| i);
                return Some(&head[start..]);
            }
            '(' => depth -= 1,
            _ => {}
        }
    }
    None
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

/// The engine module's root holds [`ENGINE_MODULE_GUARD`], two consecutive lines, so its
/// `unsafe` code never compiles for the host.
pub fn check_engine_module_guard(sources: &[(String, String)]) -> Vec<Violation> {
    let guarded = sources
        .iter()
        .find(|(path, _)| path == ENGINE_MODULE_ROOT)
        .is_some_and(|(_, text)| {
            let lines: Vec<&str> = text.lines().map(str::trim).collect();
            lines.windows(2).any(|pair| pair == ENGINE_MODULE_GUARD)
        });
    if guarded {
        return Vec::new();
    }
    vec![Violation::new(
        ENGINE_MODULE_ROOT,
        format!(
            "the engine module's root must refuse every target but WebAssembly with `{}` and `{}`",
            ENGINE_MODULE_GUARD[0], ENGINE_MODULE_GUARD[1]
        ),
    )]
}

/// The application's `main` settles where the UI framework's time library looks for files
/// (`geppio_platform::environment`) before it starts the framework. No test looks at the
/// environment of the started program, so none would miss the call.
pub fn check_time_zone_guard(sources: &[(String, String)]) -> Vec<Violation> {
    let guarded = sources
        .iter()
        .find(|(path, _)| path == APPLICATION_MAIN)
        .is_some_and(|(_, text)| {
            let code = rust_source::strip(text);
            let tokens = tokens(&code);
            let first = |wanted: &str| tokens.iter().position(|(_, token)| *token == wanted);
            match (first(TIME_ZONE_GUARD), first(FRAMEWORK_PLATFORM)) {
                (Some(guard), Some(start)) => guard < start,
                _ => false,
            }
        });
    if guarded {
        return Vec::new();
    }
    vec![Violation::new(
        APPLICATION_MAIN,
        format!(
            "`main` must call `{TIME_ZONE_GUARD}` before it names `{FRAMEWORK_PLATFORM}`: the \
             framework's time library may otherwise open a file another account chose"
        ),
    )]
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
        let forbidden = first_segments(&tokens[index + 2..])
            .into_iter()
            .filter(|module| TERMINAL_FORBIDDEN_MODULES.contains(module));
        for module in forbidden {
            violations.push(Violation::at(
                path,
                line_of(&code, *offset),
                format!("`{TERMINAL_CRATE}::{module}` must not be used"),
            ));
        }
    }
    violations
}

/// A message's role or its setting given by hand in the interface's sources
/// ([`INTERFACE_SOURCES`]), outside its tests
/// (`testkit/` and the files that `check size` knows by their name): either alone is not said
/// ([`MESSAGE_ROLES`], [`MESSAGE_SETTING`]).
pub fn check_messages(path: &str, source: &str) -> Vec<Violation> {
    let test = path.contains("/testkit/") || !crate::size::is_measured(path);
    if !INTERFACE_SOURCES.iter().any(|at| path.starts_with(at)) || test {
        return Vec::new();
    }
    let code = rust_source::strip(source);
    let tokens = tokens(&code);
    let mut violations = Vec::new();
    let mut alone = |offset: usize, named: &str| {
        let line = line_of(&code, offset);
        let said = "a message goes through `geppui::Announce`";
        let message = format!("`{named}` alone is never said; {said}");
        violations.push(Violation::at(path, line, message));
    };
    for (index, (offset, token)) in tokens.iter().enumerate() {
        let next = |at: usize| tokens.get(index + at).map(|(_, token)| *token);
        match (*token, next(1), next(2)) {
            ("Role", Some("::"), Some(role)) if MESSAGE_ROLES.contains(&role) => {
                alone(*offset, &format!("Role::{role}"));
            }
            (MESSAGE_SETTING, ..) => alone(*offset, MESSAGE_SETTING),
            _ => {}
        }
    }
    violations
}

/// In the model's sources, every path into the path authority names one of its pure rules or
/// types ([`MODEL_MAY_NAME`]): the model never reaches a disk.
pub fn check_model_disk(path: &str, source: &str) -> Vec<Violation> {
    if !path.starts_with(MODEL_SOURCES) {
        return Vec::new();
    }
    let code = rust_source::strip(source);
    let tokens = tokens(&code);
    let mut violations = Vec::new();
    for (index, (offset, token)) in tokens.iter().enumerate() {
        if *token != PATH_AUTHORITY {
            continue;
        }
        let named = match tokens.get(index + 1).map(|(_, t)| *t) {
            Some("::") => named_paths(&tokens[index + 2..], &PARTLY_NAMED),
            // The crate itself (`use geppio_fs;`, `geppio_fs as fs`) reaches everything in it.
            _ => vec!["*".to_owned()],
        };
        for name in named
            .into_iter()
            .filter(|name| !MODEL_MAY_NAME.contains(&name.as_str()))
        {
            violations.push(Violation::at(
                path,
                line_of(&code, *offset),
                format!(
                    "the model names `{PATH_AUTHORITY}::{name}`; it may name only its rules and \
                     types for names, paths and limits, never a disk, the data folder, a root or \
                     the writer (docs/architecture/crates.md)"
                ),
            ));
        }
    }
    violations
}

/// What a path names, spelled as [`MODEL_MAY_NAME`] and the purity rule spell it: the first
/// segment of the item (or of each item in a `{ ... }` group), with its second segment for a
/// module of `partly`, which is reached only in part. Such a module named alone reaches
/// everything in it and stays as it is.
pub(super) fn named_paths(tokens: &[(usize, &str)], partly: &[&str]) -> Vec<String> {
    match tokens.first().map(|(_, token)| *token) {
        Some("{") => item_starts(tokens)
            .into_iter()
            .flat_map(|start| item_paths(&tokens[start..], partly))
            .collect(),
        Some(_) => item_paths(tokens, partly),
        None => Vec::new(),
    }
}

/// The paths one item names ([`named_paths`]).
fn item_paths(tokens: &[(usize, &str)], partly: &[&str]) -> Vec<String> {
    let Some(first) = tokens.first().map(|(_, token)| *token) else {
        return Vec::new();
    };
    // A group inside a group names its items under the same prefix.
    if first == "{" {
        return named_paths(tokens, partly);
    }
    if !partly.contains(&first) {
        return vec![first.to_owned()];
    }
    match (tokens.get(1).map(|t| t.1), tokens.get(2).map(|t| t.1)) {
        (Some("::"), Some("{")) => named_paths(&tokens[2..], partly)
            .into_iter()
            .map(|second| format!("{first}::{second}"))
            .collect(),
        (Some("::"), Some(second)) => vec![format!("{first}::{second}")],
        _ => vec![first.to_owned()],
    }
}

/// The index of each item's first token in the `{ ... }` group that starts `tokens`; an item
/// may itself be a group.
fn item_starts(tokens: &[(usize, &str)]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut depth = 0usize;
    let mut previous = "{";
    for (index, (_, token)) in tokens.iter().enumerate() {
        if depth == 1 && (previous == "{" || previous == ",") && *token != "}" {
            starts.push(index);
        }
        match *token {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            _ => {}
        }
        previous = token;
        if depth == 0 {
            break;
        }
    }
    starts
}

/// The names right after a `crate::`: the next segment, or the first segment of each item in
/// a `{ ... }` group.
fn first_segments<'a>(tokens: &[(usize, &'a str)]) -> Vec<&'a str> {
    match tokens.first().map(|(_, token)| *token) {
        Some("{") => {
            let mut found = Vec::new();
            let mut depth = 0usize;
            let mut previous = "{";
            for (_, token) in tokens {
                match *token {
                    "{" => depth += 1,
                    "}" => depth = depth.saturating_sub(1),
                    name if depth == 1 && (previous == "{" || previous == ",") => {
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
        Some(token) => vec![token],
        None => Vec::new(),
    }
}

/// Identifiers, `::` and single punctuation characters, with their byte offsets.
pub(super) fn tokens(code: &str) -> Vec<(usize, &str)> {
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
