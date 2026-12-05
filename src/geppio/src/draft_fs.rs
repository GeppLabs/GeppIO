//! The draft recovery file's operating-system side:
//! the three slots `draft-recovery.v1`, `draft-recovery.v1.previous` and
//! `draft-recovery.v1.tmp` in the native profile folder, next to `workspace-session.v1.json`.
//!
//! The decisions (which slot a load trusts, how a write rotates, how an inspection
//! reconciles) are `geppio_core::document::recovery::storage`; this module only moves
//! bytes, with these checks:
//! - The profile folder follows the remembered project's discipline
//!   ([`crate::workspace_fs::profile_folder`]): it and every ancestor are plain directories,
//!   and its canonical path and identity chain (the lineage) must stay those of the first
//!   access for the life of the storage. Each write phase holds the folder open as itself
//!   ([`geppio_platform::pin_folder`], checked against its identity), so it cannot be
//!   renamed, moved or deleted while the phase runs.
//! - A slot is inspected without following links; a link, a non-regular file or a hard-linked
//!   file is refused. A slot is read only while its witness (identity, links, size, times and
//!   attributes, on the path and on the handle) stays the same, and only up to the file
//!   limit.
//! - A write creates the staging file exclusively (no sharing), flushes it and reads it back;
//!   a normal write first copies the primary file into an exclusive `.previous` backup; the
//!   staging file is renamed over the primary one only while its witness and the primary's
//!   are unchanged and the caller still has its authority, then the result is read back and
//!   the backup removed. A write that fails before the rename removes the staging file and
//!   the backup it created (each only while it is still the file it wrote).
//!
//! Every function runs on a background thread, one at a time (the recovery queue). Paths
//! never leave this module: no trace, log or UI text names them. This is
//! path-based IO; a same-user process can race the checks, and flush and rename are not
//! verified power-loss durability.
use std::io::{Read as _, Write as _};
use std::path::PathBuf;

use geppio_core::document::recovery::storage::{
    DraftStorage, Inspection, Presence, Reconciliation, Slot, SlotRead, StorageError, WritePlan,
    WriteStep,
};
use geppio_core::document::recovery::{DraftGeneration, FILE_LIMIT, Invalid};
use geppio_platform::FolderPin;

use crate::workspace_fs::{
    Failed, Folder, Stat, open_read, profile_folder, stat_handle, stat_path,
};

/// The witness of a slot file.
pub type Witness = Stat;

/// The storage's file-system state: the profile folder, the lineage its first access saw,
/// and the core slot policy's state.
pub struct Io {
    profile: Option<PathBuf>,
    lineage: Option<Folder>,
    pub storage: DraftStorage<Witness>,
}

/// The first phase of a write, before its authority is checked again.
pub struct Prepared {
    plan: WritePlan,
    /// The primary file's witness when the write was planned (`None`: absent).
    primary: Option<Witness>,
    /// The staged file's witness after it was written and closed.
    staged: Witness,
    /// The backup this write created (a normal write over an existing file).
    backup: Option<Witness>,
}

impl Io {
    pub fn new(profile: Option<PathBuf>) -> Self {
        Self {
            profile,
            lineage: None,
            storage: DraftStorage::new(),
        }
    }

    /// The profile folder; its lineage must stay the first one.
    fn folder(&mut self) -> Result<Folder, Failed> {
        let folder = profile_folder(self.profile.as_deref())?;
        if self.lineage.as_ref().is_some_and(|first| *first != folder) {
            return Err(Failed);
        }
        self.lineage = Some(folder.clone());
        Ok(folder)
    }

    /// `location()`: the canonical profile folder.
    fn location(&mut self) -> Result<PathBuf, Failed> {
        Ok(self.folder()?.canonical)
    }

    /// Holds the profile folder open as itself for one write phase.
    fn pin(&mut self) -> Result<FolderPin, StorageError> {
        let folder = self.folder().map_err(|_| StorageError::Invalid)?;
        let path = folder.canonical.to_str().ok_or(StorageError::Invalid)?;
        geppio_platform::pin_folder(path, folder.identity).ok_or(StorageError::Invalid)
    }

    fn slot(&mut self, slot: Slot) -> Result<PathBuf, Failed> {
        Ok(self.location()?.join(slot.file_name()))
    }

