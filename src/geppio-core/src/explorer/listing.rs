//! The per-entry listing rules of `DirectoryStore.list`, independent of the grant: which
//! enumerated names are skipped, inspected or refuse the whole listing, how an `lstat`
//! result is shown, and the sorted, byte-bounded result.
//!
//! Enumeration uses `opendir` and stops at the first refusal, so the host
//! should call [`admit`] before each `lstat`. [`accept`] applies the same rules to an
//! already enumerated and classified directory.

use super::limits::{self, ENTRIES, ExplorerError};
use super::{NodeKind, sort};
use geppio_fs::name::{self as names, ListedName};

/// What `lstat` (never following links) found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatKind {
    Directory,
    File,
    /// A symbolic link or another redirecting reparse point: on
    /// Windows, junctions and mount points too.
    Link,
    /// Anything else (device, socket, FIFO...).
    Other,
}

/// One `lstat` result. `identity` is the host's stable native identity of the object (for
/// example device, inode and birth time); it must change when a path is replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    pub kind: StatKind,
    /// Hard link count (`nlink`): a file with more than one is blocked.
    pub links: u64,
    pub identity: String,
}

/// How a listing shows an `lstat` result: a directory, a file with exactly one link, or a
/// blocked entry.
pub fn classify(kind: StatKind, links: u64) -> NodeKind {
    match kind {
        StatKind::Directory => NodeKind::Directory,
        StatKind::File if links == 1 => NodeKind::File,
        _ => NodeKind::Blocked,
    }
}

/// The decision for the next enumerated name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit<'a> {
    /// `.git` in any case (directory, file or link): hidden before every budget, never
    /// inspected.
    Skip,
    /// A visible entry: `lstat` it and add it.
    Inspect(&'a str),
}

/// The rule for the next enumerated name when `accepted` entries are already listed:
/// [`Admit::Skip`] for `.git`, `Err(Limit)` once [`ENTRIES`] are listed, `Err(Unsupported)`
/// for a name that is not [`names::shown`] (refusing the whole listing rather than hiding it).
pub fn admit(accepted: usize, name: &ListedName) -> Result<Admit<'_>, ExplorerError> {
    if name.as_str().is_some_and(names::is_git) {
        return Ok(Admit::Skip);
    }
    if accepted >= ENTRIES {
        return Err(ExplorerError::Limit);
    }
    match name.as_str() {
        Some(text) if names::shown(text).is_ok() => Ok(Admit::Inspect(text)),
        _ => Err(ExplorerError::Unsupported),
    }
}

/// One visible listed entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: NodeKind,
}

/// Sorts listed entries and applies the serialized-children budget.
pub fn finish(mut entries: Vec<Entry>) -> Result<Vec<Entry>, ExplorerError> {
    sort::sort_by_name(&mut entries, |entry| (entry.name.as_str(), entry.kind));
    limits::within_bytes(
        entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.kind)),
    )?;
    Ok(entries)
}

/// The listing of one enumerated directory, in enumeration order, each name with the kind
/// its `lstat` would show: the accepted, sorted entries or the refusal.
pub fn accept(
    raw: impl IntoIterator<Item = (ListedName, NodeKind)>,
) -> Result<Vec<Entry>, ExplorerError> {
    let mut entries = Vec::new();
    for (name, kind) in raw {
        if let Admit::Inspect(name) = admit(entries.len(), &name)? {
            entries.push(Entry {
                name: name.to_owned(),
                kind,
            });
        }
    }
    finish(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_is_skipped_before_the_count() {
        let text = |name: &str| ListedName::Text(name.to_owned());
        let mut raw = vec![(text(".GIT"), NodeKind::Directory)];
        raw.extend((0..ENTRIES).map(|i| (text(&format!("f{i}")), NodeKind::File)));
        assert_eq!(accept(raw.clone()).map(|e| e.len()), Ok(ENTRIES));
        raw.push((text("CON"), NodeKind::File));
        assert_eq!(accept(raw), Err(ExplorerError::Limit));
        assert_eq!(
            accept([(ListedName::Invalid, NodeKind::File)]),
            Err(ExplorerError::Unsupported)
        );
        assert_eq!(classify(StatKind::File, 2), NodeKind::Blocked);
        assert_eq!(classify(StatKind::Link, 1), NodeKind::Blocked);
    }
}
