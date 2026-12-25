//! The remembered project's file system side:
//! [`Memory`] reads and writes `workspace-session.json` in the data folder
//! ([`geppio_fs::Profile`], never another program's folder).
//!
//! The schema, validation and serialization are `geppio_core::workspace`; this module only
//! moves bytes through the data folder, which opens the file as itself (a link is refused,
//! never followed), refuses a hard-linked file and reads it whole only while its witness
//! holds on the path and on the handle, up to the format's limit
//! ([`geppio_fs::limits::WORKSPACE_SESSION`]).
//!
//! A write re-reads the file and compares it with what the last read or write left (its
//! witness and its bytes), then replaces it atomically while it is still that file
//! ([`geppio_fs::atomic`]): the one fixed staging file `.workspace-session.tmp` is created
//! exclusively, written, flushed and renamed over it, and the result is read back. A failure
//! leaves the existing file as it was and keeps reporting the metadata error until "Esquecer
//! recuperação local", which may also remove an abandoned staging file and reset an
//! oversized file using witness-only observations.
//!
//! Every method runs on a background thread while the Explorer holds no other operation.
use geppio_core::workspace::{self, Invalid, Missing, OpenTabs, WorkspaceRecord, WorkspaceState};
use geppio_fs::{Disk, Expect, FsError, Profile, ProfileFile, RealDisk, Witness, Writer, limits};

/// What a read observed of the session file: its witness and its bytes (`None` for an
/// oversized file observed for "Esquecer", which is never read).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Observed {
    witness: Witness,
    bytes: Option<Vec<u8>>,
}

/// The file cannot be confirmed (any failure, link, change or invalid content).
#[derive(Debug)]
pub(crate) struct Failed;

/// One confirmed read of the session file: `None` when it is absent. `forget` accepts an
/// oversized file with a witness-only observation instead of refusing it.
fn raw<D: Disk>(profile: &Profile<D>, forget: bool) -> Result<Option<Observed>, Failed> {
    match profile.read(ProfileFile::WorkspaceSession, limits::WORKSPACE_SESSION) {
        Ok(read) => Ok(read.map(|contents| Observed {
            witness: contents.witness,
            bytes: Some(contents.bytes),
        })),
        Err(FsError::TooLarge) if forget => {
            let entry = profile
                .entry(ProfileFile::WorkspaceSession)
                .map_err(|_| Failed)?
                .ok_or(Failed)?;
            entry.plain_file().map_err(|_| Failed)?;
            Ok(Some(Observed {
                witness: entry.witness,
                bytes: None,
            }))
        }
        Err(_) => Err(Failed),
    }
}

/// Whether "Remember project and saved tabs" is on in the file of `profile` as it is now: another
/// copy of the application may have changed it. A file that is not there has the default, which is
/// on, and one that cannot be read counts as off. It is asked on the writer's thread, which cannot
/// wait for a [`Memory`]: whoever holds it may be waiting for the writer.
pub fn remembered<D: Disk>(profile: &Profile<D>) -> bool {
    let bytes = match raw(profile, false) {
        Ok(None) => return true,
        Ok(Some(observed)) => observed.bytes,
        Err(Failed) => None,
    };
    let record = bytes.and_then(|bytes| workspace::parse(&bytes).ok());
    record.is_some_and(|record| record.remember)
}

