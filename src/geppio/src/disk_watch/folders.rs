//! What a watch hears for the Explorer's tree: that entries came or went in a folder whose
//! entries show.
//!
//! - Such a folder is known by its path below the watched one, compared as the system compares
//!   names. What happens in any other folder, a folded one and `.git` included, ends here, on the
//!   watch's thread: a build that writes there wakes nothing.
//! - What changes inside a file says nothing of the entries of its folder.
//! - A few names go with the folder ([`Names`]), and can only ask for a closer look there.
//! - A folder reported by short names can be several ones. Each is told, and without the name: the
//!   one it is has another change time by then, and the others are not listed for a name that was
//!   never theirs.

use std::collections::HashMap;
use std::sync::Arc;

use geppio_core::explorer::{Names, NodeId};
use geppio_fs::name::is_git;
use geppio_platform::watch::{Change, What};

use super::paths::{Below, Reported};

/// A folder whose entries show.
pub(super) struct Shown {
    pub(super) folder: NodeId,
    at: Below,
}

/// `folders`, each with its path below the watched one, by the length of the paths.
pub(super) fn shown(folders: &HashMap<NodeId, String>) -> Arc<[Shown]> {
    let one = |(folder, path): (&NodeId, &String)| Shown {
        folder: *folder,
        at: Below::new(path),
    };
    let mut shown: Vec<Shown> = folders.iter().map(one).collect();
    shown.sort_unstable_by_key(|one| (one.at.units, one.folder));
    shown.into()
}

/// The folders of `shown` where entries came or went, from the changes heard one by one.
pub(super) struct Heard<'s, 'c> {
    shown: &'s [Shown],
    folders: HashMap<NodeId, Names>,
    /// Each folder that a change named, as it was reported, and which one it is: a program that
    /// writes many files names few folders many times.
    known: HashMap<&'c str, At>,
}

impl<'s, 'c> Heard<'s, 'c> {
    pub(super) fn of(shown: &'s [Shown]) -> Self {
        Self {
            shown,
            folders: HashMap::new(),
            known: HashMap::new(),
        }
    }

    pub(super) fn hear(&mut self, change: &Change<'c>) {
        let there = match change.what {
            What::Added | What::RenamedTo => true,
            What::Removed | What::RenamedFrom => false,
            What::Modified => return,
        };
        let path: &'c str = change.path;
        let (folder, name) = path.rsplit_once('\\').unwrap_or(("", path));
        if is_git(name) {
            return;
        }
        let at = self.known.entry(folder);
        let at = at.or_insert_with(|| At::of(folder, self.shown));
        for id in &at.folders {
            let names = self.folders.entry(*id).or_default();
            if at.sure {
                names.hear(name, there);
            }
        }
    }

    /// Each folder, with what was said of its entries.
    pub(super) fn folders(self) -> HashMap<NodeId, Names> {
        self.folders
    }
}

/// The folders of those that show that a reported path is.
struct At {
    /// None or one; when the path has short names, every one that it can be.
    folders: Vec<NodeId>,
    /// It is that one.
    sure: bool,
}

impl At {
    fn of(path: &str, shown: &[Shown]) -> Self {
        let path = Reported::new(path);
        // They are in the order of their lengths, which only a short name leaves unknown.
        let same_length = if path.is_short {
            shown
        } else {
            let first = shown.partition_point(|one| one.at.units < path.units);
            let last = shown.partition_point(|one| one.at.units <= path.units);
            &shown[first..last]
        };
        let named = same_length.iter().filter(|one| one.at.is(&path));
        Self {
            folders: named.map(|one| one.folder).collect(),
            sure: !path.is_short,
        }
    }
}
