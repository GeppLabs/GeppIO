//! A look at one folder without the grant: does it still hold what the grant held for it, and
//! what if not. The question ([`Look`]) is made where the grant is, the disk is asked anywhere
//! else ([`Look::answer`]), and the grant takes the answer ([`DirectoryStore::adopt`]) without
//! asking the disk anything.
//!
//! - **It gives no authority.** All a question can do is to list the one folder it was made for,
//!   by the code that lists for the grant (`super::reading`): the folder's path is inspected
//!   whole and its identity chain compared before it is read and again after.
//! - The folder is listed unless it has the change time that the listing held for it is known as
//!   of. With that very time it is listed only when a name that was heard disagrees with that
//!   listing, or when more were heard than are kept ([`Names`]): a change made in the moment of an
//!   own write shares its time. That is all that a name does.
//! - An answer is about the listing in its question, which it keeps alive, so what the grant holds
//!   by then is compared by address ([`Folder::is`]). When an operation listed the folder, when the
//!   application wrote in it or another project was opened since, the answer is dropped.
//! - An entry the grant does not hold gets its id when the grant takes the answer, and an id never
//!   passes from one entry to another: what stands where an entry was is told beside it
//!   ([`Relisted::now`]).

use std::collections::HashMap;
use std::sync::Arc;

use super::DirectoryStore;
use super::held::{Folder, Holds};
use super::inspect::{Evidence, ExplorerFs, changed};
use super::reading::{Limits, read, verify};
use crate::explorer::identity::FileId;
use crate::explorer::limits::{DEPTH, ExplorerError, PAGE};
use crate::explorer::listed::{Listed, Rows, rows};
use crate::explorer::{ExplorerNode, Names, NodeId, NodeKind, sort};
use crate::host::Expect;

/// The folder a question is about, as the grant held it then.
#[derive(Debug)]
struct About {
    folder: NodeId,
    at: Evidence,
    /// Nothing when it was never listed: its first listing was refused.
    held: Option<Folder>,
    /// The last id the grant had issued.
    issued: u64,
}

/// A question about one folder ([`DirectoryStore::look`]).
#[derive(Debug)]
pub struct Look {
    about: About,
    /// What the grant may hold, and what it holds outside the folder.
    room: (Limits, Holds),
}

/// What a look found ([`Look::answer`]), for the grant that made the question.
#[derive(Debug)]
pub struct Found {
    about: About,
    what: What,
}

#[derive(Debug)]
enum What {
    /// What the listing held says, and the change time it is then known as of.
    Same(Option<u64>),
    Other(Box<Other>),
    Refused(Refusal),
}

/// Why a folder shows no new listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub error: ExplorerError,
    /// Another look may well find it gone: the system did not answer, or something else was in
    /// the folder's place, which the folder above it tells better.
    pub passing: bool,
}

/// What a folder holds, when it is not what was held for it.
#[derive(Debug)]
struct Other {
    listing: Listed,
    identities: Arc<[FileId]>,
    as_of: Option<u64>,
    /// The children that went and the ones that came, themselves alone.
    went: Holds,
    came: Holds,
    /// How many ids the ones that came have.
    fresh: u64,
    /// What stands now where a child that went was: its id, ascending, the place of the other
    /// in the listing and how far it is the same.
    same: Vec<(NodeId, usize, SameAs)>,
    rows: Rows,
}

/// How far an entry stands for one that went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameAs {
    /// It has its name and its kind: whatever was asked of the other by its name goes on with it.
    Name,
    /// It is the other under another name, or has its name and another kind: it takes the
    /// selection, and nothing that was to be done with the other.
    Row,
}

/// What the grant did with an answer ([`DirectoryStore::adopt`]). Each names the folder.
#[derive(Debug)]
pub enum Adopted {
    /// It holds what the grant held for it.
    Same(NodeId),
    /// The grant holds something else by now: the folder is to be looked at again, if it is
    /// still held. The answer comes back, for the host to free it where that may take time.
    Again(Found),
    /// It has another listing.
    Listed(Relisted),
    /// It could not be listed. The grant holds what it held.
    Refused(Refused),
}

/// A folder that has no new listing, and why.
#[derive(Debug)]
pub struct Refused {
    pub folder: NodeId,
    pub refusal: Refusal,
    /// What it holds, when the grant has no room for that: the host drops it where freeing it may
    /// take time.
    _found: Option<Folder>,
}

