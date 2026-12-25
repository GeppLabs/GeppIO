//! What the last whole status leaves in memory ([`super`]) for the statuses asked about some
//! files alone ([`super::scoped`]), so those start one Git program and read the contents of no
//! metadata again.
//!
//! It serves only while what steers Git is as that status found it ([`Run::steering`]), told by
//! identities, sizes and times: enough to decide what is shown. No write starts from it: Stage
//! and Unstage read and compare everything again ([`super::authority`]).
use std::collections::{HashMap, HashSet};

use geppio_core::git::config::RepositoryConfig;
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::limits::BASE_INDEX;
use geppio_core::git::names::{Names, fold};
use geppio_core::git::sha::{Sha256, hex};
use geppio_core::git::{GitError, GitFailure};
use geppio_core::host::Expect;
use geppio_fs::path::native as paths;

use super::known::Program;
use super::objects::ObjectFolder;
use super::private::{ELSEWHERE, FOLDERS, REPLACES};
use super::refs::Head;
use super::walk::{Digest, Rules, Worktree};
use super::{Kind, R, Root, Run, Timed, bounded_read, exists, host, inspect, join, look};

/// The rules of the whole project, in the metadata.
pub(super) const INFO: [&str; 2] = ["info/exclude", "info/attributes"];

/// The metadata that steers Git beside the references' folders.
pub(super) const STEERING: [&str; 7] = [
    "HEAD",
    "index",
    "config",
    "packed-refs",
    "info",
    INFO[0],
    INFO[1],
];
/// The digests of a folder's rule files, none where one is missing.
pub(super) type Digests = [Option<Digest>; 2];

/// See the module documentation.
#[derive(Clone, Debug)]
pub(super) struct Base {
    pub(super) root: Root,
    pub(super) program: Program,
    pub(super) version: String,
    /// What steers Git ([`Run::steering`]).
    pub(super) steering: String,
    pub(super) format: ObjectFormat,
    /// The private configuration, with the references in files.
    pub(super) config: String,
    /// The private `HEAD` ([`Head::file`]).
    pub(super) head: String,
    /// The private index as Git's status read it ([`super::tracked`]), with its time.
    pub(super) index: Option<Timed>,
    /// Whether the write accepts the project's index.
    pub(super) ordinary: bool,
    /// The contents of [`INFO`].
    pub(super) info: [Option<Vec<u8>>; 2],
    pub(super) names: Names,
    /// The folders the walk visited, by their folded names from the root, and the rules of
    /// those that have any.
    pub(super) visited: HashSet<String>,
    pub(super) rules: HashMap<String, Digests>,
    /// The object folder checked, and its times before the check ([`super::objects::times`]).
    pub(super) objects: (ObjectFolder, String),
}

/// What a whole status read before Git compared anything.
pub(super) struct Seen<'a> {
    /// [`Program::of`] before Git's first run.
    pub(super) program: Option<Program>,
    /// The private metadata folder.
    pub(super) shadow: &'a str,
    /// [`Run::steering`] before the first witness, none where it could not be read.
    pub(super) steering: Option<String>,
    /// [`super::objects::times`] before the object folder's check, empty where they could not be
    /// read.
    pub(super) times: String,
    pub(super) version: String,
    pub(super) config: &'a RepositoryConfig,
    pub(super) names: Names,
    pub(super) tree: Worktree,
    /// The index Git compares.
    pub(super) index: Option<Timed>,
    /// Whether a write takes the project's index.
    pub(super) ordinary: bool,
}

/// What is at `path`, a link as itself; none where nothing is.
pub(super) fn kind(path: &str) -> R<Option<Kind>> {
    Ok(look(path)?.map(|meta| meta.kind))
}

/// The last write time of a listed file.
#[cfg(windows)]
fn modified(meta: &std::fs::Metadata) -> u64 {
    std::os::windows::fs::MetadataExt::last_write_time(meta)
}

