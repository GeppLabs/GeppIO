//! The repository's object folder, read in place ([`super`]): the check of its entries before
//! the first run that names it, the short check around each of those runs, and the reads of
//! single objects.
//!
//! The check opens no object: names and kinds come from the folders' own listings, so its cost
//! follows the number of entries and never their size. Each folder is looked at itself too, as
//! a listing can tell late that one became a link. It keeps no list and has no limit of its
//! own; the operation's deadline and cancellation stop it.
use geppio_core::explorer::listing::StatKind;
use geppio_core::explorer::store::ExplorerFs as _;
use geppio_core::git::format::{ObjectEntry, ObjectFormat};
use geppio_core::git::index::IndexEntry;
use geppio_core::git::limits::{OUTPUT, TEXT};
use geppio_core::git::listing;
use geppio_core::git::{GitError, GitFailure, GitReason};
use geppio_core::host::Expect;
use geppio_fs::ListedName;
use geppio_fs::path::native as paths;

use super::several::{Stop, each};
use super::{Kind, R, Run, exists, host, inspect, look, lstat};
use crate::git_process::Io;
use crate::host_fs::HostFs;

/// The refusal of the object folder.
const REFUSED: GitFailure = GitFailure::with(GitError::Unsupported, GitReason::Metadata);

/// The object folder a run checked, which the reading commands that follow are told about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ObjectFolder {
    path: String,
    /// The identities of the folder with every folder above it, and of its `info` and `pack`.
    held: String,
}

impl ObjectFolder {
    pub(super) fn path(&self) -> &str {
        &self.path
    }

    /// Whether the folder is still the one checked and still redirects nowhere: its `info`
    /// holds no alternates, which Git would follow, and neither it nor its `info` and `pack`
    /// were replaced.
    pub(super) fn unchanged(&self) -> R<()> {
        if held(&self.path)? != self.held {
            return Err(GitFailure::stale());
        }
        Ok(())
    }
}

/// The identities of the object folder `path`, each folder above it included, and of its
/// `info` and `pack` where they exist, all plain folders; a file that names other object
/// folders (`info/alternates`, `info/http-alternates`) refuses.
fn held(path: &str) -> R<String> {
    let mut held =
        inspect(path, Expect::Directory).map_err(|e| e.or_reason(GitReason::Metadata))?;
    let info = paths::join(path, "info");
    for folder in [&info, &paths::join(path, "pack")] {
        held.push('|');
        if let Some(stat) = HostFs.lstat_entry(folder)? {
            if stat.kind != StatKind::Directory {
                return Err(REFUSED);
            }
            held.push_str(&stat.identity.to_string());
        }
    }
    for name in ["alternates", "http-alternates"] {
        if exists(&paths::join(&info, name))? {
            return Err(REFUSED);
        }
    }
    Ok(held)
}

/// The identity and times of the object folder of the repository at `git`, of its `info` and of
/// its `pack`. An entry added to one of the three, removed from it or replaced in it changes
/// them; an entry inside a two-digit folder does not. The three are plain folders where they
/// exist: [`Run::steering`] or the whole status looked at them before.
pub(super) fn times(git: &str) -> R<String> {
    let folder = paths::join(git, "objects");
    let mut times = lstat(&folder)?.witness();
    for name in ["info", "pack"] {
        let inner = paths::join(&folder, name);
        times.push('|');
        if exists(&inner)? {
            times.push_str(&lstat(&inner)?.witness());
        }
    }
    Ok(times)
}

/// The entries of the object folder, or of its folder `inside`, at `path`; returns the names of
/// the folders to check in turn.
fn check_entries(
    stop: Stop<'_>,
    path: &str,
    inside: Option<&str>,
    format: ObjectFormat,
) -> R<Vec<String>> {
    let unavailable = |_| GitFailure::new(GitError::Unavailable);
    #[cfg(test)]
    crate::host_fs::followed(path);
    let entries = match std::fs::read_dir(host(path)?) {
        Ok(entries) => entries,
        // Gone since it was listed: Git removes a two-digit folder it emptied.
        Err(e) if inside.is_some() && e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(e) => return Err(unavailable(e)),
    };
    let mut folders = Vec::new();
    for entry in entries {
        stop.check()?;
        let entry = entry.map_err(unavailable)?;
        let kind = entry.file_type().map_err(unavailable)?;
        let listed = ListedName::from_os(&entry.file_name());
        let name = listed.as_str().ok_or(REFUSED)?;
        let rule = format.object_entry(inside, name);
        let fits = match rule {
            ObjectEntry::Folder => kind.is_dir(),
            ObjectEntry::Object => kind.is_file(),
            ObjectEntry::Unread => !kind.is_symlink(),
            ObjectEntry::Refuse => false,
        };
        if !fits {
            return Err(REFUSED);
        }
        if rule == ObjectEntry::Folder {
            folders.push(name.to_owned());
        }
    }
    Ok(folders)
}