/// A folder's new listing, as the grant holds it.
#[derive(Debug)]
pub struct Relisted {
    pub folder: NodeId,
    pub listing: Arc<Listed>,
    /// What the grant held for the folder until then: the host drops it where freeing it may take
    /// time.
    _before: Option<Folder>,
    /// How the rows of the one became those of the other.
    pub rows: Rows,
    same: Vec<(NodeId, usize, SameAs)>,
}

impl Relisted {
    /// What the new listing has where child `id` was, which went.
    pub fn now(&self, id: NodeId) -> Option<(NodeId, SameAs)> {
        let found = self.same.binary_search_by_key(&id, |(old, _, _)| *old);
        let (_, at, same) = self.same[found.ok()?];
        Some((self.listing.get(at)?.id, same))
    }
}

impl DirectoryStore {
    /// The question whether folder `id` still holds what is held for it. Nothing when it is not a
    /// folder held by the current root, or is too deep to be listed.
    pub fn look(&self, root: NodeId, id: NodeId) -> Option<Look> {
        let folder = self.reach(root, id).ok()?;
        if folder.kind() != NodeKind::Directory || folder.depth() >= DEPTH {
            return None;
        }
        let about = About {
            folder: id,
            at: folder.into_evidence(),
            held: self.held.listed(id).cloned(),
            issued: self.issued,
        };
        Some(Look {
            about,
            room: (self.limits(), self.outside(id).ok()?),
        })
    }

    /// Takes the answer of a look when the grant still holds what its question was made from.
    /// New entries get their ids now. Everything that can refuse comes before the first change.
    pub fn adopt(&mut self, found: Found) -> Adopted {
        let id = found.folder();
        if found.is_canceled() || !self.still(&found.about) {
            return Adopted::Again(found);
        }
        let Found { about, what } = found;
        let refused = |refusal, found| {
            Adopted::Refused(Refused {
                folder: id,
                refusal,
                _found: found,
            })
        };
        match what {
            What::Refused(refusal) => refused(refusal, None),
            What::Same(as_of) => {
                self.held.unchanged(id, as_of);
                Adopted::Same(id)
            }
            What::Other(other) => match self.take(&about, *other) {
                Ok((listing, rows, same)) => Adopted::Listed(Relisted {
                    folder: id,
                    listing,
                    _before: about.held,
                    rows,
                    same,
                }),
                Err((error, found)) => {
                    let passing = false;
                    refused(Refusal { error, passing }, Some(found))
                }
            },
        }
    }
}

/// A folder's new listing in the grant, how its rows changed and what stands for what went.
type Taken = (Arc<Listed>, Rows, Vec<(NodeId, usize, SameAs)>);

impl DirectoryStore {
    /// Whether the grant still holds what a question was made from. A folder that was not listed
    /// is known by its path and its chain. Another grant issues the same ids: one that issued
    /// fewer than the one that was asked is not that one.
    fn still(&self, about: &About) -> bool {
        let same = match (self.held.listed(about.folder), &about.held) {
            (Some(now), Some(then)) => now.is(then),
            (None, None) => {
                let (at, folder) = (&about.at, self.held.node(about.folder));
                folder.is_some_and(|it| it.is(&at.path, &at.chain, NodeKind::Directory))
            }
            _ => false,
        };
        same && about.issued <= self.issued
    }

    /// Puts what a look found in the place of the listing of the folder it was `about`, which is
    /// still the one held ([`Self::still`]).
    fn take(&mut self, about: &About, other: Other) -> Result<Taken, (ExplorerError, Folder)> {
        let Other {
            mut listing,
            identities,
            as_of,
            went,
            came,
            fresh,
            same,
            rows,
        } = other;
        let id = about.folder;
        // The grant issued ids since the question: the new entries take the ones that follow.
        let moved = listing.renumber(about.issued, self.issued - about.issued);
        let folder = self
            .held
            .relisted(id, (listing, identities), (went, came), as_of);
        let listing = self.put(id, folder)?;
        self.issued += fresh;
        self.visit(moved);
        Ok((listing, rows, same))
    }
}

impl Found {
    /// The folder it is about.
    pub fn folder(&self) -> NodeId {
        self.about.folder
    }

    /// Whether the look was stopped before it knew.
    fn is_canceled(&self) -> bool {
        matches!(&self.what, What::Refused(refusal) if refusal.error == ExplorerError::Canceled)
    }
}

impl Look {
    /// The folder it is about.
    pub fn folder(&self) -> NodeId {
        self.about.folder
    }

