//! The real disk: `geppio-platform`'s pinned folders, objects opened as themselves, checked
//! renames, removals and exclusive creations, and the standard library where no handle check
//! applies (creating a folder by name inside a held one, listing, resolving a spelling).
//! Every path reaches the system in its verbatim spelling.
use std::io::{Read as _, Seek as _, Write as _};

use geppio_platform::{
    ChildError, CreateOutcome, DIRECTORY, FolderPin, NOT_LOCAL, PinnedFile, REPARSE_POINT,
    RemoveOutcome, RenameOutcome, Status,
};

use super::{Contents, Disk, Entry, Kind, Listed, ListedName, Listing};
use crate::error::FsError;
use crate::name::FileName;
use crate::path::AbsPath;
use crate::witness::{Identity, Witness, same_object};

/// The operating system's disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RealDisk;

/// A folder held open as itself.
pub struct RealHeld {
    pin: FolderPin,
    path: AbsPath,
    identity: Identity,
}

/// A new file still held, with the name it was created with.
pub struct RealStaged {
    file: PinnedFile,
    name: FileName,
    witness: Witness,
}

/// The kind of an object from its status.
fn kind_of(status: &Status) -> Kind {
    let attributes = status.stamp.attributes;
    if attributes & REPARSE_POINT != 0 {
        if geppio_platform::name_surrogate(status.reparse_tag) {
            Kind::Link
        } else {
            Kind::Placeholder
        }
    } else if attributes & NOT_LOCAL != 0 {
        Kind::Placeholder
    } else if attributes & DIRECTORY != 0 {
        Kind::Folder
    } else {
        Kind::File
    }
}

fn entry_of(status: &Status) -> Entry {
    Entry {
        kind: kind_of(status),
        witness: Witness::of(status),
    }
}

fn io_error(error: &std::io::Error) -> FsError {
    match error.kind() {
        std::io::ErrorKind::NotFound => FsError::Missing,
        std::io::ErrorKind::AlreadyExists => FsError::Exists,
        std::io::ErrorKind::PermissionDenied => FsError::Refused,
        _ => FsError::Io,
    }
}

fn child_error(error: ChildError) -> FsError {
    match error {
        ChildError::Missing => FsError::Missing,
        ChildError::Elsewhere => FsError::Changed,
        ChildError::Failed => FsError::Io,
    }
}

fn rename_outcome(outcome: RenameOutcome) -> Result<(), FsError> {
    match outcome {
        RenameOutcome::Moved => Ok(()),
        RenameOutcome::Exists => Err(FsError::Exists),
        RenameOutcome::Denied => Err(FsError::Refused),
        RenameOutcome::Unknown => Err(FsError::Unconfirmed),
    }
}

/// A canonical spelling as an [`AbsPath`]: `\\?\UNC\server\share\…` becomes
/// `\\server\share\…` and `\\?\C:\…` becomes `C:\…`.
fn plain(canonical: &str) -> Result<AbsPath, FsError> {
    let text = match canonical.strip_prefix(r"\\?\UNC\") {
        Some(network) => format!(r"\\{network}"),
        None => canonical
            .strip_prefix(r"\\?\")
            .unwrap_or(canonical)
            .to_owned(),
    };
    AbsPath::parse(&text)
}

/// A listed name as enumerated (UTF-16 on Windows, so an unpaired surrogate is kept as
/// invalid).
fn listed_name(name: &std::ffi::OsStr) -> ListedName {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        let units: Vec<u16> = name.encode_wide().collect();
        String::from_utf16(&units).map_or(ListedName::Invalid, ListedName::Text)
    }
    #[cfg(not(windows))]
    {
        name.to_str().map_or(ListedName::Invalid, |text| {
            ListedName::Text(text.to_owned())
        })
    }
}

/// The kind of a listed entry, from what the enumeration reported (nothing is opened).
fn listed_kind(entry: &std::fs::DirEntry) -> Result<Kind, FsError> {
    let metadata = entry.metadata().map_err(|e| io_error(&e))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        let attributes = metadata.file_attributes();
        Ok(if attributes & REPARSE_POINT != 0 {
            if metadata.file_type().is_symlink() {
                Kind::Link
            } else {
                Kind::Placeholder
            }
        } else if attributes & NOT_LOCAL != 0 {
            Kind::Placeholder
        } else if attributes & DIRECTORY != 0 {
            Kind::Folder
        } else {
            Kind::File
        })
    }
    #[cfg(not(windows))]
    {
        let kind = metadata.file_type();
        Ok(if kind.is_symlink() {
            Kind::Link
        } else if kind.is_dir() {
            Kind::Folder
        } else if kind.is_file() {
            Kind::File
        } else {
            Kind::Other
        })
    }
}

