//! The per-entry listing rules of `DirectoryStore.list`, independent of the grant: which
//! enumerated names are skipped, inspected or refuse the whole listing, how an `lstat`
//! result is shown, and the sorted result. A folder may hold any number of entries; the
//! grant bounds the total it holds ([`super::limits::TOTAL`]).
//!
//! Enumeration uses `opendir` and stops at the first refusal, so the host
//! should call [`admit`] before each `lstat`. [`accept`] applies the same rules to an
//! already enumerated and classified directory.

use super::identity::FileId;
use super::limits::ExplorerError;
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
    /// An entry that the system gives no access to ([`Stat::REFUSED`]).
    Refused,
}

/// One `lstat` result. `identity` is the host's stable native identity of the object; it must
/// change when a path is replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub kind: StatKind,
    /// Hard link count (`nlink`): a file with more than one is blocked.
    pub links: u64,
    pub identity: FileId,
}

impl Stat {
    /// What a listing is told of an entry that the system gives no access to: its folder names
    /// it, and nothing else is known.
    pub const REFUSED: Self = Self {
        kind: StatKind::Refused,
        links: 0,
        identity: FileId::UNTOLD,
    };
}

/// How a listing shows an `lstat` result: a directory, a file with exactly one link, an entry
/// that the system gives no access to, or a blocked one.
pub fn classify(kind: StatKind, links: u64) -> NodeKind {
    match kind {
        StatKind::Directory => NodeKind::Directory,
        StatKind::File if links == 1 => NodeKind::File,
        StatKind::Refused => NodeKind::Unavailable,
        _ => NodeKind::Blocked,
    }
}

/// The decision for the next enumerated name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit<'a> {
    /// `.git` in any case (directory, file or link): hidden, never inspected.
    Skip,
    /// A visible entry: `lstat` it and add it.
    Inspect(&'a str),
}

/// The rule for the next enumerated name: [`Admit::Skip`] for `.git`, `Err(Unsupported)` for
/// a name that is not [`names::shown`] (refusing the whole listing rather than hiding it).
pub fn admit(name: &ListedName) -> Result<Admit<'_>, ExplorerError> {
    if name.as_str().is_some_and(names::is_git) {
        return Ok(Admit::Skip);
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

/// Sorts listed entries.
pub fn finish(mut entries: Vec<Entry>) -> Vec<Entry> {
    sort::sort_by_name(&mut entries, |entry| (entry.name.as_str(), entry.kind));
    entries
}

/// The listing of one enumerated directory, in enumeration order, each name with the kind
/// its `lstat` would show: the accepted, sorted entries or the refusal.
pub fn accept(
    raw: impl IntoIterator<Item = (ListedName, NodeKind)>,
) -> Result<Vec<Entry>, ExplorerError> {
    let mut entries = Vec::new();
    for (name, kind) in raw {
        if let Admit::Inspect(name) = admit(&name)? {
            entries.push(Entry {
                name: name.to_owned(),
                kind,
            });
        }
    }
    Ok(finish(entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_is_skipped_and_any_number_of_entries_is_accepted() {
        let text = |name: &str| ListedName::Text(name.to_owned());
        let mut raw = vec![(text(".GIT"), NodeKind::Directory)];
        raw.extend((0..20_000).map(|i| (text(&format!("f{i}")), NodeKind::File)));
        assert_eq!(accept(raw.clone()).map(|e| e.len()), Ok(20_000));
        raw.push((text("CON"), NodeKind::File));
        assert_eq!(accept(raw), Err(ExplorerError::Unsupported));
        assert_eq!(
            accept([(ListedName::Invalid, NodeKind::File)]),
            Err(ExplorerError::Unsupported)
        );
        assert_eq!(classify(StatKind::File, 2), NodeKind::Blocked);
        assert_eq!(classify(StatKind::Link, 1), NodeKind::Blocked);
        let refused = Stat::REFUSED;
        assert_eq!(classify(refused.kind, refused.links), NodeKind::Unavailable);
    }
}
