//! Lexical native path rules of the explorer path inspection and `DirectoryStore` on Windows: pure
//! string checks, no filesystem access.
//!
//! An accepted path is drive-letter absolute (`X:\`), already normalized (resolving
//! the path leaves it unchanged) and at most [`PATH`] UTF-16 units, so UNC, device
//! (`\\?\`, `\\.\`), drive-relative and alternate-stream paths are refused. Every component
//! is then checked with [`safe_name`](super::names::safe_name) while its ancestors are
//! inspected (see [`super::store::inspect`]). Case is preserved; only the canonical-path
//! comparison folds case ([`same_canonical`]), as on Windows.

use super::limits::PATH;
use super::names::utf16_len;

/// The native separator (`path.sep` on Windows).
pub const SEPARATOR: char = '\\';

/// The first check of a path on Windows: it is absolute, resolving it leaves it unchanged,
/// it has at most 8192 units and it starts with a drive letter and a backslash.
///
/// `resolve` only rewrites what follows `X:\` when it contains a `/`, an empty component
/// (a doubled or trailing separator), or a `.`/`..` component.
pub fn lexical(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    let rest = &path[3..];
    utf16_len(path) <= PATH
        && !rest.contains('/')
        && (rest.is_empty()
            || rest
                .split(SEPARATOR)
                .all(|part| !part.is_empty() && part != "." && part != ".."))
}

/// The volume root of a [`lexical`] path (`parse(path).root`, e.g. `C:\`).
pub fn volume(path: &str) -> &str {
    &path[..3]
}

/// Whether a [`lexical`] path is its volume root.
pub fn is_volume(path: &str) -> bool {
    path.len() == 3
}

/// `dirname` of a [`lexical`] path; `None` at the volume root.
pub fn parent(path: &str) -> Option<&str> {
    if is_volume(path) {
        return None;
    }
    let at = path.rfind(SEPARATOR)?;
    Some(if at == 2 { &path[..3] } else { &path[..at] })
}

/// `basename` of a [`lexical`] path: its last component, empty at the volume root.
pub fn basename(path: &str) -> &str {
    if is_volume(path) {
        ""
    } else {
        path.rfind(SEPARATOR).map_or(path, |at| &path[at + 1..])
    }
}

/// `join(parent, name)` for a [`lexical`] parent and a [`safe_name`](super::names::safe_name),
/// which `join` never normalizes.
pub fn join(parent: &str, name: &str) -> String {
    let mut path = String::with_capacity(parent.len() + 1 + name.len());
    path.push_str(parent);
    if !parent.ends_with(SEPARATOR) {
        path.push(SEPARATOR);
    }
    path.push_str(name);
    path
}

/// The prefix that every descendant of a [`lexical`] folder path starts with (the
/// folder path, plus a separator unless it already ends with one).
pub fn descendant_prefix(path: &str) -> String {
    if path.ends_with(SEPARATOR) {
        path.to_owned()
    } else {
        format!("{path}{SEPARATOR}")
    }
}

/// The lexical ancestors walked by the path inspection: the path itself, each `dirname`,
/// and finally the volume root, with the component the walk checks (`None` at the volume).
pub fn ancestors(path: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    std::iter::successors(Some(path), |current| parent(current))
        .map(|current| (current, (!is_volume(current)).then(|| basename(current))))
}

/// The canonical-path check on Windows: the canonical path equals the path once both are
/// lowercased.
pub fn same_canonical(canonical: &str, path: &str) -> bool {
    canonical.to_lowercase() == path.to_lowercase()
}

/// The containment check of `DirectoryStore.target`: `relative(root, path)` neither climbs
/// (`..`) nor changes volume. Windows `relative` folds case; a path is inside when it equals
/// the root or continues it after a separator.
pub fn inside(root: &str, path: &str) -> bool {
    let (root, path) = (root.to_lowercase(), path.to_lowercase());
    path == root
        || path
            .strip_prefix(root.as_str())
            .is_some_and(|rest| root.ends_with(SEPARATOR) || rest.starts_with(SEPARATOR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_and_join() {
        assert!(lexical("C:\\") && lexical("c:\\a\\b") && lexical("C:\\a\\..."));
        for refused in [
            "C:",
            "C:a",
            "C:/a",
            "C:\\a\\",
            "C:\\a\\\\b",
            "C:\\a\\.",
            "\\\\?\\C:\\a",
        ] {
            assert!(!lexical(refused), "{refused}");
        }
        let walk: Vec<_> = ancestors("C:\\a\\b").collect();
        assert_eq!(
            walk,
            [
                ("C:\\a\\b", Some("b")),
                ("C:\\a", Some("a")),
                ("C:\\", None)
            ]
        );
        assert_eq!(join("C:\\", "a"), "C:\\a");
        assert_eq!(join("C:\\a", "b"), "C:\\a\\b");
        assert_eq!(basename("C:\\"), "");
        assert!(inside("C:\\Proj", "c:\\proj\\x") && inside("C:\\", "C:\\x"));
        assert!(!inside("C:\\a", "C:\\ab") && !inside("C:\\a", "D:\\a"));
    }
}
