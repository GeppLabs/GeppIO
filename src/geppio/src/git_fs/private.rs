//! The private folder of an operation ([`super`]): the project's metadata checked, what Git needs
//! of it copied, and the configuration that Git reads in its place.
use std::time::{Duration, UNIX_EPOCH};

use geppio_core::git::config::{RefStorage, RepositoryConfig};
use geppio_core::git::limits::METADATA;
use geppio_core::git::listing;
use geppio_core::git::{GitError, GitFailure, GitReason};
use geppio_core::host::Expect;
use geppio_fs::name as names;
use geppio_fs::path::native as paths;

use super::known::{Known, Program};
use super::scratch::{make_temporary, scratch_base, sweep_once};
use super::{
    Kind, Meta, R, Run, SOURCE_CONFIG, Timed, exists, host, inspect, join, list, look, lstat,
    make_dir, overwrite, read_plain, settled, settled_inside, write_new,
};
use crate::git_timing::Phase;

/// Bytes of the configuration, and of each file of rules in the metadata.
const RULES: usize = 64 * 1024;

/// The folders of the metadata that something is looked for in, each after the one it is in.
pub(super) const FOLDERS: [&str; 6] = [
    "info",
    "refs",
    "reftable",
    "objects",
    "objects/info",
    "objects/pack",
];
/// What says that the repository is another one's, or not whole. One that this boundary reads
/// has none of these, nor of [`REPLACES`], nor what names another object folder
/// ([`super::objects`]).
pub(super) const ELSEWHERE: [&str; 3] = ["commondir", "gitdir", "shallow"];
/// What puts other commits in the place of the ones named.
pub(super) const REPLACES: [&str; 2] = ["info/grafts", "refs/replace"];
/// What names another object folder.
pub(super) const ALTERNATES: [&str; 2] =
    ["objects/info/alternates", "objects/info/http-alternates"];

/// The private folder of an operation and what was read to make it.
pub(super) struct Private {
    temporary: String,
    /// The metadata folder in it, the one Git is told of.
    pub(super) shadow: String,
    /// The project's index, not copied: Git gets one written from its entries, or, before a
    /// write, these bytes. The time is the one Git's copy gets.
    pub(super) index: Option<Timed>,
    /// The contents of `info/exclude`.
    pub(super) exclude: Option<Vec<u8>>,
    config: Vec<u8>,
    packed: Option<Vec<u8>>,
    /// The bytes copied so far, the index's included ([`METADATA`]).
    bytes: usize,
}

