//! When the folders that show are looked at again. Pure: the host says which folders show, what
//! it heard of them and what time it is; it looks at the ones it is given
//! ([`DirectoryStore::look`](super::DirectoryStore::look)) and says what came of it.
//!
//! - A folder that was heard of is due [`GATHER`] after the first notice, whatever comes after
//!   it, so a program that never stops cannot put it off. One that starts to show is due without
//!   a notice: what happened there before is found by looking.
//! - One go looks at as many of the folders that are ready as it has time for. The ones that it
//!   passes by come first in the next one ([`Follow::passed`]), so none waits for ever.
//! - What costs time is followed by a rest in proportion to it: a listing, for its folder, and a
//!   change of the tree, for every folder ([`SHARE`]). So a build that writes all the time takes
//!   a small share of a processor and of the interface's thread, whatever the size of the
//!   folder. A rest begins after the cost, never with a notice: the first change after a quiet
//!   time waits for nothing but [`GATHER`].
//! - Looks made in one go are followed by a rest of every folder as long as they took, a
//!   [`PAUSE`] at most ([`Follow::worked`]): however many folders another program writes in,
//!   looking at them takes about half of one processor at most. It can take more only while
//!   several folders so large that one look takes longer than a [`PAUSE`] keep changing.
//! - A refusal that may pass is told only when another look, [`PROVE`] later, is refused too.
//! - When nothing was heard nothing is due, and the host needs no timer.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use super::store::Refusal;
use super::{Names, NodeId};

/// Milliseconds of a clock that never goes back.
pub type Millis = u64;

/// How long a folder's notices are gathered before it is looked at. A program that writes a file
/// makes several changes at once, and the time of a folder is trusted only when it is no longer
/// recent ([`super::Changed::settled`]): after this wait one listing proves it.
pub const GATHER: Millis = 150;
/// The least time between two changes of the tree: at most four a second, which a person can
/// still read.
pub const APART: Millis = 250;
/// A rest is this many times what was spent: about a tenth of the time goes to the work, at most,
/// until the work takes longer than a tenth of [`LONGEST`].
pub const SHARE: Millis = 10;
/// The longest rest. The clock goes on while the machine sleeps, and that may be in the middle of
/// a listing: a folder is never left alone for long because of it.
pub const LONGEST: Millis = 30_000;
/// The longest rest of every folder after the looks of one go. Only a look at a very large folder
/// takes longer, and that folder rests by itself ([`SHARE`]).
pub const PAUSE: Millis = 1_000;
/// How long after one look, in one go, no other folder is begun: the ones that are ready show
/// first.
pub const TURN: Millis = 250;
/// What one go found already does not wait for a folder of more entries than this, which take
/// about a tenth of a second: that folder is left to the next go.
pub const LARGE: usize = 10_000;
/// How many folders one go is about at most: the host asks the grant about each of them on the
/// interface's thread.
pub const MOST: usize = 200;
/// How much later a refusal that may pass has to be found again to be told.
pub const PROVE: Millis = 1_000;

/// One folder that shows.
#[derive(Debug, Default)]
struct Folder {
    /// When it is to be looked at, and what was heard about its entries until then.
    due: Option<Millis>,
    heard: Names,
    /// It is being looked at, for these.
    asked: Option<Names>,
    /// How many goes passed it by since it was last looked at.
    passed: u32,
    /// It is not looked at before this.
    rests: Millis,
    /// When a refusal that may pass was first found, until the folder can be read again.
    refused: Option<Millis>,
}

impl Folder {
    /// It is to be looked at then, if not sooner.
    fn wait(&mut self, until: Millis) {
        self.due = Some(self.due.map_or(until, |due| due.min(until)));
    }
}

/// The folders that show and when each is looked at.
#[derive(Debug, Default)]
pub struct Follow {
    folders: BTreeMap<NodeId, Folder>,
    /// No folder is looked at before this: the tree changed, or some were looked at.
    rests: Millis,
}

/// The time a rest ends when it begins at `now`, after `took` was spent.
fn rest(now: Millis, took: Millis) -> Millis {
    now + took.saturating_mul(SHARE).min(LONGEST)
}

impl Follow {
    /// The folders that show from now on are `shown`: those that did not until now are due at
    /// `due`, if they are, and nothing is known any more of one that shows no more.
    pub fn show<T>(&mut self, shown: &HashMap<NodeId, T>, due: Option<Millis>) {
        self.folders.retain(|id, _| shown.contains_key(id));
        for id in shown.keys() {
            let new = || Folder {
                due,
                ..Folder::default()
            };
            self.folders.entry(*id).or_insert_with(new);
        }
    }