    /// `inspectFile`: absent, a safe regular file, or refused.
    fn presence(&mut self, slot: Slot) -> Result<Presence, Failed> {
        let path = self.slot(slot)?;
        Ok(match stat_path(&path) {
            Ok(None) => Presence::Absent,
            Ok(Some(_)) => Presence::Present,
            Err(Failed) => Presence::Unsafe,
        })
    }

    /// `readSlot`: one consistent read of a slot. `Err` only when the folder itself fails.
    fn read(&mut self, slot: Slot) -> Result<SlotRead<Witness>, Failed> {
        let path = self.slot(slot)?;
        let (before, size) = match stat_path(&path) {
            Err(Failed) => return Ok(SlotRead::Unsafe),
            Ok(None) => {
                // Still missing at the same place.
                let again = self.slot(slot)?;
                return Ok(match stat_path(&again) {
                    Ok(None) if again == path => SlotRead::Missing,
                    _ => SlotRead::Invalid,
                });
            }
            Ok(Some(found)) => found,
        };
        if size > FILE_LIMIT as u64 {
            return Ok(SlotRead::Invalid);
        }
        let bytes = (|| -> Result<Vec<u8>, Failed> {
            let file = open_read(&path).map_err(|_| Failed)?;
            if stat_handle(&file)? != before {
                return Err(Failed);
            }
            let mut bytes = Vec::with_capacity(usize::try_from(size).map_err(|_| Failed)?);
            (&file)
                .take(size + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| Failed)?;
            let after = stat_path(&self.slot(slot)?)?.map(|(stat, _)| stat);
            if bytes.len() as u64 != size
                || after.as_ref() != Some(&before)
                || stat_handle(&file)? != before
            {
                return Err(Failed);
            }
            Ok(bytes)
        })();
        Ok(match bytes {
            Ok(bytes) => SlotRead::from_bytes(bytes, before),
            Err(Failed) => SlotRead::Invalid,
        })
    }

    /// `removeSlot`: removes a slot file that did not change between two inspections.
    fn remove(&mut self, slot: Slot) -> Result<(), StorageError> {
        let path = self.slot(slot).map_err(|_| StorageError::Invalid)?;
        let Some((before, _)) = stat_path(&path).map_err(|_| StorageError::Invalid)? else {
            return Ok(());
        };
        let again = self.slot(slot).map_err(|_| StorageError::Invalid)?;
        let after = stat_path(&again).map_err(|_| StorageError::Invalid)?;
        if again != path || after.map(|(stat, _)| stat) != Some(before) {
            return Err(StorageError::Invalid);
        }
        std::fs::remove_file(&path).map_err(|_| StorageError::Invalid)
    }

    /// Removes a slot file this write created, only while it is still that file (`witness`);
    /// an absent slot is already clean.
    fn remove_own(&mut self, slot: Slot, witness: &Witness) -> Result<(), StorageError> {
        let path = self.slot(slot).map_err(|_| StorageError::Invalid)?;
        match stat_path(&path) {
            Ok(None) => Ok(()),
            Ok(Some((stat, _))) if stat == *witness => {
                std::fs::remove_file(&path).map_err(|_| StorageError::Invalid)
            }
            _ => Err(StorageError::Invalid),
        }
    }