impl Run<'_> {
    /// The private folder of a run on the project at `root`, removed when the operation ends,
    /// and the empty metadata folder in it. The temporary folder may be an alias or lie inside
    /// the selected tree: scratch files are never created inside the grant.
    pub(super) fn private_folder(&mut self, root: &str) -> R<(String, String)> {
        let scratch = scratch_base()?;
        if paths::inside(root, &scratch) {
            return Err(GitFailure::unsupported());
        }
        sweep_once(&scratch);
        let temporary = make_temporary(&scratch)?;
        self.temporary = Some(temporary.clone());
        let shadow = paths::join(&temporary, "repository");
        make_dir(&shadow)?;
        Ok((temporary, shadow))
    }

    /// The metadata folder of the project at `path`: a plain `.git` there, whole, whose folders
    /// are plain ones and which names no other repository.
    pub(super) fn layout(&mut self, path: &str) -> R<String> {
        let git = paths::join(path, ".git");
        if !exists(&git)? {
            let bare = ["HEAD", "objects", "config"]
                .iter()
                .map(|name| exists(&paths::join(path, name)))
                .collect::<R<Vec<bool>>>()?;
            if bare.iter().all(|b| *b) {
                return Err(GitFailure::unsupported());
            }
            return Err(GitError::NotRepository.into());
        }
        if lstat(&git)?.kind != Kind::Directory {
            return Err(GitFailure::unsupported());
        }
        inspect(&git, Expect::Directory)?;
        self.phase = GitReason::Metadata;
        // Parents are validated before any path-bearing child is probed.
        for name in FOLDERS {
            let folder = look(&join(&git, name))?;
            if folder.is_some_and(|folder| folder.kind != Kind::Directory) {
                return Err(GitFailure::unsupported());
            }
        }
        for name in ELSEWHERE {
            if exists(&paths::join(&git, name))? {
                return Err(GitFailure::with(GitError::Unsupported, GitReason::Layout));
            }
        }
        for name in REPLACES.into_iter().chain(ALTERNATES) {
            if exists(&join(&git, name))? {
                return Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
            }
        }
        Ok(git)
    }

    /// Makes the private folder of the project at `path` from its metadata folder `git`, with a
    /// configuration that says nothing of the project, and tells Git of it. `history`: Git gets
    /// an empty working tree in the place of the project's.
    pub(super) fn private_copy(&mut self, path: &str, git: &str, history: bool) -> R<Private> {
        let (temporary, shadow) = self.private_folder(path)?;
        let mut copy = Private {
            temporary,
            shadow,
            index: None,
            exclude: None,
            config: Vec::new(),
            packed: None,
            bytes: 0,
        };
        settled(git, |_| self.copied(git, &mut copy))?;
        let shadow = copy.shadow.as_str();
        let worktree = if history {
            let empty = paths::join(&copy.temporary, "empty-worktree");
            make_dir(&empty)?;
            empty
        } else {
            path.to_owned()
        };
        self.base = vec![
            format!("--git-dir={shadow}"),
            format!("--work-tree={worktree}"),
        ];
        let config = paths::join(shadow, "config");
        write_new(&config, RepositoryConfig::base().render().as_bytes())?;
        self.timing.mark(Phase::Copy);
        Ok(copy)
    }

    /// The files of the metadata folder `git` that `copy` starts with, and those that are only
    /// read.
    fn copied(&self, git: &str, copy: &mut Private) -> R<()> {
        let shadow = copy.shadow.as_str();
        for name in ["HEAD", "index", "packed-refs", "refs", "objects"] {
            let source = paths::join(git, name);
            let target = paths::join(shadow, name);
            let Some(meta) = look(&source)? else {
                if matches!(name, "HEAD" | "objects" | "refs") {
                    return Err(GitFailure::unsupported());
                }
                continue;
            };
            // The index is a plain file, and only `refs` and `objects` are folders.
            if name == "index" && meta.kind != Kind::File {
                return Err(GitFailure::with(GitError::Unsupported, GitReason::Index));
            }
            if (meta.kind == Kind::Directory) != matches!(name, "refs" | "objects") {
                return Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
            }
            if meta.kind == Kind::Directory {
                // `refs` is filled once the configuration was read; `objects` stays empty, since
                // Git reads the repository's where they are.
                make_dir(&target)?;
                continue;
            }
            copy.bytes += meta.size as usize;
            if copy.bytes > METADATA {
                return Err(GitFailure::limit());
            }
            let copied = read_plain(&source, &meta, METADATA)?;
            if name == "index" {
                // Git trusts the index time to detect racily clean entries: a newer private
                // index could hide a same-size edit, so it gets the original time rounded down
                // to the second. The real index is untouched.
                let time = std::fs::symlink_metadata(host(&source)?)
                    .and_then(|m| m.modified())
                    .map_err(|_| GitFailure::new(GitError::Unavailable))?;
                let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                copy.index = Some((copied, UNIX_EPOCH + Duration::from_secs(seconds)));
                continue;
            }
            write_new(&target, &copied)?;
            self.timing.copied(meta.size);
            if name == "packed-refs" {
                copy.packed = Some(copied);
            }
            self.timing.mark(Phase::Copy);
        }
        let (source, info) = (paths::join(git, "info"), paths::join(shadow, "info"));
        make_dir(&info)?;
        if look(&source)?.is_some() {
            settled_inside(&source, |_| {
                for name in ["exclude", "attributes"] {
                    let source = paths::join(&source, name);
                    let Some(meta) = look(&source)? else {
                        continue;
                    };
                    let rules = read_plain(&source, &meta, RULES)?;
                    write_new(&paths::join(&info, name), &rules)?;
                    if name == "exclude" {
                        copy.exclude = Some(rules);
                    }
                }
                Ok(())
            })?;
        }
        let config = paths::join(git, "config");
        copy.config = read_plain(&config, &lstat(&config)?, RULES)?;
        Ok(())
    }

    /// Git's version and the project's configuration, checked. Even these are bound to the
    /// private metadata, so Git never finds another repository above the temporary folder,
    /// and both read only the configuration that says nothing and the copied one as data: no
    /// object, index or reference.
    pub(super) fn configured(
        &mut self,
        known: &mut Known,
        program: Option<&Program>,
        copy: &mut Private,
    ) -> R<(String, RepositoryConfig)> {
        let version = self.version(known, program)?;
        self.phase = GitReason::Configuration;
        let path = paths::join(&copy.temporary, SOURCE_CONFIG);
        let bytes = std::mem::take(&mut copy.config);
        let checked = self.configuration(known, &version, bytes, &path)?;
        Ok((version, checked))
    }

    /// Gives Git the configuration rebuilt from the `checked` one and, once it names the
    /// formats of that one, the references of the project's metadata folder `git`. Returns the
    /// text of the configuration.
    pub(super) fn references(
        &mut self,
        known: &mut Known,
        git: &str,
        copy: &mut Private,
        (version, checked): (&str, &RepositoryConfig),
    ) -> R<String> {
        let (format, storage) = (checked.format(), checked.storage());
        // Git could miss the branch among rows of the other format and take it for unborn.
        if let Some(packed) = &copy.packed {
            listing::packed_refs(packed, format)
                .map_err(|_| GitFailure::with(GitError::Unsupported, GitReason::Metadata))?;
        }
        let private = checked.render();
        #[cfg(test)]
        let private = super::PRIVATE_CONFIG
            .with(|c| c.borrow().clone())
            .unwrap_or(private);
        overwrite(&paths::join(&copy.shadow, "config"), private.as_bytes())?;
        // The object folder is named only where the private copy's Git names the configured
        // object format and ref storage.
        self.formats(known, (version, &private), (format, storage), false)?;
        self.timing.mark(Phase::Setup);
        self.phase = GitReason::Metadata;
        let (source, target) = (paths::join(git, "refs"), paths::join(&copy.shadow, "refs"));
        settled(git, |_| self.walk(&source, &target, 0, &mut copy.bytes))?;
        if storage == RefStorage::Reftable {
            self.reftable(git, &copy.shadow, &mut copy.bytes)?;
        }
        self.timing.mark(Phase::Copy);
        #[cfg(test)]
        if let Some(edit) = super::PRIVATE_EDIT.with(std::cell::RefCell::take) {
            edit(&copy.shadow);
        }
        Ok(private)
    }

    /// The recursive copy of `refs`, in a [`settled`] folder: every name safe, no link,
    /// single-link files only.
    fn walk(&mut self, source: &str, target: &str, depth: usize, bytes: &mut usize) -> R<()> {
        self.check()?;
        if depth > 32 {
            return Err(GitFailure::limit());
        }
        settled_inside(source, |_| {
            for raw in list(source)? {
                self.check()?;
                self.nodes += 1;
                if self.nodes > self.limit {
                    return Err(GitFailure::limit());
                }
                let raw = raw?;
                let Some(name) = raw.as_str().filter(|n| names::shown(n).is_ok()) else {
                    return Err(GitFailure::unsupported());
                };
                let child = paths::join(source, name);
                let destination = paths::join(target, name);
                let meta = lstat(&child)?;
                if meta.kind == Kind::Directory {
                    make_dir(&destination)?;
                    self.walk(&child, &destination, depth + 1, bytes)?;
                } else {
                    self.copy_file(&child, meta, &destination, bytes)?;
                }
            }
            Ok(())
        })
    }

    /// One file of the private copy, `meta` its `lstat`, in a [`settled`] folder: a plain
    /// single-link file within the metadata budget, written new; returns its bytes.
    pub(super) fn copy_file(
        &self,
        source: &str,
        meta: Meta,
        destination: &str,
        bytes: &mut usize,
    ) -> R<Vec<u8>> {
        *bytes += meta.size as usize;
        if *bytes > METADATA {
            return Err(GitFailure::limit());
        }
        let copied = read_plain(source, &meta, METADATA)?;
        write_new(destination, &copied)?;
        self.timing.copied(meta.size);
        Ok(copied)
    }
}