    /// How many entries were held for the folder: what a listing of it costs, more or less.
    pub fn entries(&self) -> usize {
        let held = self.about.held.as_ref();
        held.map_or(0, |folder| folder.listing().len())
    }

    /// Asks the disk, where it may wait. `names` is what was heard about the folder's entries
    /// since the last look at it.
    pub fn answer(self, names: &Names, fs: &mut impl ExplorerFs) -> Found {
        let what = self.found(names, fs).unwrap_or_else(What::Refused);
        Found {
            about: self.about,
            what,
        }
    }

    fn found(&self, names: &Names, fs: &mut impl ExplorerFs) -> Result<What, Refusal> {
        // What the way to the folder is, the folders above it tell better.
        let elsewhere = |error| Refusal {
            error,
            passing: true,
        };
        let refused = |error| Refusal {
            error,
            passing: matches!(error, ExplorerError::Stale | ExplorerError::Unavailable),
        };
        let at = &self.about.at;
        let place = (at.path.as_str(), at.chain.as_str());
        verify(place, Expect::Directory, fs).map_err(elsewhere)?;
        // Read before the first entry, and compared with the time that the listing is known as of,
        // which was settled then: nothing changed since.
        let now = changed(place.0, place.1, fs);
        let held = self.about.held.as_ref();
        if let Some(folder) = held
            && let Some(as_of) = folder.as_of()
            && now.is_some_and(|now| now.at == as_of)
            && names.agree(folder.listing())
        {
            return Ok(What::Same(Some(as_of)));
        }
        let as_of = now.filter(|now| now.settled).map(|now| now.at);
        let read = read(at, self.room, PAGE, &mut 0, fs).map_err(refused)?;
        verify(place, Expect::Directory, fs).map_err(elsewhere)?;
        // The new entries follow the last id issued, one after the other: one run of ids.
        let issued = self.about.issued;
        let mut last = issued;
        let fresh = |_| {
            last += 1;
            NodeId(last)
        };
        let children = read.children(held, fresh).map_err(refused)?;
        let kept = children.kept;
        if held.is_some_and(|folder| folder.listing().len() == kept) && children.nodes.len() == kept
        {
            return Ok(What::Same(as_of));
        }
        let fresh = last - issued;
        let other = Other::of(children.nodes, held, (issued, fresh), as_of);
        Ok(What::Other(Box::new(other)))
    }
}

impl Other {
    /// The folder that `held` was listed for, which now has `children`, each with its identity:
    /// those with one of the `fresh` ids that follow `issued` are new.
    fn of(
        mut children: Vec<(ExplorerNode, FileId)>,
        held: Option<&Folder>,
        (issued, fresh): (u64, u64),
        as_of: Option<u64>,
    ) -> Self {
        sort::sort_by_name(&mut children, |(node, _)| (&node.name, node.kind));
        let (nodes, identities): (Vec<ExplorerNode>, Vec<FileId>) = children.into_iter().unzip();
        let listing = Listed::new(nodes);
        let came = listing.past(issued);
        let mut names: HashMap<&str, usize> = HashMap::with_capacity(came.len());
        let mut indexes: HashMap<(u64, u64), usize> = HashMap::with_capacity(came.len());
        for at in came.clone() {
            names.insert(&listing[at].name, at);
            let identity = identities[at];
            if identity.is_indexed() {
                indexes.insert((identity.volume, identity.index), at);
            }
        }
        let holds = |all: Holds, node: &ExplorerNode| all.and(Holds::one(&node.name));
        let arrived = came.map(|at| &listing[at]).fold(Holds::default(), holds);
        let (mut went, mut same) = (Holds::default(), Vec::new());
        for gone in held.into_iter().flat_map(|held| held.without(&listing)) {
            let (node, identity) = gone;
            went = holds(went, node);
            if let Some(&at) = names.get(&*node.name) {
                // An entry that the system gives no access to is known by its name alone, and
                // nothing can be done with it.
                let alike = listing[at].kind == node.kind && node.kind != NodeKind::Unavailable;
                let how = if alike { SameAs::Name } else { SameAs::Row };
                same.push((node.id, at, how));
            } else if let Some(&at) = indexes.get(&(identity.volume, identity.index)) {
                same.push((node.id, at, SameAs::Row));
            }
        }
        let rows = held.map_or(Rows::Many, |held| rows(held.listing(), &listing));
        Self {
            identities: identities.into(),
            listing,
            as_of,
            went,
            came: arrived,
            fresh,
            same,
            rows,
        }
    }
}