impl Disk for RealDisk {
    type Held = RealHeld;
    type Staged = RealStaged;

    fn status(&self, path: &AbsPath) -> Result<Option<Entry>, FsError> {
        geppio_platform::file_status(&path.verbatim())
            .map(|status| status.as_ref().map(entry_of))
            .map_err(|_| FsError::Io)
    }

    fn canonical(&self, path: &AbsPath) -> Result<AbsPath, FsError> {
        let canonical = std::fs::canonicalize(path.verbatim()).map_err(|e| io_error(&e))?;
        plain(canonical.to_str().ok_or(FsError::Path)?)
    }

    fn hold(&self, path: &AbsPath, expected: &Identity) -> Result<RealHeld, FsError> {
        let entry = self.status(path)?.ok_or(FsError::Missing)?;
        entry.plain_folder()?;
        if !same_object(&entry.witness.identity, expected) {
            return Err(FsError::Changed);
        }
        let pin =
            geppio_platform::pin_folder(&path.verbatim(), *expected).ok_or(FsError::Changed)?;
        // The identity of the folder actually held, read from its own handle.
        let identity = pin.identity().ok_or(FsError::Io)?;
        if !same_object(&identity, expected) {
            return Err(FsError::Changed);
        }
        Ok(RealHeld {
            pin,
            path: path.clone(),
            identity,
        })
    }

    fn hold_child(&self, parent: &RealHeld, name: &FileName) -> Result<RealHeld, FsError> {
        let path = parent.path.join(name)?;
        let entry = self.status(&path)?.ok_or(FsError::Missing)?;
        entry.plain_folder()?;
        let pin = geppio_platform::pin_child(&parent.pin, name.as_str()).ok_or(FsError::Changed)?;
        // The identity of the folder actually held, read from its own handle.
        let identity = pin.identity().ok_or(FsError::Io)?;
        Ok(RealHeld {
            pin,
            path,
            identity,
        })
    }

    fn held_name(&self, held: &RealHeld) -> Option<String> {
        held.pin.volume_name()
    }

    fn held_named(&self, held: &RealHeld, name: &str) -> bool {
        held.pin.named(name)
    }