    /// Entries of folder `id` came or went, `names` if they are known.
    pub fn hear(&mut self, id: NodeId, names: Names, now: Millis) {
        if let Some(folder) = self.folders.get_mut(&id) {
            folder.heard.extend(names);
            folder.wait(now + GATHER);
        }
    }

    /// Every folder is to be looked at now, whatever was heard; with `only`, that one, and the
    /// ones whose refusal may have passed: no notice tells that a folder can be read again.
    pub fn look(&mut self, only: Option<NodeId>, now: Millis) {
        for (id, folder) in &mut self.folders {
            if only.is_none_or(|only| only == *id) || folder.refused.is_some() {
                folder.wait(now);
            }
        }
    }

    /// When the next look may begin, if there is one to make.
    pub fn due(&self) -> Option<Millis> {
        let waiting = self.folders.values().filter(|one| one.asked.is_none());
        let next = waiting.filter_map(|one| Some(one.due?.max(one.rests)));
        next.min().map(|at| at.max(self.rests))
    }

    /// Whether a folder is being looked at.
    pub fn is_looking(&self) -> bool {
        self.folders.values().any(|folder| folder.asked.is_some())
    }

    /// Whether a folder is due or being looked at.
    pub fn is_busy(&self) -> bool {
        self.is_looking() || self.folders.values().any(|folder| folder.due.is_some())
    }

    /// The folders to look at now, each with what was heard about it: at most [`MOST`], the ones
    /// passed by most often first. The host says of each what came of it ([`Self::again`],
    /// [`Self::looked`]).
    pub fn begin(&mut self, now: Millis) -> Vec<(NodeId, Names)> {
        if now < self.rests {
            return Vec::new();
        }
        let is_ready = |folder: &Folder| {
            folder.asked.is_none() && folder.due.is_some_and(|due| due.max(folder.rests) <= now)
        };
        let ready = self.folders.iter_mut();
        let mut ready: Vec<(&NodeId, &mut Folder)> =
            ready.filter(|(_, folder)| is_ready(folder)).collect();
        ready.sort_by_key(|(_, folder)| Reverse(folder.passed));
        for (_, folder) in ready.split_off(ready.len().min(MOST)) {
            folder.passed += 1;
        }
        let begin = |(id, folder): (&NodeId, &mut Folder)| {
            folder.due = None;
            let names = std::mem::take(&mut folder.heard);
            folder.asked = Some(names.clone());
            (*id, names)
        };
        ready.into_iter().map(begin).collect()
    }

    /// How many goes passed folder `id` by since it was last looked at: a go looks first at the
    /// ones passed by most often.
    pub fn passed(&self, id: NodeId) -> u32 {
        self.folders.get(&id).map_or(0, |folder| folder.passed)
    }

    /// Folder `id` was not looked at, or what was found is of no use: it is to be looked at now,
    /// for what was heard before as well.
    pub fn again(&mut self, id: NodeId, now: Millis) {
        if let Some(folder) = self.folders.get_mut(&id) {
            folder.passed += 1;
            let later = std::mem::take(&mut folder.heard);
            folder.heard = folder.asked.take().unwrap_or_default();
            folder.heard.extend(later);
            folder.wait(now);
        }
    }

    /// The look at folder `id` took `took`, away from the interface's thread, and its answer is
    /// here. `refusal`: why the folder could not be listed, if it could not. Returns whether that
    /// is to be told.
    pub fn looked(
        &mut self,
        id: NodeId,
        took: Millis,
        refusal: Option<Refusal>,
        now: Millis,
    ) -> bool {
        let Some(folder) = self.folders.get_mut(&id) else {
            return false;
        };
        folder.asked = None;
        folder.passed = 0;
        folder.rests = rest(now, took);
        if !refusal.is_some_and(|refusal| refusal.passing) {
            folder.refused = None;
            return refusal.is_some();
        }
        let first = *folder.refused.get_or_insert(now);
        let proven = now >= first + PROVE;
        if !proven {
            folder.wait(first + PROVE);
        }
        proven
    }

    /// The looks of one go ended, which took `took` in all, away from the interface's thread.
    pub fn worked(&mut self, took: Millis, now: Millis) {
        self.rests = self.rests.max(now + took.min(PAUSE));
    }

    /// The tree changed, which took the interface's thread `took`.
    pub fn changed(&mut self, took: Millis, now: Millis) {
        self.rests = self.rests.max(rest(now, took)).max(now + APART);
    }
}

#[cfg(test)]
mod tests;