/// Refuses unless the folder `name` that a listing of the object folder `path` held is a plain
/// one, by a look at itself: a program that makes it a link in its place and keeps it open hides
/// that from the listing. One that is gone is one that Git emptied and removed.
fn check_folder(path: &str, name: &str) -> R<()> {
    match look(&paths::join(path, name))? {
        Some(meta) if meta.kind != Kind::Directory => Err(REFUSED),
        _ => Ok(()),
    }
}

impl Run<'_> {
    /// Checks the object folder of the repository at `git` ([`Run::check_objects`]) and names
    /// it to the reading commands from here on ([`Run::invoke`]).
    pub(super) fn open_objects(&mut self, git: &str, format: ObjectFormat) -> R<()> {
        self.objects = Some(self.check_objects(git, format)?);
        Ok(())
    }

    /// The object folder of the repository at `git`, every entry one that Git writes in a
    /// repository of `format` ([`ObjectFormat::object_entry`]) and of the kind it writes,
    /// never a link or a junction.
    pub(super) fn check_objects(&self, git: &str, format: ObjectFormat) -> R<ObjectFolder> {
        let path = paths::join(git, "objects");
        let folder = ObjectFolder {
            held: held(&path)?,
            path,
        };
        let stop = self.stop();
        let folders = check_entries(stop, &folder.path, None, format)?;
        each(&folders, |name| {
            check_folder(&folder.path, name)?;
            let inner = paths::join(&folder.path, name);
            check_entries(stop, &inner, Some(name), format).map(drop)
        })?;
        Ok(folder)
    }

    /// Checks the entries of the object folder itself, not what is in its folders: a folder can
    /// become a junction without a change to the [`times`] of the one it is in.
    pub(super) fn check_folders(&self, objects: &ObjectFolder, format: ObjectFormat) -> R<()> {
        let folders = check_entries(self.stop(), &objects.path, None, format)?;
        each(&folders, |name| check_folder(&objects.path, name)).map(drop)
    }

    /// The blob `oid`, its content the one its name stands for: Git prints an object's content
    /// without comparing the two.
    pub(super) fn blob(&self, oid: &str, format: ObjectFormat) -> R<Vec<u8>> {
        let bytes = self.invoke(&["cat-file", "blob", oid], TEXT, Io::default())?;
        if format.object_name("blob", &bytes) != oid {
            return Err(REFUSED);
        }
        Ok(bytes)
    }

    /// Reads the blob `oid` ([`Run::blob`]) and stores it in the private folder, where the
    /// preparation of a write finds it without the repository's object folder.
    pub(super) fn keep_blob(&self, oid: &str, format: ObjectFormat) -> R<()> {
        let bytes = self.blob(oid, format)?;
        let io = Io {
            input: &bytes,
            ..Io::default()
        };
        let stored = self.prepare(&["hash-object", "-w", "--stdin"], 256, io)?;
        if listing::printed(&stored, format)? != oid {
            return Err(REFUSED);
        }
        Ok(())
    }

    /// Refuses when the repository holds, under the name `oid`, anything but the content the
    /// name stands for: the write takes an object that already has its result's name as it is.
    /// The private folder `shadow` holds that content too; it is put aside first, so Git looks
    /// only where the write will.
    pub(super) fn check_place(&self, shadow: &str, oid: &str, format: ObjectFormat) -> R<()> {
        let (folder, file) = oid.split_at(2);
        let own = paths::join(&paths::join(&paths::join(shadow, "objects"), folder), file);
        std::fs::rename(host(&own)?, host(&paths::join(shadow, "staged"))?)
            .map_err(|_| GitFailure::new(GitError::Unavailable))?;
        if self.query(&["cat-file", "-e", oid], 1)?.is_none() {
            return Ok(());
        }
        // There, and Git cannot always read what it finds: then the write would stop on it.
        match self.blob(oid, format) {
            Err(e) if e.kind == GitError::Unavailable => Err(REFUSED),
            read => read.map(|_| ()),
        }
    }

    /// Puts `entry` in the private index.
    pub(super) fn cache(&self, entry: &IndexEntry) -> R<()> {
        let IndexEntry { name, mode, oid } = entry;
        let args = ["update-index", "--add", "--cacheinfo", mode, oid, name];
        self.prepare(&args, OUTPUT, Io::default()).map(|_| ())
    }

    /// The tree that holds `entry` and nothing else, written in the private folder `shadow`
    /// from an index of that one entry, which replaces the private index; without an entry the
    /// empty tree, which Git knows by its name.
    pub(super) fn tree_of(
        &self,
        shadow: &str,
        entry: Option<&IndexEntry>,
        format: ObjectFormat,
    ) -> R<String> {
        let Some(entry) = entry else {
            return Ok(format.empty_tree().to_owned());
        };
        let index = paths::join(shadow, "index");
        if exists(&index)? {
            std::fs::remove_file(host(&index)?)
                .map_err(|_| GitFailure::new(GitError::Unavailable))?;
        }
        self.cache(entry)?;
        listing::printed(&self.prepare(&["write-tree"], 256, Io::default())?, format)
    }
}