/// The write of [`Memory::write`], on the writer's thread: the file must still hold what the
/// last read or write saw, then it is replaced atomically.
fn write_session<D: Disk>(
    profile: &Profile<D>,
    bytes: Vec<u8>,
    observed: Option<&Observed>,
    forget: bool,
) -> Result<Observed, Failed> {
    let current = raw(profile, forget)?;
    // A change of its witness alone (an attribute another program set) is not a change of
    // its content.
    let same_content = match (&current, observed) {
        (None, None) => true,
        (Some(now), Some(seen)) => now.bytes.is_some() && now.bytes == seen.bytes,
        _ => false,
    };
    if !forget && !same_content {
        return Err(Failed);
    }
    if forget {
        // An abandoned staging file from an earlier failure: only a plain single-link file is
        // removed, while it is the file observed.
        let staging = ProfileFile::WorkspaceSessionStaging;
        if let Some(entry) = profile.entry(staging).map_err(|_| Failed)? {
            profile
                .remove(staging, &entry.witness)
                .map_err(|_| Failed)?;
        }
    }
    let expect = match &current {
        None => Expect::Absent,
        Some(observed) => Expect::Unchanged(observed.witness),
    };
    let witness = profile
        .write(
            ProfileFile::WorkspaceSession,
            &bytes,
            &expect,
            limits::WORKSPACE_SESSION,
        )
        .map_err(|_| Failed)?;
    Ok(Observed {
        witness,
        bytes: Some(bytes),
    })
}

/// The remembered project: the core state plus what the last read or write observed.
#[derive(Clone, Debug)]
pub struct Memory<D: Disk = RealDisk> {
    profile: Option<Profile<D>>,
    /// The writer its writes run on (a test's profile without one is written at once).
    writer: Option<Writer<D>>,
    loaded: bool,
    /// The session file as last observed; `None` when it was absent.
    observed: Option<Observed>,
    pub state: WorkspaceState,
    /// The remembered files the last restoration could not open (`missingFiles`).
    pub missing: Option<Missing>,
    /// The navigation grant's generation the last Explorer operation left: a remembered
    /// state built for another one is stale and is not written.
    pub generation: u64,
}

impl<D: Disk> Memory<D> {
    /// The memory of the data folder `profile`; without one, every read fails and the
    /// popover reports the metadata error (persistence is off).
    pub fn new(profile: Option<Profile<D>>, writer: Option<Writer<D>>) -> Self {
        Self {
            profile,
            writer,
            loaded: false,
            observed: None,
            state: WorkspaceState::default(),
            missing: None,
            generation: 0,
        }
    }

    fn profile(&self) -> Result<&Profile<D>, Failed> {
        self.profile.as_ref().ok_or(Failed)
    }

    /// One confirmed read of the session file ([`raw`]).
    fn raw(&self, forget: bool) -> Result<Option<Observed>, Failed> {
        raw(self.profile()?, forget)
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
            Ok(observed) => {
                let record = match observed.as_ref().and_then(|o| o.bytes.as_deref()) {
                    None => Ok(None),
                    Some(bytes) => workspace::parse(bytes).map(Some),
                };
                self.observed = observed;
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
            Ok(observed) => {
                self.observed = Some(observed);
                self.state.saved(candidate);
                Ok(())
            }
            Err(Failed) => {
                self.state.failed();
                Err(Failed)
            }
        }
    }

