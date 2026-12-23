//! What the index says about the working tree ([`super`]): its entries with their marks, the
//! index the private folder holds, and the cases where Git's status would open a repository
//! nested in a folder that the walk left out, a submodule's or one that an entry leads to under a
//! name the walk does not match.
//!
//! The entries are read by GeppIO ([`index_entries`]), and the index Git's status reads is
//! written from them ([`Entries::written`]), so what is checked here is what it acts on. Only
//! before a write Git reads the project's own bytes. Only a sparse index needs Git to list its
//! entries: it names whole folders by their trees.
//!
//! [`index_entries`]: geppio_core::git::index_entries
use std::collections::{HashMap, HashSet};
use std::time::SystemTime;

use geppio_core::explorer::FileId;
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::index_entries::Entries;
use geppio_core::git::limits::{LISTING, NAMES};
use geppio_core::git::listing::{self, Tracked};
use geppio_core::git::names::Names;
use geppio_core::git::status as git_status;
use geppio_core::git::{GitError, GitFailure, GitReason};
use geppio_fs::path::native as paths;

use super::walk::Worktree;
use super::{Kind, Meta, R, Run, Timed, join, look, overwrite, set_modified};
use crate::git_process::Io;
use crate::host_fs::file_id;

/// What tells one object of the disk from another; `None` on a volume that does not number its
/// objects, where nothing does.
fn object(meta: &Meta) -> Option<FileId> {
    Some(file_id(meta.stamp.identity)).filter(|id| id.is_indexed())
}

/// What the walk took for the index's names: those of [`Names`] that the disk has too, in the
/// index's first spelling but for the case of ASCII letters, which the disk takes for the same
/// name; and every folder and link it accepted that can be told from others.
pub(super) struct Taken<'a> {
    names: &'a Names,
    met: Vec<bool>,
    objects: HashSet<FileId>,
}

impl<'a> Taken<'a> {
    pub(super) fn of(names: &'a Names) -> Self {
        Self {
            names,
            met: vec![false; names.len()],
            objects: HashSet::new(),
        }
    }

    /// The disk has the name at `place` ([`Names::held`]).
    pub(super) fn name(&mut self, place: usize) {
        self.met[place] = true;
    }

    pub(super) fn object(&mut self, meta: &Meta) {
        self.objects.extend(object(meta));
    }

    /// Whether the object `meta` is one of them, whatever its name.
    pub(super) fn is_taken(&self, meta: &Meta) -> bool {
        object(meta).is_some_and(|object| self.objects.contains(&object))
    }

    fn has(&self, name: &str) -> bool {
        let held = self.names.held(name);
        held.is_some_and(|held| self.met[held.place] && held.name.eq_ignore_ascii_case(name))
    }
}

/// The refusal of the index.
const REFUSED: GitFailure = GitFailure::with(GitError::Unsupported, GitReason::Index);