    /// Creates a slot exclusively (never an existing file, no sharing while it is written),
    /// writes `bytes`, flushes and closes it. Returns its witness after the close, which
    /// must name the file the handle wrote.
    fn create(&mut self, slot: Slot, bytes: &[u8]) -> Result<Witness, StorageError> {
        let path = self.slot(slot).map_err(|_| StorageError::Invalid)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            options.share_mode(0);
        }
        let mut file = options.open(&path).map_err(|_| StorageError::Invalid)?;
        // The identity of the file this handle created.
        let created = stat_handle(&file);
        let written = file.write_all(bytes).and_then(|()| file.sync_all()).is_ok();
        drop(file);
        let stat = stat_path(&path).ok().flatten().map(|(stat, _)| stat);
        match (created, stat) {
            (Ok(created), Some(stat)) if stat.same_file(&created) => {
                if written {
                    Ok(stat)
                } else {
                    // Still the file it created: it goes.
                    let _ = self.remove_own(slot, &stat);
                    Err(StorageError::Invalid)
                }
            }
            // The handle's identity could not be read: the file this write just created
            // exclusively in the held folder is removed by its slot path rather than left
            // behind for the interrupted path.
            (Err(_), Some(stat)) => {
                let _ = self.remove_own(slot, &stat);
                Err(StorageError::Invalid)
            }
            _ => Err(StorageError::Invalid),
        }
    }

    /// The primary slot's inspection and the other slots' presence, for a write plan.
    fn inspect(&mut self) -> Result<(Inspection<Witness>, Presence, Presence), StorageError> {
        let path = self
            .slot(Slot::Primary)
            .map_err(|_| StorageError::Invalid)?;
        let primary = match stat_path(&path) {
            Ok(None) => Inspection::Absent,
            Ok(Some((stat, _))) => Inspection::File(stat),
            Err(Failed) => Inspection::Unsafe,
        };
        let previous = self
            .presence(Slot::Previous)
            .map_err(|_| StorageError::Invalid)?;
        let staging = self
            .presence(Slot::Staging)
            .map_err(|_| StorageError::Invalid)?;
        Ok((primary, previous, staging))
    }

    /// `load()` at startup: reads the three slots and lets the slot policy decide.
    pub fn load(&mut self) -> Result<DraftGeneration, Invalid> {
        let primary = self.read(Slot::Primary).map_err(|_| Invalid)?;
        let previous = self.read(Slot::Previous).map_err(|_| Invalid)?;
        let staging = self.presence(Slot::Staging).map_err(|_| Invalid)?;
        self.storage
            .load(&primary, &previous, staging)
            .map(|(generation, _)| generation)
    }

    /// A write's first phase: the plan, then removing an abandoned staging file (a reset),
    /// staging the bytes and, for a normal write over an existing file, its backup. A
    /// failure removes the files this phase created.
    pub fn prepare(
        &mut self,
        generation: &DraftGeneration,
        reset: bool,
    ) -> Result<Prepared, StorageError> {
        let _pin = self.pin()?;
        self.prepare_held(generation, reset)
    }

    fn prepare_held(
        &mut self,
        generation: &DraftGeneration,
        reset: bool,
    ) -> Result<Prepared, StorageError> {
        let (primary, previous, staging) = self.inspect()?;
        let plan = self
            .storage
            .write_plan(generation, reset, &primary, previous, staging)?;
        let witness = match primary {
            Inspection::File(stat) => Some(stat),
            _ => None,
        };
        let mut staged: Option<Witness> = None;
        let mut backup: Option<Witness> = None;
        let outcome = (|| -> Result<(), StorageError> {
            for step in &plan.steps {
                match step {
                    WriteStep::RemoveStaging => self.remove(Slot::Staging)?,
                    WriteStep::CreateStaging => {
                        let stat = self.create(Slot::Staging, &plan.bytes)?;
                        staged = Some(stat.clone());
                        match self.read(Slot::Staging) {
                            Ok(SlotRead::Valid(file))
                                if file.witness == stat && file.bytes == plan.bytes => {}
                            _ => return Err(StorageError::Invalid),
                        }
                    }
                    WriteStep::BackupPrimary => {
                        let prior = match self.read(Slot::Primary) {
                            Ok(SlotRead::Valid(file))
                                if Some(&file.witness) == witness.as_ref() =>
                            {
                                file
                            }
                            _ => return Err(StorageError::Invalid),
                        };
                        let stat = self.create(Slot::Previous, &prior.bytes)?;
                        backup = Some(stat);
                        match self.read(Slot::Previous) {
                            Ok(SlotRead::Valid(file)) if file.bytes == prior.bytes => {}
                            _ => return Err(StorageError::Invalid),
                        }
                    }
                    WriteStep::Promote | WriteStep::RemovePrevious => break,
                }
            }
            Ok(())
        })();
        match (outcome, staged) {
            (Ok(()), Some(staged)) => Ok(Prepared {
                plan,
                primary: witness,
                staged,
                backup,
            }),
            (outcome, staged) => {
                self.discard(staged.as_ref(), backup.as_ref());
                Err(outcome.err().unwrap_or(StorageError::Invalid))
            }
        }
    }

    /// Removes the staging file and the backup a failed or abandoned write created, each
    /// only while it is still the file written. Whether both slots are clean.
    fn discard(&mut self, staged: Option<&Witness>, backup: Option<&Witness>) -> bool {
        let staging = staged.is_none_or(|w| self.remove_own(Slot::Staging, w).is_ok());
        let previous = backup.is_none_or(|w| self.remove_own(Slot::Previous, w).is_ok());
        staging && previous
    }

    /// The write will not be promoted (its caller lost its authority, or the window went):
    /// removes its staging file and backup and fails as stale.
    pub fn abandon(&mut self, prepared: &Prepared) -> StorageError {
        let Ok(_pin) = self.pin() else {
            return StorageError::Invalid;
        };
        if self.discard(Some(&prepared.staged), prepared.backup.as_ref()) {
            StorageError::Stale
        } else {
            StorageError::Invalid
        }
    }

    /// A write's second phase: the staged and primary files are unchanged; the staging file
    /// replaces the primary one; the primary file is then the staged file with the exact
    /// bytes; the backup goes. A failure before the rename removes the staging file and the
    /// backup.
    pub fn promote(&mut self, prepared: &Prepared) -> Result<(), StorageError> {
        let _pin = self.pin()?;
        self.promote_held(prepared)
    }

    fn promote_held(&mut self, prepared: &Prepared) -> Result<(), StorageError> {
        let checked = (|| -> Result<(Witness, PathBuf, PathBuf), StorageError> {
            let staging = self
                .slot(Slot::Staging)
                .map_err(|_| StorageError::Invalid)?;
            let primary = self
                .slot(Slot::Primary)
                .map_err(|_| StorageError::Invalid)?;
            let stage = match stat_path(&staging) {
                Ok(Some((stat, _))) if stat == prepared.staged => stat,
                _ => return Err(StorageError::Invalid),
            };
            let latest = stat_path(&primary)
                .map_err(|_| StorageError::Invalid)?
                .map(|(stat, _)| stat);
            if latest != prepared.primary {
                return Err(StorageError::Invalid);
            }
            Ok((stage, staging, primary))
        })();
        let (stage, staging, primary) = match checked {
            Ok(checked) => checked,
            Err(error) => {
                self.discard(Some(&prepared.staged), prepared.backup.as_ref());
                return Err(error);
            }
        };
        if std::fs::rename(&staging, &primary).is_err() {
            self.discard(Some(&prepared.staged), prepared.backup.as_ref());
            return Err(StorageError::Invalid);
        }
        // A rename can change the change time: the identity, the bytes and the witness of
        // the read must agree.
        let confirmed = match stat_path(
            &self
                .slot(Slot::Primary)
                .map_err(|_| StorageError::Invalid)?,
        ) {
            Ok(Some((stat, _))) => stat,
            _ => return Err(StorageError::Invalid),
        };
        match self.read(Slot::Primary) {
            Ok(SlotRead::Valid(file))
                if stage.same_file(&confirmed)
                    && file.bytes == prepared.plan.bytes
                    && file.witness == confirmed =>
            {
                self.storage.promoted(file.witness);
            }
            _ => return Err(StorageError::Invalid),
        }
        if prepared.plan.steps.contains(&WriteStep::RemovePrevious) {
            self.remove(Slot::Previous)?;
            self.storage.completed();
        }
        Ok(())
    }

    /// `reconcile(expected, current, attempted)` after the user asked to check the copies:
    /// accepts the confirmed generation or the attempted one, rewrites a generation that
    /// only the backup holds, or retires the abandoned staging and backup files.
    pub fn reconcile(
        &mut self,
        expected: &DraftGeneration,
        attempted: Option<&DraftGeneration>,
    ) -> Result<DraftGeneration, StorageError> {
        let _pin = self.pin()?;
        let primary = self
            .read(Slot::Primary)
            .map_err(|_| StorageError::Invalid)?;
        let previous = self
            .read(Slot::Previous)
            .map_err(|_| StorageError::Invalid)?;
        let staging = self
            .presence(Slot::Staging)
            .map_err(|_| StorageError::Invalid)?;
        match self
            .storage
            .reconcile(&primary, &previous, staging, expected, attempted)?
        {
            Reconciliation::Rewrite(_) => {
                // A reset write whose authority cannot change while it runs.
                let prepared = self.prepare_held(expected, true)?;
                self.promote_held(&prepared)?;
                Ok(expected.clone())
            }
            Reconciliation::Retire {
                observed,
                steps,
                witness,
            } => {
                if steps.contains(&WriteStep::RemoveStaging) {
                    self.remove(Slot::Staging)?;
                }
                match self.read(Slot::Primary) {
                    Ok(SlotRead::Valid(file)) if file.witness == witness => {}
                    _ => return Err(StorageError::Invalid),
                }
                if steps.contains(&WriteStep::RemovePrevious) {
                    self.remove(Slot::Previous)?;
                }
                self.storage.retired(witness);
                Ok(observed)
            }
        }
    }
}

