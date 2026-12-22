//! What the last whole status leaves in memory ([`super`]) for the statuses asked about some
//! files alone ([`super::scoped`]), so those start one Git program and read the contents of no
//! metadata again.
//!
//! It serves only while what steers Git is as that status found it ([`Run::steering`]), told by
//! identities, sizes and times: enough to decide what is shown. No write starts from it: Stage
//! and Unstage read and compare everything again ([`super::authority`]).
use std::collections::HashMap;
use std::time::SystemTime;

use geppio_core::explorer::listing::StatKind;
use geppio_core::explorer::store::ExplorerFs as _;
use geppio_core::git::config::RepositoryConfig;
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::limits::{BASE_INDEX, METADATA, TEXT};
use geppio_core::git::listing::Tracked;
use geppio_core::git::names::{Names, fold};
use geppio_core::git::sha::{Sha256, hex};
use geppio_core::git::{GitError, GitFailure};
use geppio_core::host::Expect;
use geppio_fs::path::native as paths;
use geppio_platform::{Stamp, file_stamp};

use super::objects::ObjectFolder;
use super::refs::Head;
use super::{
    Kind, MISSING, R, Root, Run, Worktree, bounded_read, exists, host, inspect, join, lstat,
    modified,
};
use crate::host_fs::HostFs;

/// The files whose rules Git applies to a folder and all below it, in the order the walk
/// witnesses them.
pub(super) const RULES: [&str; 2] = [".gitignore", ".gitattributes"];
/// The rules of the whole project, in the metadata.
pub(super) const INFO: [&str; 2] = ["info/exclude", "info/attributes"];

/// The folders of the metadata that something is looked for in, each after the one it is in.
const FOLDERS: [&str; 6] = [
    "info",
    "refs",
    "reftable",
    "objects",
    "objects/info",
    "objects/pack",
];
/// The metadata that steers Git beside the references' folders.
const STEERING: [&str; 7] = [
    "HEAD",
    "index",
    "config",
    "packed-refs",
    "info",
    INFO[0],
    INFO[1],
];
/// What a repository this boundary reads does not have, beside the object folder's
/// ([`ObjectFolder::unchanged`]).
const ABSENT: [&str; 5] = [
    "commondir",
    "gitdir",
    "shallow",
    "info/grafts",
    "refs/replace",
];

/// The contents of a folder's [`RULES`]: each file's digest, empty where it is missing.
pub(super) type Rules = [String; 2];

/// A file's bytes and its last write time.
pub(super) type Timed = (Vec<u8>, SystemTime);

/// See the module documentation.
#[derive(Clone, Debug)]
pub(super) struct Base {
    pub(super) root: Root,
    /// Git's program, and what told it was the same file.
    pub(super) program: (String, Stamp),
    pub(super) version: String,
    /// What steers Git ([`Run::steering`]).
    pub(super) steering: String,
    pub(super) format: ObjectFormat,
    /// The private configuration, with the references in files.
    pub(super) config: String,
    /// The private `HEAD` ([`Head::file`]).
    pub(super) head: String,
    /// The private index as Git's status read it, the submodules it closed marked, with its
    /// time.
    pub(super) index: Option<Timed>,
    /// Whether the write accepts that index.
    pub(super) ordinary: bool,
    /// The contents of [`INFO`].
    pub(super) info: [Option<Vec<u8>>; 2],
    pub(super) names: Names,
    /// The rules of each folder the walk visited, by its folded path.
    pub(super) rules: HashMap<String, Rules>,
    /// The object folder checked, and its times before the check ([`super::objects::times`]).
    pub(super) objects: (ObjectFolder, String),
}

/// What a whole status found, for the base it leaves.
pub(super) struct Seen<'a> {
    /// [`program`] before Git's first run.
    pub(super) program: Option<(String, Stamp)>,
    /// The private metadata folder.
    pub(super) shadow: &'a str,
    /// [`Run::steering`] before the first witness.
    pub(super) steering: String,
    /// [`super::objects::times`] before the object folder's check, empty where they could not be
    /// read.
    pub(super) times: String,
    pub(super) version: String,
    pub(super) config: &'a RepositoryConfig,
    pub(super) head: &'a Head,
    pub(super) tracked: &'a [Tracked],
    pub(super) tree: &'a Worktree,
    pub(super) index: Option<Timed>,
    pub(super) ordinary: bool,
}

