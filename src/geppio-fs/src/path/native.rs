//! The drive paths a person picks (a project folder, a document, a destination) and the ones
//! the Explorer, search and the remembered project walk below them: pure string rules, no
//! access to the disk.
//!
//! An accepted path is drive-letter absolute (`X:\`), already normalized (resolving it leaves
//! it unchanged) and at most [`MAX_UNITS`] UTF-16 units, so network, device (`\\?\`, `\\.\`),
//! drive-relative and alternate-stream paths are refused. Its components are then checked
//! one by one with [`name::shown`](crate::name::shown) while their folders are inspected,
//! which is why these rules leave names alone. Case is preserved; only the canonical-path
//! comparison folds case ([`same_canonical`]), as on Windows. Unlike [`super::AbsPath`], a
//! path here may hold every name that exists and is shown.
use super::MAX_UNITS;
use crate::name::units;

/// The native separator.
pub const SEPARATOR: char = '\\';

/// The first check of a path: it is absolute, resolving it leaves it unchanged, it has at
/// most [`MAX_UNITS`] units and it starts with a drive letter and a backslash.
///
/// Resolving only rewrites what follows `X:\` when it contains a `/`, an empty component (a
/// doubled or trailing separator), or a `.`/`..` component.
pub fn lexical(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    let rest = &path[3..];
    units(path) <= MAX_UNITS
        && !rest.contains('/')
        && (rest.is_empty()
            || rest
                .split(SEPARATOR)
                .all(|part| !part.is_empty() && part != "." && part != ".."))
}

/// The volume root of a [`lexical`] path (`C:\`).
pub fn volume(path: &str) -> &str {
    &path[..3]
}

/// Whether a [`lexical`] path is its volume root.
pub fn is_volume(path: &str) -> bool {
    path.len() == 3
}

/// The folder of a [`lexical`] path; `None` at the volume root.
pub fn parent(path: &str) -> Option<&str> {
    if is_volume(path) {
        return None;
    }
    let at = path.rfind(SEPARATOR)?;
    Some(if at == 2 { &path[..3] } else { &path[..at] })
}

/// The last component of a [`lexical`] path; empty at the volume root.
pub fn basename(path: &str) -> &str {
    if is_volume(path) {
        ""
    } else {
        path.rfind(SEPARATOR).map_or(path, |at| &path[at + 1..])
    }
}

/// `name` inside the [`lexical`] folder `parent`, never normalized.
pub fn join(parent: &str, name: &str) -> String {
    let mut path = String::with_capacity(parent.len() + 1 + name.len());
    path.push_str(parent);
    if !parent.ends_with(SEPARATOR) {
        path.push(SEPARATOR);
    }
    path.push_str(name);
    path
}

/// The prefix every descendant of a [`lexical`] folder path starts with (the folder path,
/// plus a separator unless it already ends with one).
pub fn descendant_prefix(path: &str) -> String {
    if path.ends_with(SEPARATOR) {
        path.to_owned()
    } else {
        format!("{path}{SEPARATOR}")
    }
}

/// The lexical ancestors an inspection walks: the path itself, each folder, and finally the
/// volume root, with the component the walk checks (`None` at the volume).
pub fn ancestors(path: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    std::iter::successors(Some(path), |current| parent(current))
        .map(|current| (current, (!is_volume(current)).then(|| basename(current))))
}

/// The form in which two paths are compared, lowercased: for a path that is compared with many.
pub fn compared(path: &str) -> String {
    path.to_lowercase()
}

/// Whether the canonical path equals the path once both are lowercased.
pub fn same_canonical(canonical: &str, path: &str) -> bool {
    compared(canonical) == compared(path)
}

/// Whether `path` lies inside `root` (or is it): it neither climbs out nor changes volume,
/// comparing without regard to case; a path is inside when it equals the root or continues
/// it after a separator.
pub fn inside(root: &str, path: &str) -> bool {
    let (root, path) = (root.to_lowercase(), path.to_lowercase());
    path == root
        || path
            .strip_prefix(root.as_str())
            .is_some_and(|rest| root.ends_with(SEPARATOR) || rest.starts_with(SEPARATOR))
}

/// The names from `root` to `path` (case-insensitive containment), or `None` outside it.
pub fn names_below(root: &str, path: &str) -> Option<Vec<String>> {
    let root = root.trim_end_matches('\\');
    // Compared on the same byte span (never sliced off a character boundary).
    let head = path.get(..root.len())?;
    if head.to_lowercase() != root.to_lowercase() {
        return None;
    }
    let rest = path.get(root.len()..)?.strip_prefix('\\')?;
    let names: Vec<String> = rest.split('\\').map(str::to_owned).collect();
    (!names.is_empty() && names.iter().all(|n| !n.is_empty())).then_some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_below_a_folder() {
        assert_eq!(
            names_below(r"C:\Proj", r"c:\proj\src\a.ts"),
            Some(vec!["src".to_owned(), "a.ts".to_owned()])
        );
        assert_eq!(names_below(r"C:\Proj", r"C:\Project\a.ts"), None);
        // Case variants of different UTF-8 lengths never slice off a character boundary.
        assert_eq!(names_below("C:\\K", "C:\\\u{212A}\\a.txt"), None);
        assert_eq!(names_below("C:\\\u{212A}", "C:\\k\\a.txt"), None);
        assert_eq!(names_below(r"C:\Proj", r"C:\Proj"), None);
    }

    #[test]
    fn walk_and_join() {
        assert!(lexical(r"C:\") && lexical(r"c:\a\b") && lexical(r"C:\a\..."));
        for refused in [
            "C:",
            "C:a",
            "C:/a",
            r"C:\a\",
            r"C:\a\\b",
            r"C:\a\.",
            r"\\?\C:\a",
        ] {
            assert!(!lexical(refused), "{refused}");
        }
        assert!(lexical(&format!(r"C:\{}", "a".repeat(MAX_UNITS - 3))));
        assert!(!lexical(&format!(r"C:\{}", "a".repeat(MAX_UNITS - 2))));
        let walk: Vec<_> = ancestors(r"C:\a\b").collect();
        assert_eq!(
            walk,
            [(r"C:\a\b", Some("b")), (r"C:\a", Some("a")), (r"C:\", None)]
        );
        assert_eq!(join(r"C:\", "a"), r"C:\a");
        assert_eq!(join(r"C:\a", "b"), r"C:\a\b");
        assert_eq!(basename(r"C:\"), "");
        assert!(inside(r"C:\Proj", r"c:\proj\x") && inside(r"C:\", r"C:\x"));
        assert!(!inside(r"C:\a", r"C:\ab") && !inside(r"C:\a", r"D:\a"));
        // Names stay as they are: a path may hold any shown name.
        assert!(lexical(r"C:\proj\conin$\con .txt"));
    }
}