#[cfg(not(windows))]
fn modified(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

/// Whether a base keeps `index` ([`BASE_INDEX`]).
pub(super) fn fits(index: &Option<Timed>) -> bool {
    index
        .as_ref()
        .is_none_or(|(bytes, _)| bytes.len() <= BASE_INDEX)
}

/// The digests of `rules`.
pub(super) fn digests(rules: &Rules) -> Digests {
    [&rules[0], &rules[1]].map(|rule| rule.as_ref().map(|rule| rule.digest))
}

impl Run<'_> {
    /// What steers Git in the repository at `git`: the identity, size and times of
    /// [`STEERING`], and the names, sizes and last writes of the references' files, with none
    /// of them opened. Something of [`ELSEWHERE`] or [`REPLACES`], or a link, refuses; one in the
    /// place of [`FOLDERS`] before anything is looked for in it, as it can lead to another
    /// computer.
    pub(super) fn steering(&self, git: &str) -> R<String> {
        let mut hash = Sha256::new();
        hash.update(inspect(git, Expect::Directory)?.as_bytes());
        for name in FOLDERS {
            if kind(&join(git, name))?.is_some_and(|kind| kind != Kind::Directory) {
                return Err(GitFailure::unsupported());
            }
        }
        for name in ELSEWHERE.into_iter().chain(REPLACES) {
            if exists(&join(git, name))? {
                return Err(GitFailure::unsupported());
            }
        }
        for name in STEERING {
            let path = join(git, name);
            hash.update(name.as_bytes()).update(b"\0");
            if let Some(meta) = look(&path)? {
                if meta.kind == Kind::Link {
                    return Err(GitFailure::unsupported());
                }
                hash.update(meta.witness().as_bytes());
            }
        }
        let mut nodes = 0;
        for name in ["refs", "reftable"] {
            let path = join(git, name);
            hash.update(name.as_bytes()).update(b"\0");
            if exists(&path)? {
                self.listed_times(&path, 0, &mut nodes, &mut hash)?;
            }
        }
        Ok(hex(&hash.finish()))
    }

    /// The files below `folder` as their folders list them. A folder's own time is left out:
    /// its parent's listing can show it late, and what is inside is listed anyway. That listing
    /// can also tell late that a folder became a link, so each is looked at itself first.
    fn listed_times(
        &self,
        folder: &str,
        depth: usize,
        nodes: &mut usize,
        hash: &mut Sha256,
    ) -> R<()> {
        self.check()?;
        if kind(folder)?.is_some_and(|kind| kind != Kind::Directory) {
            return Err(GitFailure::unsupported());
        }
        let unavailable = |_| GitFailure::new(GitError::Unavailable);
        let mut found = Vec::new();
        #[cfg(test)]
        crate::host_fs::followed(folder);
        for entry in std::fs::read_dir(host(folder)?).map_err(unavailable)? {
            *nodes += 1;
            if *nodes > self.limit || depth > 32 {
                return Err(GitFailure::limit());
            }
            let entry = entry.map_err(unavailable)?;
            let meta = entry.metadata().map_err(unavailable)?;
            let name = entry.file_name().into_string();
            let name = name.map_err(|_| GitFailure::unsupported())?;
            if meta.file_type().is_symlink() {
                return Err(GitFailure::unsupported());
            }
            found.push(if meta.is_dir() {
                (name, None)
            } else {
                (name, Some((meta.len(), modified(&meta))))
            });
        }
        found.sort();
        for (name, file) in found {
            hash.update(name.as_bytes()).update(b"\0");
            if let Some((size, time)) = file {
                hash.update(format!("{size}:{time}\0").as_bytes());
            } else {
                self.listed_times(&paths::join(folder, &name), depth + 1, nodes, hash)?;
            }
        }
        hash.update(b"\0");
        Ok(())
    }

    /// The base a whole status leaves, `head` the one it compared with. Git's program and what
    /// steers it are told as they were before that status read them, so a change while it ran is
    /// one the next question finds.
    pub(super) fn leave(&self, seen: Seen<'_>, head: &Head) -> R<Base> {
        let steering = seen.steering.ok_or_else(GitFailure::stale)?;
        let head = head.file().ok_or_else(GitFailure::unsupported)?;
        if !fits(&seen.index) {
            return Err(GitFailure::limit());
        }
        let objects = self.objects.clone().ok_or_else(GitFailure::stale)?;
        let info = |name: &str| -> R<Option<Vec<u8>>> {
            let path = join(seen.shadow, name);
            exists(&path)?
                .then(|| bounded_read(&path, 64 * 1024))
                .transpose()
        };
        let folders = &seen.tree.folders;
        let ruled = folders.iter().filter_map(|folder| {
            let digests = digests(&folder.rules);
            let any = digests.iter().any(Option::is_some);
            any.then(|| (fold(&folder.name), digests))
        });
        Ok(Base {
            root: self.root.clone(),
            program: seen.program.ok_or_else(GitFailure::stale)?,
            version: seen.version,
            format: seen.config.format(),
            config: seen.config.in_files().render(),
            head,
            index: seen.index,
            ordinary: seen.ordinary,
            info: [info(INFO[0])?, info(INFO[1])?],
            names: seen.names,
            visited: folders.iter().map(|folder| fold(&folder.name)).collect(),
            rules: ruled.collect(),
            objects: (objects, seen.times),
            steering,
        })
    }
}
