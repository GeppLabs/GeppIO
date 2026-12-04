//! The remembered project's file system side:
//! [`Memory`] reads and writes `workspace-session.v1.json` in the native profile (the folder
//! of `workbench.json`, never `%APPDATA%\geppio`).
//!
//! The schema, validation and serialization are `geppio_core::workspace`; this module only
//! moves bytes, with these checks:
//! - The profile folder and every ancestor are plain directories (not links or junctions);
//!   their identity chain and the canonical folder must be the same before and after each
//!   read.
//! - The session file must be a regular single-link file (a hard link is refused) of at most
//!   512 KiB. It is opened as itself (a link is not followed), its identity, size and write
//!   time are compared on the path and on the handle before and after a bounded read.
//! - A write re-reads the file and compares it with the witness of the last read or write
//!   (here the identity key plus the bytes themselves, so no digest is needed), creates the
//!   one fixed staging file `.workspace-session.v1.tmp` exclusively, writes and flushes it,
//!   re-reads the file again, renames the staging file over it, reads the result back and
//!   compares the bytes. A failure leaves the existing file as it was (the staging file it
//!   created is removed) and keeps reporting the metadata error until "Esquecer recuperação
//!   local", which may also remove an abandoned staging file and reset an oversized file
//!   using stat-only witnesses.
//!
//! Every method runs on a background thread while the Explorer holds no other operation.
//! This is path-based IO with the same residual exposure as any path-based check: a same-user
//! process can race the checks; flush and rename are not verified power-loss durability.
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use geppio_core::workspace::{self, Invalid, Missing, OpenTabs, WorkspaceRecord, WorkspaceState};

/// The identity, link count, size, write time, change time and attributes of a regular
/// file, compared on the path and on the open handle. Also the
/// witness of the draft recovery slots ([`crate::draft_fs`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stat(String);

impl Stat {
    /// Whether both stats name the same file (volume, file index and creation time), even
    /// after a rename changed its other fields.
    pub(crate) fn same_file(&self, other: &Stat) -> bool {
        let identity = |s: &Stat| s.0.splitn(4, ':').take(3).collect::<Vec<_>>().join(":");
        identity(self) == identity(other)
    }
}

/// What a read observed: absent, or the file's stat and its bytes (`None` for an oversized
/// file read for "Esquecer", which is never read).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Witness {
    stat: Stat,
    bytes: Option<Vec<u8>>,
}

/// The profile folder as one read saw it: its canonical path and its ancestors' identities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Folder {
    pub(crate) canonical: PathBuf,
    chain: String,
    /// The folder's own identity (the chain's first entry), to pin it during a write.
    pub(crate) identity: crate::platform::Identity,
}

/// One read of the session file.
struct Raw {
    folder: Folder,
    path: PathBuf,
    key: Option<Witness>,
}

/// The file cannot be confirmed (any IO failure, link, change or invalid content).
#[derive(Debug)]
pub(crate) struct Failed;

/// The remembered project: the core state plus the witness of the file and the profile.
#[derive(Clone, Debug)]
pub struct Memory {
    profile: Option<PathBuf>,
    loaded: bool,
    witness: Option<Witness>,
    pub state: WorkspaceState,
    /// The remembered files the last restoration could not open (`missingFiles`).
    pub missing: Option<Missing>,
    /// The navigation grant's generation the last Explorer operation left: a remembered
    /// state built for another one is stale and is not written.
    pub generation: u64,
}

fn key_of(stamp: crate::platform::Stamp, meta: &std::fs::Metadata) -> Stat {
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let id = stamp.identity;
    Stat(format!(
        "{}:{}:{}:{}:{}:{}:{}:{}",
        id.volume_serial,
        id.file_index,
        id.creation_time,
        id.links,
        meta.len(),
        modified,
        stamp.change_time,
        stamp.attributes
    ))
}

/// `lstat` of a session file: `Ok(None)` when it does not exist; a link, a non-regular file
/// or a hard-linked file is refused.
pub(crate) fn stat_path(path: &Path) -> Result<Option<(Stat, u64)>, Failed> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Failed),
    };
    if !meta.file_type().is_file() || meta.file_type().is_symlink() {
        return Err(Failed);
    }
    let stamp = crate::platform::file_stamp(path.to_str().ok_or(Failed)?).ok_or(Failed)?;
    if stamp.identity.links != 1 {
        return Err(Failed);
    }
    Ok(Some((key_of(stamp, &meta), meta.len())))
}

/// `fstat` of an open session file.
pub(crate) fn stat_handle(file: &std::fs::File) -> Result<Stat, Failed> {
    let meta = file.metadata().map_err(|_| Failed)?;
    let stamp = crate::platform::handle_stamp(file).ok_or(Failed)?;
    Ok(key_of(stamp, &meta))
}