    /// Writes `candidate` on the writer's thread and waits for the outcome (this runs off
    /// the interface's thread already).
    fn write(&self, candidate: &WorkspaceRecord, forget: bool) -> Result<Observed, Failed> {
        if self.state.error && !forget {
            return Err(Failed);
        }
        let profile = self.profile()?;
        let bytes = candidate.serialize().into_bytes();
        if bytes.len() > limits::WORKSPACE_SESSION
            || workspace::parse(&bytes).as_ref() != Ok(candidate)
        {
            return Err(Failed);
        }
        let observed = self.observed.clone();
        crate::writes::run(
            profile,
            self.writer.as_ref(),
            ProfileFile::WorkspaceSession,
            move |profile| write_session(profile, bytes, observed.as_ref(), forget),
        )
        .map_err(|_| Failed)?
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
        (bytes.len() <= limits::WORKSPACE_SESSION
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
        self.state.message = (!saved).then(|| workspace::NOT_REMEMBERED.into());
        saved
    }

    /// Whether the preference is on in this copy of the application. A file in error counts as off.
    /// What another copy did since is in the file alone ([`remembered`]).
    pub fn remembers(&self) -> bool {
        self.state.record.remember && !self.state.error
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
            self.state.message = Some(workspace::FORGOTTEN.into());
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use geppio_core::workspace::METADATA_ERROR;

    use super::*;
    use crate::testkit::{MemoryDisk, memory_profile};

    /// The session file's and the staging slot's paths in `profile`.
    fn files(profile: &Profile<MemoryDisk>) -> (String, String) {
        let path = |file| profile.file_path(file).unwrap().as_str().to_owned();
        (
            path(ProfileFile::WorkspaceSession),
            path(ProfileFile::WorkspaceSessionStaging),
        )
    }

    const ROOT: (&str, &str) = (r"C:\Projetos\app", "1:2:3/4:5:6");

    #[test]
    fn a_project_is_remembered_and_read_back() {
        let (disk, profile) = memory_profile("workspace");
        let (file, staging) = files(&profile);
        let mut memory = Memory::new(Some(profile.clone()), None);
        memory.load();
        assert_eq!(memory.state.status().error, None);
        assert!(memory.state.status().remember);
        assert!(memory.persist(Some(ROOT), &OpenTabs::default(), false));
        assert_eq!(
            disk.file(&file).unwrap(),
            WorkspaceRecord::of_root(true, Some(ROOT))
                .serialize()
                .into_bytes()
        );
        assert!(!disk.exists(&staging));
        // A new launch offers it without opening anything.
        let mut next = Memory::new(Some(profile.clone()), None);
        next.load();
        let recovery = next.state.status().recovery.expect("recovery");
        assert_eq!(recovery.name, geppio_i18n::TextArg::Plain("app".into()));
        // Turning the preference off removes the remembered identity.
        assert!(next.configure(false, None, &OpenTabs::default()));
        let mut third = Memory::new(Some(profile), None);
        third.load();
        assert!(!third.state.status().remember && third.state.status().recovery.is_none());
        // Without a project nothing is written.
        assert!(third.persist(None, &OpenTabs::default(), false));
    }

    #[test]
    fn damaged_or_changed_files_are_kept_until_forgotten() {
        let (disk, profile) = memory_profile("workspace");
        let (file, _) = files(&profile);
        disk.add_file(&file, b"{\"schemaVersion\":9}").unwrap();
        let mut memory = Memory::new(Some(profile.clone()), None);
        memory.load();
        assert_eq!(memory.state.status().error, Some(METADATA_ERROR));
        assert!(
            !memory.persist(Some(ROOT), &OpenTabs::default(), false)
                || !memory.state.record.remember
        );
        assert!(!memory.configure(true, Some(ROOT), &OpenTabs::default()));
        assert_eq!(disk.file(&file).unwrap(), b"{\"schemaVersion\":9}");
        assert!(memory.forget());
        assert_eq!(memory.state.status().error, None);
        assert_eq!(memory.state.message, Some(workspace::FORGOTTEN.into()));
        assert_eq!(
            disk.file(&file).unwrap(),
            WorkspaceRecord::empty(false).serialize().into_bytes()
        );
        // Another program rewrites the same content (only its witness moves): writes go on.
        let mut fresh = Memory::new(Some(profile), None);
        fresh.load();
        assert!(fresh.configure(true, None, &OpenTabs::default()));
        let same = disk.file(&file).unwrap();
        disk.write_file(&file, &same).unwrap();
        assert!(fresh.configure(true, None, &OpenTabs::default()));
        assert_eq!(fresh.state.status().error, None);
        // Another writer changes the content after the read: the next write refuses it.
        disk.write_file(
            &file,
            WorkspaceRecord::of_root(true, Some(ROOT))
                .serialize()
                .as_bytes(),
        )
        .unwrap();
        assert!(!fresh.persist(Some(ROOT), &OpenTabs::default(), false));
        assert_eq!(fresh.state.status().error, Some(METADATA_ERROR));
        assert_eq!(fresh.state.message, Some(workspace::NOT_REMEMBERED.into()));
    }

    /// What registers a project asks both: another copy of the application may have changed the
    /// preference since this one read the file, and this one may not have written its own.
    #[test]
    fn the_preference_is_the_one_of_this_copy_and_the_one_of_the_file() {
        let (disk, profile) = memory_profile("workspace");
        let (file, staging) = files(&profile);
        let mut memory = Memory::new(Some(profile.clone()), None);
        memory.load();
        assert!(memory.remembers() && remembered(&profile), "no file yet");
        assert!(memory.persist(Some(ROOT), &OpenTabs::default(), false));
        assert!(memory.remembers() && remembered(&profile));
        let on = disk.file(&file).unwrap();
        let mut other = Memory::new(Some(profile.clone()), None);
        assert!(other.configure(false, None, &OpenTabs::default()));
        assert!(memory.remembers() && !remembered(&profile));
        disk.write_file(&file, &on).unwrap();
        assert!(!other.remembers() && remembered(&profile));
        // The file cannot be read.
        let alias = r"C:\Temp\geppio-test-workspace\alias.json";
        disk.add_hard_link(&file, alias).unwrap();
        assert!(!remembered(&profile));
        disk.remove_entry(alias).unwrap();
        assert!(remembered(&profile));
        // A write failed, and the file is as it was.
        disk.add_file(&staging, b"old").unwrap();
        assert!(!memory.persist(Some(ROOT), &OpenTabs::default(), false));
        assert_eq!(disk.file(&file).unwrap(), on);
        assert!(!memory.remembers() && remembered(&profile));
        disk.write_file(&file, b"damaged").unwrap();
        assert!(!remembered(&profile));
    }

    #[test]
    fn oversized_hard_linked_linked_and_staged_files_are_refused() {
        let (disk, profile) = memory_profile("workspace");
        let (file, staging) = files(&profile);
        disk.add_file(&file, &vec![b' '; limits::WORKSPACE_SESSION + 1])
            .unwrap();
        let mut memory = Memory::new(Some(profile.clone()), None);
        memory.load();
        assert_eq!(memory.state.status().error, Some(METADATA_ERROR));
        // An abandoned staging file blocks writes until "Esquecer" removes it.
        disk.add_file(&staging, b"old").unwrap();
        assert!(memory.forget());
        assert!(!disk.exists(&staging));
        let mut next = Memory::new(Some(profile.clone()), None);
        next.load();
        assert_eq!(next.state.status().error, None);
        // A staging file left by an interrupted write blocks the next write.
        disk.add_file(&staging, b"meio").unwrap();
        assert!(!next.configure(true, None, &OpenTabs::default()));
        assert_eq!(disk.file(&staging).unwrap(), b"meio");
        disk.remove_entry(&staging).unwrap();
        // A hard-linked session file is refused.
        disk.add_hard_link(&file, r"C:\Temp\geppio-test-workspace\alias.json")
            .unwrap();
        let mut linked = Memory::new(Some(profile.clone()), None);
        linked.load();
        assert_eq!(linked.state.status().error, Some(METADATA_ERROR));
        disk.remove_entry(r"C:\Temp\geppio-test-workspace\alias.json")
            .unwrap();
        // A link at the session file is refused, never followed.
        disk.remove_entry(&file).unwrap();
        disk.add_file(r"C:\Temp\outside.json", b"{}").unwrap();
        disk.add_link(&file, r"C:\Temp\outside.json").unwrap();
        let mut through = Memory::new(Some(profile), None);
        through.load();
        assert_eq!(through.state.status().error, Some(METADATA_ERROR));
        assert!(!through.forget(), "a link is never replaced");
        assert_eq!(disk.file(r"C:\Temp\outside.json").unwrap(), b"{}");
        // Without a profile, persistence is off and reported.
        let mut none = Memory::<MemoryDisk>::new(None, None);
        none.load();
        assert_eq!(none.state.status().error, Some(METADATA_ERROR));
    }
}
