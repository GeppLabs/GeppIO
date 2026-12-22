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
use geppio_core::git::index::{self, IndexEntry};
use geppio_core::git::index_entries::Entries;
use geppio_core::git::limits::{LISTING, NAMES};
use geppio_core::git::listing::{self, Tracked};
use geppio_core::git::status as git_status;
use geppio_core::git::{GitError, GitFailure, GitReason};
use geppio_fs::path::native as paths;

use super::base::Timed;
use super::{Kind, Meta, R, Run, exists, join, lstat, overwrite, set_modified};
use crate::git_process::Io;
use crate::host_fs::file_id;

/// The form in which the walk compares the index's names with the ones on disk.
pub(super) fn key(name: &str) -> String {
    name.to_lowercase()
}

/// What tells one object of the disk from another; `None` on a volume that does not number its
/// objects, where nothing does.
fn object(meta: &Meta) -> Option<FileId> {
    Some(file_id(meta.stamp.identity)).filter(|id| id.is_indexed())
}

/// What the walk took for the index's names: the names on disk, in ASCII lowercase, which the
/// disk takes for the same name, and every object it accepted that can be told from others.
#[derive(Default)]
pub(super) struct Taken {
    names: HashSet<String>,
    objects: HashSet<FileId>,
}

impl Taken {
    pub(super) fn name(&mut self, name: &str) {
        self.names.insert(name.to_ascii_lowercase());
    }

    pub(super) fn object(&mut self, meta: &Meta) {
        self.objects.extend(object(meta));
    }

    /// Whether the object `meta` is one of them, whatever its name.
    pub(super) fn is_taken(&self, meta: &Meta) -> bool {
        object(meta).is_some_and(|object| self.objects.contains(&object))
    }

    fn has(&self, name: &str) -> bool {
        self.names.contains(&name.to_ascii_lowercase())
    }
}

/// The refusal of the index.
const REFUSED: GitFailure = GitFailure::with(GitError::Unsupported, GitReason::Index);

impl Run<'_> {
    /// The index Git reads in `shadow` once the walk of `root` ended, and the entries a write
    /// finds in the project's, refused where it is not an ordinary one. `read`: the project's,
    /// none where it has no index. Before a `write` of an ordinary one Git gets the same bytes:
    /// what the write will have it read, it reads there first.
    pub(super) fn index(
        &self,
        root: &str,
        shadow: &str,
        read: Option<(&Entries<'_>, &Timed)>,
        tracked: &[Tracked],
        write: bool,
        format: ObjectFormat,
    ) -> R<(Option<Timed>, R<Vec<IndexEntry>>)> {
        let Some((entries, (bytes, time))) = read else {
            return Ok((None, index::ordinary(None, format)));
        };
        let ordinary = index::ordinary(Some(bytes), format);
        let given = if write && ordinary.is_ok() {
            bytes.clone()
        } else {
            self.closing(root, tracked, entries)?
        };
        Ok((Some(self.give_index(shadow, given, *time)?), ordinary))
    }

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
    /// take: the disk may take two names for one where the walk's comparison does not (a `Σ` at
    /// the end of a word and a `σ`), or keep apart two that it takes for one, and Git, finding
    /// a folder in a file's place, opens what its `.git` names. So each entry that no name on
    /// disk equals, but for the case of ASCII letters, is looked up from the root down. Git
    /// does not look at an entry marked to be skipped.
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

    /// Whether the walk took what is at `path`; nothing there and a plain file are the end of
    /// the way, and anything else refuses.
    fn look(&self, path: &str, taken: &Taken) -> R<bool> {
        if !exists(path)? {
            return Ok(false);
        }
        let meta = lstat(path)?;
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

    /// The index of `entries` that Git gets, which keeps it out of the submodules of `tracked`:
    /// each one is marked to be skipped where a mark is needed. `--ignore-submodules=all` only
    /// hides a submodule's row: Git still compares its commit, for which it goes through a link
    /// in the folder's place and opens whatever the `.git` there names, a network folder
    /// included.
    ///
    /// An entry whose place holds nothing or a plain file gets no mark. Git finds no folder to
    /// open there, and a mark would change what it says: it takes ignore rules from a marked
    /// entry named `.gitignore` that is not on disk, whatever its mode, and passes over a plain
    /// file in the place of one only intended. An entry in conflict gets no mark either, as Git
    /// looks at none there: the walk visits its folder, where a `.git` refuses, and refuses a
    /// link to a folder. It runs once the walk confirmed that no folder on the way is a link.
    fn closing(&self, root: &str, tracked: &[Tracked], entries: &Entries<'_>) -> R<Vec<u8>> {
        let mut open = Vec::new();
        for entry in tracked.iter().filter(|e| e.submodule() && !e.skipped) {
            self.check()?;
            let path = join(root, &entry.name);
            if exists(&path)? && lstat(&path)?.kind != Kind::File {
                open.push(entry.name.as_str());
            }
        }
        entries.written_closing(&open).ok_or(REFUSED)
    }
}
