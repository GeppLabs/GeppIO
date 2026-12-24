//! Reading a folder, and telling what it holds from what the grant held for it. A listing is
//! made in this one way, whoever asks: an operation, which has the grant
//! ([`super::DirectoryStore::list`]), and a look, which has not ([`super::Look`]).

use std::collections::{HashMap, HashSet};

use geppio_fs::path::native as paths;

use super::held::{Folder, Holds};
use super::inspect::{Evidence, ExplorerFs, Flow, inspect};
use crate::explorer::identity::FileId;
use crate::explorer::limits::ExplorerError;
use crate::explorer::listing::{Admit, admit, classify};
use crate::explorer::name::EntryName;
use crate::explorer::{ExplorerNode, NodeId, NodeKind};
use crate::host::Expect;

/// What a grant may hold in all.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    pub(super) nodes: usize,
    pub(super) bytes: usize,
}

impl Limits {
    /// The refusal of a grant that would hold `held` in all: past the ceiling
    /// ([`ExplorerError::Limit`]) or past the byte budget ([`ExplorerError::Size`]).
    pub(super) fn past(self, held: Holds) -> Option<ExplorerError> {
        if held.nodes > self.nodes {
            Some(ExplorerError::Limit)
        } else if held.bytes > self.bytes {
            Some(ExplorerError::Size)
        } else {
            None
        }
    }
}

/// The object at `path` is still the one whose identity chain is `chain`: the path is inspected
/// whole at each call, and nothing is taken from an earlier one.
pub(super) fn verify(
    (path, chain): (&str, &str),
    expect: Expect,
    fs: &mut impl ExplorerFs,
) -> Result<(), ExplorerError> {
    if inspect(path, expect, fs)?.chain == chain {
        Ok(())
    } else {
        Err(ExplorerError::Stale)
    }
}

/// An entry admitted while its folder lists. Nothing of it joins the grant before the grant
/// takes the listing, so a stopped or refused one leaves nothing behind.
struct Entry {
    name: EntryName,
    identity: FileId,
    kind: NodeKind,
}

/// What a folder held while it was read, in the order it named its entries.
pub(super) struct Reading(Vec<Entry>);

/// Reads folder `at`, just verified, in pages of `page` admitted entries: the grant holds
/// `outside` besides what the folder holds, and may hold `limits` in all. `inspected` goes on by
/// one for each entry inspected, also when the reading is then refused or stopped. The folder is
/// to be verified again before anything is taken from what was read.
pub(super) fn read(
    at: &Evidence,
    (limits, outside): (Limits, Holds),
    page: usize,
    inspected: &mut u64,
    fs: &mut impl ExplorerFs,
) -> Result<Reading, ExplorerError> {
    // The identity just checked: the folder opened to list is held to the same one.
    let expected = FileId::first_of(&at.chain).ok_or(ExplorerError::Stale)?;
    // The listing replaces what the folder holds: what is held outside it stays, and each
    // admitted entry is one more node.
    let mut held = outside;
    let mut entries: Vec<Entry> = Vec::new();
    let mut child = paths::descendant_prefix(&at.path);
    let base = child.len();
    let mut dir = fs.open_dir(&at.path, expected)?;
    while let Some(entry) = fs.next_entry(&mut dir) {
        let raw = entry?;
        let Admit::Inspect(name) = admit(&raw)? else {
            continue;
        };
        child.truncate(base);
        child.push_str(name);
        // An entry gone since its folder named it is skipped; a stop is never swallowed.
        let Some(stat) = fs.lstat_entry(&mut dir, &child)? else {
            continue;
        };
        *inspected += 1;
        held = held.and(Holds::one(name));
        entries.push(Entry {
            name: name.into(),
            kind: classify(stat.kind, stat.links),
            identity: stat.identity,
        });
        if entries.len().is_multiple_of(page) {
            at_page(limits.past(held), entries.len(), fs)?;
        }
    }
    if !entries.len().is_multiple_of(page) {
        at_page(limits.past(held), entries.len(), fs)?;
    }
    Ok(Reading(entries))
}

/// The end of a page of a listing: refused when what it would hold is `past` a limit, else
/// the host hears the page and may stop the listing.
fn at_page(
    past: Option<ExplorerError>,
    admitted: usize,
    fs: &mut impl ExplorerFs,
) -> Result<(), ExplorerError> {
    if let Some(refusal) = past {
        return Err(refusal);
    }
    match fs.page(admitted) {
        Flow::Continue => Ok(()),
        Flow::Stop => Err(ExplorerError::Canceled),
    }
}

/// A folder's children as it was read, in the order of the reading, each with its identity.
pub(super) struct Children {
    pub(super) nodes: Vec<(ExplorerNode, FileId)>,
    /// How many of them are held as they are.
    pub(super) kept: usize,
}

impl Reading {
    /// How many entries were read.
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    /// What was read as the children of the folder that `held` was listed for: an entry with
    /// the name, the identity and the kind of a child held is that child, and any other is a new
    /// one, whose id `fresh` gives for its place in the reading. Refused when an entry is named
    /// twice: a folder names each one once, and a file system that does otherwise (a share, a
    /// file system of another program) is not trusted with the folder.
    pub(super) fn children(
        self,
        held: Option<&Folder>,
        mut fresh: impl FnMut(u64) -> NodeId,
    ) -> Result<Children, ExplorerError> {
        let mut names: HashSet<&str> = HashSet::with_capacity(self.len());
        if !self.0.iter().all(|entry| names.insert(&entry.name)) {
            return Err(ExplorerError::Unsupported);
        }
        drop(names);
        let before = held.map_or(0, |folder| folder.listing().len());
        let mut old: HashMap<&str, (&ExplorerNode, FileId)> = HashMap::with_capacity(before);
        let children = held.into_iter().flat_map(Folder::children);
        old.extend(children.map(|(node, frozen)| (&*node.name, (node, frozen))));
        let mut nodes = Vec::with_capacity(self.len());
        let mut kept = 0;
        for (n, entry) in (0_u64..).zip(self.0) {
            let Entry {
                name,
                identity,
                kind,
            } = entry;
            let same = old
                .get(name.as_str())
                .filter(|(node, frozen)| *frozen == identity && node.kind == kind);
            let node = match same {
                Some((node, _)) => {
                    kept += 1;
                    (*node).clone()
                }
                None => ExplorerNode {
                    id: fresh(n),
                    name,
                    kind,
                },
            };
            nodes.push((node, identity));
        }
        Ok(Children { nodes, kept })
    }
}