impl Run<'_> {
    /// Puts `index` in the private metadata folder `shadow` as the one Git reads, with the time
    /// of the project's.
    pub(super) fn give_index(&self, shadow: &str, index: Vec<u8>, time: SystemTime) -> R<Timed> {
        let path = paths::join(shadow, "index");
        overwrite(&path, &index)?;
        set_modified(&path, time)?;
        self.timing.copied(index.len() as u64);
        Ok((index, time))
    }

    /// The entries of the private index as Git lists them, for a sparse one: within the bounds
    /// of the ones GeppIO reads, and in the same order. The trees that say them can be anyone's.
    pub(super) fn tracked(&self, format: ObjectFormat) -> R<Vec<Tracked>> {
        let args = ["ls-files", "-t", "--stage", "-z"];
        let listed = match self.invoke(&args, LISTING, Io::default()) {
            Err(e) if e.kind == GitError::Unavailable => return Err(REFUSED),
            other => other?,
        };
        let mut entries: Vec<Tracked> = Vec::new();
        let mut names = 0;
        for row in git_status::decode(&listed)?.split_terminator('\0') {
            self.check()?;
            let entry = listing::staged(row, format).ok_or(REFUSED)?;
            let before = entries.last();
            if !listing::follows(before, &entry) {
                return Err(REFUSED);
            }
            names += listing::weight(before, &entry);
            if entries.len() == self.limit || names > NAMES {
                return Err(GitFailure::limit());
            }
            entries.push(entry);
        }
        Ok(entries)
    }

    /// Refuses when an entry of `tracked` leads to a folder or a link that the walk did not
    /// take: the disk may take two names for one where the walk's comparison does not (the two
    /// small sigmas), or keep apart two that it takes for one (the Kelvin sign and a `k`), and
    /// Git, finding a folder in a file's place, opens what its `.git` names. So each entry that
    /// no name on disk equals, but for the case of ASCII letters, is looked up from the root
    /// down. Git does not look at an entry marked to be skipped.
    pub(super) fn check_places(&self, root: &str, tracked: &[Tracked], taken: &Taken) -> R<()> {
        // Whether to look below each name looked up: a folder the walk took.
        let mut looked: HashMap<&str, bool> = HashMap::new();
        for entry in tracked.iter().filter(|e| !e.skipped) {
            if taken.has(&entry.name) {
                continue;
            }
            self.check()?;
            let ends = entry.name.match_indices('/').map(|(at, _)| at);
            for end in ends.chain([entry.name.len()]) {
                let name = &entry.name[..end];
                if taken.has(name) {
                    continue;
                }
                let further = match looked.get(name) {
                    Some(further) => *further,
                    None => {
                        let further = self.look(&join(root, name), taken)?;
                        looked.insert(name, further);
                        further
                    }
                };
                if !further {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Whether the walk took the folder or link at `path`; nothing there and a plain file are the
    /// end of the way, and anything else refuses.
    fn look(&self, path: &str, taken: &Taken) -> R<bool> {
        let Some(meta) = look(path)? else {
            return Ok(false);
        };
        if taken.is_taken(&meta) {
            return Ok(true);
        }
        if meta.kind == Kind::File {
            return Ok(false);
        }
        Err(GitFailure::with(
            GitError::Unsupported,
            GitReason::WorktreeRedirect,
        ))
    }

    /// Gives Git the index of `entries` that keeps it out of the submodules of `tracked`, in the
    /// private metadata folder `shadow` with the time `time`, and returns it: each one is marked
    /// to be skipped where a mark is needed. `--ignore-submodules=all` only hides a submodule's
    /// row: Git still compares its commit, for which it goes through a link in the folder's
    /// place and opens whatever the `.git` there names, a network folder included.
    ///
    /// An entry whose place holds nothing or a plain file gets no mark. Git finds no folder to
    /// open there, and a mark would change what it says: it takes ignore rules from a marked
    /// entry named `.gitignore` that is not on disk, whatever its mode, and passes over a plain
    /// file in the place of one only intended. Such a place goes to `tree`, whose checks look at
    /// it again: the first on the way to the entry that holds no folder, as what comes below it
    /// comes there. An entry in conflict gets no mark either, as Git looks at none there: the
    /// walk visits its folder, where a `.git` refuses, and refuses a link to a folder.
    pub(super) fn closing(
        &self,
        root: &str,
        shadow: &str,
        tracked: &[Tracked],
        entries: &Entries<'_>,
        time: SystemTime,
        tree: &mut Worktree,
    ) -> R<Timed> {
        let mut open = Vec::new();
        for entry in tracked.iter().filter(|e| e.submodule() && !e.skipped) {
            let ends = entry.name.match_indices('/').map(|(at, _)| at);
            for end in ends.chain([entry.name.len()]) {
                self.check()?;
                let path = join(root, &entry.name[..end]);
                match look(&path)?.map(|meta| meta.kind) {
                    None | Some(Kind::File) => {
                        // Those below one missing folder follow each other.
                        if tree.vacant.last() != Some(&path) {
                            tree.vacant.push(path);
                        }
                        break;
                    }
                    Some(_) if end == entry.name.len() => open.push(entry.name.as_str()),
                    Some(Kind::Directory) => {}
                    // The walk refused a link there, so it is new.
                    Some(_) => return Err(GitFailure::stale()),
                }
            }
        }
        let closed = entries.written_closing(&open).ok_or(REFUSED)?;
        self.give_index(shadow, closed, time)
    }
}