/// The slot's file in `folder` (tests only).
#[cfg(test)]
fn slot_path(folder: &std::path::Path, slot: Slot) -> PathBuf {
    folder.join(slot.file_name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_core::document::recovery::{StoredDraft, decode_generation};

    /// A disposable profile folder under the canonical temp folder (no links inside).
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let unique = format!(
                "geppio-drafts-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp");
            let text = temp.to_str().expect("unicode");
            let temp = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text));
            Self(temp.join(unique))
        }
        fn file(&self, slot: Slot) -> PathBuf {
            slot_path(&self.0, slot)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn generation(text: &str) -> DraftGeneration {
        DraftGeneration {
            enabled: true,
            records: vec![StoredDraft {
                key: "00000000-0000-4000-8000-000000000001".into(),
                version: crate::bars::uuid(),
                name: "LEIA-ME.md".into(),
                bom: false,
                text: text.into(),
            }],
        }
    }

    fn write(io: &mut Io, generation: &DraftGeneration, reset: bool) -> Result<(), StorageError> {
        let prepared = io.prepare(generation, reset)?;
        io.promote(&prepared)
    }

    #[test]
    fn writes_rotate_and_read_back() {
        let scratch = Scratch::new("rotate");
        let mut io = Io::new(Some(scratch.0.clone()));
        assert_eq!(io.load(), Ok(DraftGeneration::default()));
        let first = generation("um");
        write(&mut io, &first, false).unwrap();
        assert_eq!(
            decode_generation(&std::fs::read(scratch.file(Slot::Primary)).unwrap()),
            Ok(first.clone())
        );
        // A normal write over an existing file backs it up, promotes and drops the backup.
        let second = generation("dois");
        write(&mut io, &second, false).unwrap();
        assert!(!scratch.file(Slot::Previous).exists());
        assert!(!scratch.file(Slot::Staging).exists());
        let mut next = Io::new(Some(scratch.0.clone()));
        assert_eq!(next.load(), Ok(second));
    }

    #[test]
    fn a_changed_file_or_a_lost_authority_refuses_the_write() {
        let scratch = Scratch::new("changed");
        let mut io = Io::new(Some(scratch.0.clone()));
        io.load().unwrap();
        write(&mut io, &generation("a"), false).unwrap();
        // Another writer replaced the file after the last write.
        std::fs::write(scratch.file(Slot::Primary), b"other").unwrap();
        assert_eq!(
            write(&mut io, &generation("b"), false),
            Err(StorageError::Invalid)
        );
        // A reset ignores the old witness and replaces it.
        write(&mut io, &DraftGeneration::default(), true).unwrap();
        // A write whose caller lost its authority leaves no staging or backup file.
        let prepared = io.prepare(&generation("c"), false).unwrap();
        assert!(scratch.file(Slot::Previous).exists());
        assert_eq!(io.abandon(&prepared), StorageError::Stale);
        assert!(!scratch.file(Slot::Staging).exists());
        assert!(!scratch.file(Slot::Previous).exists());
        let mut next = Io::new(Some(scratch.0.clone()));
        assert_eq!(next.load(), Ok(DraftGeneration::default()));
    }

    #[test]
    fn a_refused_promotion_removes_what_the_write_created() {
        let scratch = Scratch::new("refused-promotion");
        let mut io = Io::new(Some(scratch.0.clone()));
        io.load().unwrap();
        write(&mut io, &generation("a"), false).unwrap();
        let prepared = io.prepare(&generation("b"), false).unwrap();
        assert!(scratch.file(Slot::Staging).exists() && scratch.file(Slot::Previous).exists());
        // Another writer replaced the primary file between the two phases.
        std::fs::write(scratch.file(Slot::Primary), b"other").unwrap();
        assert_eq!(io.promote(&prepared), Err(StorageError::Invalid));
        assert!(!scratch.file(Slot::Staging).exists());
        assert!(!scratch.file(Slot::Previous).exists());
        assert_eq!(
            std::fs::read(scratch.file(Slot::Primary)).unwrap(),
            b"other"
        );
        // A staging file someone else changed is not removed.
        let mut fresh = Io::new(Some(scratch.0.clone()));
        std::fs::remove_file(scratch.file(Slot::Primary)).unwrap();
        fresh.load().unwrap();
        let prepared = fresh.prepare(&generation("c"), false).unwrap();
        std::fs::write(scratch.file(Slot::Staging), b"changed").unwrap();
        assert_eq!(fresh.abandon(&prepared), StorageError::Invalid);
        assert!(scratch.file(Slot::Staging).exists());
    }

    #[test]
    fn a_profile_behind_a_junction_is_refused_before_anything_is_created() {
        let scratch = Scratch::new("junction");
        let target = scratch.0.join("target");
        std::fs::create_dir_all(&target).unwrap();
        let link = scratch.0.join("link");
        let made = std::process::Command::new("cmd")
            .arg("/c")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&target)
            .output()
            .is_ok_and(|o| o.status.success());
        // A junction needs no privilege: a failure here must not pass silently.
        assert!(made, "mklink /J failed: the junction check cannot run");
        let mut io = Io::new(Some(link.join("perfil")));
        assert_eq!(io.load(), Err(Invalid));
        assert!(
            !target.join("perfil").exists(),
            "nothing created through it"
        );
        // The junction itself goes, never its target's content.
        std::fs::remove_dir(&link).unwrap();
        assert!(target.exists());
    }

    #[test]
    fn an_interrupted_rotation_needs_an_inspection() {
        let scratch = Scratch::new("interrupted");
        let mut io = Io::new(Some(scratch.0.clone()));
        io.load().unwrap();
        let first = generation("guardado");
        write(&mut io, &first, false).unwrap();
        // A crash left a staging file: the next launch is interrupted and writes stop.
        std::fs::write(scratch.file(Slot::Staging), b"partial").unwrap();
        let mut next = Io::new(Some(scratch.0.clone()));
        assert_eq!(next.load(), Ok(first.clone()));
        assert!(next.storage.interrupted);
        assert_eq!(
            write(&mut next, &generation("x"), false),
            Err(StorageError::Invalid)
        );
        // "Conferir cópias": the primary file holds the confirmed generation; the abandoned
        // staging file is retired and writes resume.
        assert_eq!(next.reconcile(&first, None), Ok(first.clone()));
        assert!(!scratch.file(Slot::Staging).exists());
        assert!(!next.storage.interrupted);
        write(&mut next, &generation("y"), false).unwrap();
        // A damaged primary file with a backup: the backup is trusted and rewritten.
        let backup = std::fs::read(scratch.file(Slot::Primary)).unwrap();
        std::fs::write(scratch.file(Slot::Previous), &backup).unwrap();
        std::fs::write(scratch.file(Slot::Primary), b"\0\0\0\x09damaged").unwrap();
        let mut third = Io::new(Some(scratch.0.clone()));
        let loaded = third.load().unwrap();
        assert_eq!(loaded.records[0].text, "y");
        assert_eq!(third.reconcile(&loaded, None), Ok(loaded.clone()));
        let mut fourth = Io::new(Some(scratch.0.clone()));
        assert_eq!(fourth.load(), Ok(loaded));
        assert!(!scratch.file(Slot::Previous).exists());
    }

    #[test]
    fn refused_slots_and_missing_profiles_fail() {
        let scratch = Scratch::new("refused");
        std::fs::create_dir_all(&scratch.0).unwrap();
        let mut io = Io::new(Some(scratch.0.clone()));
        io.load().unwrap();
        write(&mut io, &generation("a"), false).unwrap();
        // A hard-linked primary file is refused; without a backup the load fails.
        let alias = scratch.0.join("alias");
        if std::fs::hard_link(scratch.file(Slot::Primary), &alias).is_ok() {
            let mut linked = Io::new(Some(scratch.0.clone()));
            assert_eq!(linked.load(), Err(Invalid));
            std::fs::remove_file(&alias).unwrap();
        }
        // An oversized primary file is invalid.
        std::fs::write(scratch.file(Slot::Primary), vec![0u8; FILE_LIMIT + 1]).unwrap();
        let mut big = Io::new(Some(scratch.0.clone()));
        assert_eq!(big.load(), Err(Invalid));
        let mut none = Io::new(None);
        assert_eq!(none.load(), Err(Invalid));
    }
}