/// What is at `path`, a link as itself; none where nothing is.
pub(super) fn kind(path: &str) -> R<Option<StatKind>> {
    Ok(HostFs.lstat_entry(path)?.map(|stat| stat.kind))
}

/// What tells whether Git's program is still the one that ran.
pub(super) fn program(executable: &str) -> R<(String, Stamp)> {
    let stamp = file_stamp(&host(executable)?).ok_or(GitFailure::new(GitError::Unavailable))?;
    Ok((executable.to_owned(), stamp))
}

/// The private index of the metadata folder `shadow`, if there is one.
pub(super) fn private_index(shadow: &str) -> R<Option<Timed>> {
    let path = paths::join(shadow, "index");
    if !exists(&path)? {
        return Ok(None);
    }
    let bytes = bounded_read(&path, METADATA)?;
    let time = std::fs::symlink_metadata(host(&path)?).and_then(|meta| meta.modified());
    let time = time.map_err(|_| GitFailure::new(GitError::Unavailable))?;
    Ok(Some((bytes, time)))
}

/// Whether a base keeps `index` ([`BASE_INDEX`]).
pub(super) fn fits(index: &Option<Timed>) -> bool {
    index
        .as_ref()
        .is_none_or(|(bytes, _)| bytes.len() <= BASE_INDEX)
}

/// The contents of the rule files of `folder`, now.
pub(super) fn rules_at(folder: &str) -> R<Rules> {
    let digest = |rule: &str| -> R<String> {
        let path = paths::join(folder, rule);
        if !exists(&path)? {
            return Ok(String::new());
        }
        let mut digest = Sha256::new();
        digest.update(&bounded_read(&path, TEXT)?);
        Ok(hex(&digest.finish()))
    };
    Ok([digest(RULES[0])?, digest(RULES[1])?])
}

/// The same contents, from the witnesses of the walk: a witness ends with the file's digest
/// ([`super::file_witness`]).
fn rules_of(tree: &Worktree) -> HashMap<String, Rules> {
    let digest = |witness: &str| match witness.rsplit_once(':') {
        Some((_, digest)) if !witness.starts_with(MISSING) => digest.to_owned(),
        _ => String::new(),
    };
    let (folders, _) = tree.rules.as_chunks::<{ RULES.len() }>();
    let rules = folders.iter().filter_map(|[ignore, attributes]| {
        let folder = paths::parent(&ignore.0)?;
        Some((fold(folder), [digest(&ignore.1), digest(&attributes.1)]))
    });
    rules.collect()
}

impl Run<'_> {
    /// What steers Git in the repository at `git`: the identity, size and times of
    /// [`STEERING`], and the names, sizes and last writes of the references' files, with none
    /// of them opened. Something of [`ABSENT`], or a link, refuses; one in the place of
    /// [`FOLDERS`] before anything is looked for in it, as it can lead to another computer.
    pub(super) fn steering(&self, git: &str) -> R<String> {
        let mut hash = Sha256::new();
        hash.update(inspect(git, Expect::Directory)?.as_bytes());
        for name in FOLDERS {
            if kind(&join(git, name))?.is_some_and(|kind| kind != StatKind::Directory) {
                return Err(GitFailure::unsupported());
            }
        }
        for name in ABSENT {
            if exists(&join(git, name))? {
                return Err(GitFailure::unsupported());
            }
        }
        for name in STEERING {
            let path = join(git, name);
            hash.update(name.as_bytes()).update(b"\0");
            if exists(&path)? {
                let meta = lstat(&path)?;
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
    /// its parent's listing can show it late, and what is inside is listed anyway.
    fn listed_times(
        &self,
        folder: &str,
        depth: usize,
        nodes: &mut usize,
        hash: &mut Sha256,
    ) -> R<()> {
        self.check()?;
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

    /// The base a whole status leaves. Git's program and what steers it are told as they were
    /// before that status read them, so a change while it ran is one the next question finds.
    pub(super) fn leave(&self, seen: Seen<'_>) -> R<Base> {
        let head = seen.head.file().ok_or_else(GitFailure::unsupported)?;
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
            names: Names::of(seen.tracked),
            rules: rules_of(seen.tree),
            objects: (objects, seen.times),
            steering: seen.steering,
        })
    }
}