/// `profileDirectory`: every ancestor that exists must be a plain directory (not a link or
/// junction) before anything is created; the folder is then created when missing, and it
/// and every ancestor must be a plain directory. Their identities form the chain, and the
/// canonical path is where the files live.
pub(crate) fn profile_folder(profile: Option<&Path>) -> Result<Folder, Failed> {
    let profile = profile.ok_or(Failed)?;
    if !profile.is_absolute() {
        return Err(Failed);
    }
    for ancestor in profile.ancestors() {
        match std::fs::symlink_metadata(ancestor) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(Failed),
        }
    }
    std::fs::create_dir_all(profile).map_err(|_| Failed)?;
    let mut chain = Vec::new();
    let mut identity = None;
    for ancestor in profile.ancestors() {
        let meta = std::fs::symlink_metadata(ancestor).map_err(|_| Failed)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(Failed);
        }
        let id = crate::platform::file_identity(ancestor.to_str().ok_or(Failed)?).ok_or(Failed)?;
        identity.get_or_insert(id);
        chain.push(format!(
            "{}:{}:{}",
            id.volume_serial, id.file_index, id.creation_time
        ));
    }
    Ok(Folder {
        canonical: std::fs::canonicalize(profile).map_err(|_| Failed)?,
        chain: chain.join("/"),
        identity: identity.ok_or(Failed)?,
    })
}

/// Opens a file as itself (a link is not followed) for reading.
pub(crate) fn open_read(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_FLAG_OPEN_REPARSE_POINT.
        options.custom_flags(0x0020_0000);
    }
    options.open(path)
}

impl Memory {
    /// The memory of the profile folder `profile`; without one, every read fails and the
    /// popover reports the metadata error (persistence is off).
    pub fn new(profile: Option<PathBuf>) -> Self {
        Self {
            profile,
            loaded: false,
            witness: None,
            state: WorkspaceState::default(),
            missing: None,
            generation: 0,
        }
    }

    fn folder(&self) -> Result<Folder, Failed> {
        profile_folder(self.profile.as_deref())
    }

    /// `raw`: one confirmed read of the session file. `forget` accepts an oversized file
    /// with a stat-only witness instead of refusing it.
    fn raw(&self, forget: bool) -> Result<Raw, Failed> {
        let folder = self.folder()?;
        let path = folder.canonical.join(workspace::FILE);
        let unchanged = |folder: &Folder| self.folder().is_ok_and(|after| after == *folder);
        let Some((before, size)) = stat_path(&path)? else {
            if !unchanged(&folder) {
                return Err(Failed);
            }
            return Ok(Raw {
                folder,
                path,
                key: None,
            });
        };
        if size > workspace::LIMIT as u64 {
            if !forget
                || !unchanged(&folder)
                || stat_path(&path)?.map(|(stat, _)| stat) != Some(before.clone())
            {
                return Err(Failed);
            }
            return Ok(Raw {
                folder,
                path,
                key: Some(Witness {
                    stat: before,
                    bytes: None,
                }),
            });
        }
        let file = open_read(&path).map_err(|_| Failed)?;
        if stat_handle(&file)? != before {
            return Err(Failed);
        }
        let mut bytes = Vec::new();
        (&file)
            .take(workspace::LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Failed)?;
        if bytes.len() > workspace::LIMIT
            || stat_handle(&file)? != before
            || stat_path(&path)?.map(|(stat, _)| stat) != Some(before.clone())
        {
            return Err(Failed);
        }
        drop(file);
        if !unchanged(&folder) {
            return Err(Failed);
        }
        Ok(Raw {
            folder,
            path,
            key: Some(Witness {
                stat: before,
                bytes: Some(bytes),
            }),
        })
    }

