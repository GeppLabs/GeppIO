//! Relative Markdown links `[text](target)` resolve to a file or directory of the tree.
//! Web and mail links, pure `#anchor` links, fenced code blocks and inline code are skipped.

use std::collections::BTreeSet;

use crate::report::Violation;
use crate::tree::Entry;

/// Folders whose Markdown files are read; Markdown files at the root are read too.
const LINKED_FOLDERS: [&str; 4] = ["docs/", ".github/", ".claude/", "xtask/"];
const SKIPPED_SCHEMES: [&str; 3] = ["http:", "https:", "mailto:"];

pub fn reads_links(entry: &Entry) -> bool {
    entry.is_file()
        && entry.extension() == Some("md")
        && (!entry.path.contains('/')
            || LINKED_FOLDERS
                .iter()
                .any(|folder| entry.path.starts_with(folder)))
}

/// Every link of the Markdown file `path` against the paths in `existing`.
pub fn check(path: &str, text: &str, existing: &BTreeSet<&str>) -> Vec<Violation> {
    let mut violations = Vec::new();
    for (line, content) in outside_fences(text) {
        for target in targets(&without_code_spans(content)) {
            if skipped(&target) {
                continue;
            }
            let file = target.split('#').next().unwrap_or_default();
            match resolve(path, &percent_decoded(file)) {
                None => violations.push(Violation::at(
                    path,
                    line,
                    format!("link `{target}` leaves the repository"),
                )),
                Some(resolved) if !resolved.is_empty() && !existing.contains(resolved.as_str()) => {
                    violations.push(Violation::at(
                        path,
                        line,
                        format!("link `{target}` does not resolve to a file or directory"),
                    ));
                }
                Some(_) => {}
            }
        }
    }
    violations
}

/// The lines of `text` outside fenced code blocks, with their 1-based numbers.
pub fn outside_fences(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut fence: Option<(char, usize)> = None;
    text.lines().enumerate().filter_map(move |(index, line)| {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let run = marker.map_or(0, |c| trimmed.chars().take_while(|x| *x == c).count());
        match (fence, marker) {
            (None, Some(c)) if run >= 3 => {
                fence = Some((c, run));
                None
            }
            (Some((open, length)), Some(c))
                if c == open && run >= length && trimmed[run..].trim().is_empty() =>
            {
                fence = None;
                None
            }
            (Some(_), _) => None,
            _ => Some((index + 1, line)),
        }
    })
}

/// `line` with inline code spans removed (a run of backticks up to the same run).
fn without_code_spans(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let run = rest[start..].chars().take_while(|c| *c == '`').count();
        let delimiter = &rest[start..start + run];
        let after = &rest[start + run..];
        match find_run(after, delimiter) {
            Some(end) => rest = &after[end + run..],
            None => {
                out.push_str(delimiter);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The first run of backticks in `text` exactly as long as `delimiter`.
fn find_run(text: &str, delimiter: &str) -> Option<usize> {
    let mut offset = 0;
    while let Some(found) = text[offset..].find(delimiter) {
        let start = offset + found;
        let run = text[start..].chars().take_while(|c| *c == '`').count();
        if run == delimiter.len() {
            return Some(start);
        }
        offset = start + run;
    }
    None
}

/// The targets of `[text](target)` links on one line, without titles or angle brackets.
fn targets(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (offset, _) in line.match_indices("](") {
        if !line[..offset].contains('[') {
            continue;
        }
        let rest = line[offset + 2..].trim_start();
        let target = if let Some(inner) = rest.strip_prefix('<') {
            inner.split('>').next().unwrap_or_default().to_owned()
        } else {
            let mut depth = 0usize;
            rest.chars()
                .take_while(|c| match *c {
                    '(' => {
                        depth += 1;
                        true
                    }
                    ')' if depth == 0 => false,
                    ')' => {
                        depth -= 1;
                        true
                    }
                    c => !c.is_whitespace(),
                })
                .collect()
        };
        found.push(target);
    }
    found
}

fn skipped(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    target.is_empty()
        || target.starts_with('#')
        || SKIPPED_SCHEMES
            .iter()
            .any(|scheme| lower.starts_with(scheme))
}

/// `%XX` escapes decoded; anything else unchanged.
fn percent_decoded(target: &str) -> String {
    let bytes = target.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = bytes
            .get(index + 1..index + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[index], hex) {
            (b'%', Some(value)) => {
                out.push(value);
                index += 3;
            }
            (byte, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `target` relative to the folder of `from` (or to the root when it starts with `/`),
/// normalized; `None` when it climbs above the root. The root itself is `""`.
pub fn resolve(from: &str, target: &str) -> Option<String> {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        let mut folder: Vec<&str> = from.split('/').collect();
        folder.pop();
        folder
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(parts.join("/"))
}
