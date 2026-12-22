//! What the index says about the working tree ([`super`]): its entries with their marks, and
//! the cases where Git's status would open a repository nested in a folder that the walk left
//! out, a submodule's or one that an entry leads to under a name the walk does not match.
use std::collections::{HashMap, HashSet};

use geppio_core::explorer::FileId;
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::limits::OUTPUT;
use geppio_core::git::listing::{self, Tracked};
use geppio_core::git::status as git_status;
use geppio_core::git::{GitError, GitFailure, GitReason};

use super::{Kind, Meta, R, Run, exists, join, lstat};
use crate::git_process::{Io, MARK};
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
    /// The entries of the private index, as many as the entry budget at most, in the order Git
    /// keeps them: it finds one by halving the list, so it would miss one out of order, and
    /// take a submodule's folder for an ordinary one.
    pub(super) fn tracked(&self, format: ObjectFormat) -> R<Vec<Tracked>> {
        let args = ["ls-files", "-t", "--stage", "-z"];
        let listed = match self.invoke(&args, listing::staged_cap(format), Io::default()) {
            Err(e) if e.kind == GitError::Unavailable => return Err(REFUSED),
            other => other?,
        };
        let listed = git_status::decode(&listed)?;
        let rows: Vec<&str> = listed.split('\0').filter(|r| !r.is_empty()).collect();
        if rows.len() > self.limit {
            return Err(GitFailure::limit());
        }
        let entries: Vec<Tracked> = rows
            .into_iter()
            .map(|row| listing::staged(row, format).ok_or_else(GitFailure::unsupported))
            .collect::<R<_>>()?;
        if !entries.is_sorted_by(|a, b| (&a.name, a.stage) < (&b.name, b.stage)) {
            return Err(REFUSED);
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

    /// Keeps Git out of the submodules of `tracked`, before the first status: marks each one
    /// to be skipped in the private index. `--ignore-submodules=all` only hides a submodule's
    /// row: Git still compares its commit, for which it goes through a link in the folder's
    /// place and opens whatever the `.git` there names, a network folder included.
    ///
    /// An entry whose place holds nothing or a plain file needs no mark: Git finds no folder to
    /// open. Neither does one in conflict, which Git would refuse to mark: the walk visits its
    /// folder, where a `.git` refuses, and refuses a link. It runs once the walk confirmed that
    /// no folder on the way is a link.
    pub(super) fn close_submodules(
        &self,
        root: &str,
        tracked: &[Tracked],
        format: ObjectFormat,
    ) -> R<()> {
        let mut open = Vec::new();
        for entry in tracked.iter().filter(|e| e.submodule() && !e.skipped) {
            self.check()?;
            let path = join(root, &entry.name);
            if exists(&path)? && lstat(&path)?.kind != Kind::File {
                open.push(entry.name.as_str());
            }
        }
        if open.is_empty() {
            return Ok(());
        }
        let input: String = open.iter().map(|name| format!("{name}\0")).collect();
        let io = Io {
            input: input.as_bytes(),
            ..Io::default()
        };
        self.invoke(&MARK, OUTPUT, io)?;
        // Git passes over a name its own rules refuse, and still succeeds.
        let after = self.tracked(format)?;
        let closed: HashSet<&str> = after
            .iter()
            .filter(|e| e.skipped)
            .map(|e| e.name.as_str())
            .collect();
        if open.iter().all(|name| closed.contains(name)) {
            Ok(())
        } else {
            Err(REFUSED)
        }
    }
}