    /// `load`, once: a missing file is the default record, a valid one is adopted; a failed
    /// read or invalid content is the metadata error with the preference off, and the file
    /// is left untouched.
    pub fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        match self.raw(false) {
            Ok(raw) => {
                let record = match raw.key.as_ref().and_then(|w| w.bytes.as_deref()) {
                    None => Ok(None),
                    Some(bytes) => workspace::parse(bytes).map(Some),
                };
                self.witness = raw.key;
                self.state.loaded(record);
            }
            Err(Failed) => self.state.loaded(Err(Invalid)),
        }
    }

    /// `save`: writes `candidate` in sequence; any failure keeps the file
    /// and reports the metadata error.
    fn save(&mut self, candidate: WorkspaceRecord, forget: bool) -> Result<(), Failed> {
        self.load();
        let result = self.write(&candidate, forget);
        match result {
            Ok(witness) => {
                self.witness = Some(witness);
                self.state.saved(candidate);
                Ok(())
            }
            Err(Failed) => {
                self.state.failed();
                Err(Failed)
            }
        }
    }

    fn write(&self, candidate: &WorkspaceRecord, forget: bool) -> Result<Witness, Failed> {
        if self.state.error && !forget {
            return Err(Failed);
        }
        let raw = self.raw(forget)?;
        if !forget && raw.key != self.witness {
            return Err(Failed);
        }
        let bytes = candidate.serialize().into_bytes();
        if bytes.len() > workspace::LIMIT || workspace::parse(&bytes).as_ref() != Ok(candidate) {
            return Err(Failed);
        }
        let staging = raw.folder.canonical.join(workspace::STAGING);
        if forget {
            // An abandoned staging file from an earlier failure: only a plain single-link
            // file is removed.
            match stat_path(&staging) {
                Ok(None) => {}
                Ok(Some(_)) => std::fs::remove_file(&staging).map_err(|_| Failed)?,
                Err(Failed) => return Err(Failed),
            }
        }
        // `create_new` never opens an existing file: the slot is exclusive, and no other
        // handle may open it while it is written and flushed (no sharing).
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            options.share_mode(0);
        }
        let mut file = options.open(&staging).map_err(|_| Failed)?;
        let mut staged = true;
        let result = (|| -> Result<Witness, Failed> {
            file.write_all(&bytes).map_err(|_| Failed)?;
            file.sync_all().map_err(|_| Failed)?;
            drop(file);
            let latest = self.raw(forget)?;
            if latest.key != raw.key || latest.folder != raw.folder {
                return Err(Failed);
            }
            std::fs::rename(&staging, &raw.path).map_err(|_| Failed)?;
            staged = false;
            let confirmed = self.raw(false)?;
            match confirmed.key {
                Some(witness) if witness.bytes.as_deref() == Some(bytes.as_slice()) => Ok(witness),
                _ => Err(Failed),
            }
        })();
        if staged {
            let _ = std::fs::remove_file(&staging);
        }
        result
    }

    /// `record` plus `retainMissing`: the open documents' record, with the files the last
    /// restoration could not open kept; `None` when they no longer fit ([`workspace::Budget`]).
    fn candidate(
        &mut self,
        remember: bool,
        descriptor: Option<(&str, &str)>,
        open: &OpenTabs,
        clean: bool,
    ) -> Option<WorkspaceRecord> {
        let mut candidate = WorkspaceRecord::of_tabs(remember, descriptor, open, clean);
        if let Some(missing) = self.missing.as_mut() {
            missing.retain(&mut candidate).ok()?;
        }
        // `parseWorkspaceRecord(record)` before the queue: a candidate the schema refuses is
        // simply not remembered and never puts the file in error.
        let bytes = candidate.serialize();
        (bytes.len() <= workspace::LIMIT
            && workspace::parse(bytes.as_bytes()).as_ref() == Ok(&candidate))
        .then_some(candidate)
    }

    /// `persist`: with the preference on and a project open, the project and its open
    /// documents (`open`; `clean` after the window close resolved the drafts) are
    /// remembered; the notice clears on success and reports a failure (a write that failed,
    /// or missing files that no longer fit, which keeps the previous record). Without a
    /// project (startup, after a close) the offered history is kept.
    pub fn persist(
        &mut self,
        descriptor: Option<(&str, &str)>,
        open: &OpenTabs,
        clean: bool,
    ) -> bool {
        self.load();
        if !self.state.record.remember || descriptor.is_none() {
            return true;
        }
        let saved = match self.candidate(true, descriptor, open, clean) {
            Some(candidate) => self.save(candidate, false).is_ok(),
            None => false,
        };
        self.state.message = (!saved).then(|| workspace::NOT_REMEMBERED.to_owned());
        saved
    }

    /// `configure`: "Lembrar projeto e abas salvas" writes the open project and documents
    /// (or the empty record) with the new preference; turning it off forgets the missing
    /// files.
    pub fn configure(
        &mut self,
        remember: bool,
        descriptor: Option<(&str, &str)>,
        open: &OpenTabs,
    ) -> bool {
        self.load();
        let Some(candidate) = self.candidate(remember, descriptor, open, false) else {
            return false;
        };
        let ok = self.save(candidate, false).is_ok();
        if ok && !remember {
            self.missing = None;
        }
        ok
    }

    /// `forget`: the empty record with the preference off, even over a damaged or oversized
    /// file; the open project, its files and the Terminal stay as they are.
    pub fn forget(&mut self) -> bool {
        let ok = self.save(WorkspaceRecord::empty(false), true).is_ok();
        if ok {
            self.missing = None;
            self.state.message = Some(workspace::FORGOTTEN.to_owned());
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_core::workspace::METADATA_ERROR;

    /// A disposable profile folder under the canonical temp folder (no links inside).
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let unique = format!(
                "geppio-workspace-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp");
            // The plain drive spelling, as an owner profile is given.
            let temp = PathBuf::from(
                temp.to_str()
                    .expect("unicode")
                    .strip_prefix(r"\\?\")
                    .unwrap_or(temp.to_str().unwrap()),
            );
            Self(temp.join(unique))
        }
        fn file(&self) -> PathBuf {
            self.0.join(workspace::FILE)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const ROOT: (&str, &str) = (r"C:\Projetos\app", "1:2:3/4:5:6");

    #[test]
    fn a_project_is_remembered_and_read_back() {
        let scratch = Scratch::new("round");
        let mut memory = Memory::new(Some(scratch.0.clone()));
        memory.load();
        assert_eq!(memory.state.status().error, None);
        assert!(memory.state.status().remember);
        assert!(memory.persist(Some(ROOT), &OpenTabs::default(), false));
        let text = std::fs::read_to_string(scratch.file()).unwrap();
        assert_eq!(text, WorkspaceRecord::of_root(true, Some(ROOT)).serialize());
        assert!(!scratch.0.join(workspace::STAGING).exists());
        // A new launch offers it without opening anything.
        let mut next = Memory::new(Some(scratch.0.clone()));
        next.load();
        let recovery = next.state.status().recovery.expect("recovery");
        assert_eq!(recovery.name, "app");
        // Turning the preference off removes the remembered identity.
        assert!(next.configure(false, None, &OpenTabs::default()));
        let mut third = Memory::new(Some(scratch.0.clone()));
        third.load();
        assert!(!third.state.status().remember && third.state.status().recovery.is_none());
        // Without a project nothing is written.
        assert!(third.persist(None, &OpenTabs::default(), false));
    }

    #[test]
    fn damaged_or_changed_files_are_kept_until_forgotten() {
        let scratch = Scratch::new("damaged");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.file(), b"{\"schemaVersion\":9}").unwrap();
        let mut memory = Memory::new(Some(scratch.0.clone()));
        memory.load();
        assert_eq!(memory.state.status().error, Some(METADATA_ERROR));
        assert!(
            !memory.persist(Some(ROOT), &OpenTabs::default(), false)
                || !memory.state.record.remember
        );
        assert!(!memory.configure(true, Some(ROOT), &OpenTabs::default()));
        assert_eq!(
            std::fs::read(scratch.file()).unwrap(),
            b"{\"schemaVersion\":9}"
        );
        assert!(memory.forget());
        assert_eq!(memory.state.status().error, None);
        assert_eq!(memory.state.message.as_deref(), Some(workspace::FORGOTTEN));
        assert_eq!(
            std::fs::read_to_string(scratch.file()).unwrap(),
            WorkspaceRecord::empty(false).serialize()
        );
        // Another writer changes the file after the read: the next write refuses it.
        let mut fresh = Memory::new(Some(scratch.0.clone()));
        fresh.load();
        assert!(fresh.configure(true, None, &OpenTabs::default()));
        std::fs::write(
            scratch.file(),
            WorkspaceRecord::of_root(true, Some(ROOT)).serialize(),
        )
        .unwrap();
        assert!(!fresh.persist(Some(ROOT), &OpenTabs::default(), false));
        assert_eq!(fresh.state.status().error, Some(METADATA_ERROR));
        assert_eq!(
            fresh.state.message.as_deref(),
            Some(workspace::NOT_REMEMBERED)
        );
    }

    #[test]
    fn oversized_hard_linked_and_staged_files_are_refused() {
        let scratch = Scratch::new("limits");
        std::fs::create_dir_all(&scratch.0).unwrap();
        std::fs::write(scratch.file(), vec![b' '; workspace::LIMIT + 1]).unwrap();
        let mut memory = Memory::new(Some(scratch.0.clone()));
        memory.load();
        assert_eq!(memory.state.status().error, Some(METADATA_ERROR));
        // An abandoned staging file blocks writes until "Esquecer" removes it.
        std::fs::write(scratch.0.join(workspace::STAGING), b"old").unwrap();
        assert!(memory.forget());
        assert!(!scratch.0.join(workspace::STAGING).exists());
        let mut next = Memory::new(Some(scratch.0.clone()));
        next.load();
        assert_eq!(next.state.status().error, None);
        // A hard-linked session file is refused.
        let link = scratch.0.join("alias.json");
        if std::fs::hard_link(scratch.file(), &link).is_ok() {
            let mut linked = Memory::new(Some(scratch.0.clone()));
            linked.load();
            assert_eq!(linked.state.status().error, Some(METADATA_ERROR));
        }
        // Without a profile, persistence is off and reported.
        let mut none = Memory::new(None);
        none.load();
        assert_eq!(none.state.status().error, Some(METADATA_ERROR));
    }
}