    fn held_path<'a>(&self, held: &'a RealHeld) -> &'a AbsPath {
        &held.path
    }

    fn held_identity(&self, held: &RealHeld) -> Identity {
        held.identity
    }

    fn create_folder(&self, parent: &RealHeld, name: &FileName) -> Result<(), FsError> {
        std::fs::create_dir(parent.path.join(name)?.verbatim()).map_err(|e| io_error(&e))
    }

    /// The child opened as itself and checked to be directly inside the held folder: an
    /// object reached elsewhere is [`FsError::Changed`], never answered.
    fn entry(&self, parent: &RealHeld, name: &FileName) -> Result<Option<Entry>, FsError> {
        geppio_platform::status_in(&parent.pin, name.as_str())
            .map(|status| status.as_ref().map(entry_of))
            .map_err(child_error)
    }

    fn read(
        &self,
        parent: &RealHeld,
        name: &FileName,
        limit: usize,
    ) -> Result<Option<Contents>, FsError> {
        let Some(before) = self.entry(parent, name)? else {
            return Ok(None);
        };
        before.plain_file()?;
        let size = before.witness.size;
        if size > limit as u64 {
            return Err(FsError::TooLarge);
        }
        // Opened as itself and checked to be directly inside the held folder.
        let file = geppio_platform::open_read_in(&parent.pin, name.as_str()).map_err(|error| {
            match child_error(error) {
                FsError::Missing => FsError::Changed,
                other => other,
            }
        })?;
        let same = |file: &std::fs::File| {
            geppio_platform::handle_status(file).is_some_and(|s| Witness::of(&s) == before.witness)
        };
        if !same(&file) {
            return Err(FsError::Changed);
        }
        let mut bytes = Vec::with_capacity(usize::try_from(size).map_err(|_| FsError::TooLarge)?);
        (&file)
            .take(size + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| io_error(&e))?;
        let after = self.entry(parent, name)?.map(|entry| entry.witness);
        if bytes.len() as u64 != size || !same(&file) || after != Some(before.witness) {
            return Err(FsError::Changed);
        }
        Ok(Some(Contents {
            bytes,
            witness: before.witness,
        }))
    }

    fn create(
        &self,
        parent: &RealHeld,
        name: &FileName,
        bytes: &[u8],
    ) -> Result<RealStaged, FsError> {
        let file =
            geppio_platform::create_in(&parent.pin, name.as_str()).map_err(
                |outcome| match outcome {
                    CreateOutcome::Exists => FsError::Exists,
                    CreateOutcome::Denied => FsError::Refused,
                    CreateOutcome::Unknown => FsError::Unconfirmed,
                },
            )?;
        // Written, flushed and read back through the held handle; any failure drops `file`,
        // which deletes it through that handle.
        let written = file.file().and_then(|mut handle| {
            handle.write_all(bytes).ok()?;
            handle.sync_all().ok()?;
            handle.seek(std::io::SeekFrom::Start(0)).ok()?;
            let mut back = Vec::with_capacity(bytes.len());
            handle
                .take(bytes.len() as u64 + 1)
                .read_to_end(&mut back)
                .ok()?;
            let status = geppio_platform::handle_status(handle)?;
            (back == bytes).then(|| Witness::of(&status))
        });
        let witness = written.ok_or(FsError::Io)?;
        Ok(RealStaged {
            file,
            name: name.clone(),
            witness,
        })
    }

    fn staged_witness(&self, staged: &RealStaged) -> Witness {
        staged.witness
    }

    fn replace(
        &self,
        parent: &RealHeld,
        staged: &mut RealStaged,
        target: &FileName,
    ) -> Result<(), FsError> {
        rename_outcome(staged.file.rename_replace(&parent.pin, target.as_str()))
    }

    fn keep(&self, parent: &RealHeld, staged: RealStaged) -> Result<Witness, FsError> {
        let RealStaged {
            mut file,
            name,
            witness,
        } = staged;
        file.keep();
        file.close();
        match self.entry(parent, &name) {
            Ok(Some(entry)) if entry.kind == Kind::File && entry.witness.same_object(&witness) => {
                Ok(entry.witness)
            }
            _ => Err(FsError::Unconfirmed),
        }
    }

    fn discard(&self, staged: RealStaged) -> bool {
        staged.file.discard()
    }

    fn rename(
        &self,
        parent: &RealHeld,
        from: &FileName,
        expected: &Witness,
        to: &FileName,
        replace: bool,
    ) -> Result<(), FsError> {
        let entry = self.entry(parent, from)?.ok_or(FsError::Missing)?;
        entry.plain_file()?;
        if entry.witness != *expected {
            return Err(FsError::Changed);
        }
        let source = parent.path.join(from)?.verbatim();
        let identity = expected.identity;
        rename_outcome(if replace {
            geppio_platform::rename_replace(&parent.pin, &source, to.as_str(), identity)
        } else {
            geppio_platform::rename_no_replace(&parent.pin, &source, to.as_str(), identity)
        })
    }

    fn remove(
        &self,
        parent: &RealHeld,
        name: &FileName,
        expected: &Witness,
    ) -> Result<(), FsError> {
        let entry = self.entry(parent, name)?.ok_or(FsError::Missing)?;
        entry.plain_file()?;
        if entry.witness != *expected {
            return Err(FsError::Changed);
        }
        match geppio_platform::remove_in(&parent.pin, name.as_str(), expected.identity) {
            RemoveOutcome::Removed => Ok(()),
            RemoveOutcome::Denied => Err(FsError::Refused),
        }
    }

    /// Lists the held folder by its path, once that path is checked to lead to the held
    /// folder (the enumeration itself goes by path, not through the held handle).
    fn list<'a>(&'a self, parent: &'a RealHeld) -> Result<Listing<'a>, FsError> {
        if !parent.pin.path_leads_here() {
            return Err(FsError::Changed);
        }
        let entries = std::fs::read_dir(parent.path.verbatim()).map_err(|e| io_error(&e))?;
        Ok(Box::new(entries.map(|entry| {
            let entry = entry.map_err(|e| io_error(&e))?;
            Ok(Listed {
                name: listed_name(&entry.file_name()),
                kind: listed_kind(&entry)?,
            })
        })))
    }

    /// A random number drawn once per process plus a counter: never the same twice in a
    /// process, and unlikely to meet another process's.
    fn unique(&self) -> u64 {
        use std::hash::{BuildHasher as _, Hasher as _};
        static SALT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let salt = *SALT.get_or_init(|| {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos());
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u128(nanos);
            hasher.write_u32(std::process::id());
            hasher.finish()
        });
        salt.wrapping_add(COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests;
