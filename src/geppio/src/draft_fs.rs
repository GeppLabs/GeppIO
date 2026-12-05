//! The draft recovery file's operating-system side: the three slots `draft-recovery`,
//! `draft-recovery.previous` and `draft-recovery.tmp` in the data folder
//! ([`geppio_fs::Profile`], [`ProfileFile::DraftRecovery`] and its rotation's slots).
//!
//! The decisions (which slot a load trusts, how a write rotates, how an inspection
//! reconciles) are `geppio_core::document::recovery::storage`; this module only moves
//! bytes through the data folder, whose identity stays the one its first operation found:
//! - A slot is inspected as itself; a link, a non-regular file or a hard-linked file is
//!   refused. A slot is read whole through one handle only while its witness holds on the
//!   path and on the handle, and only up to the file limit.
//! - A write creates the staging file exclusively, writes, flushes and reads it back; a
//!   normal write first copies the primary file into an exclusive `.previous` backup; the
//!   staging file is renamed over the primary one through its own handle only while its
//!   witness and the primary's are unchanged and the caller still has its authority, then the
//!   result is read back and the backup removed. A write that fails before the rename removes
//!   the staging file and the backup it created (each only while it is still the file it
//!   wrote, through its own handle).
//!
//! Every function runs on a background thread, one at a time (the recovery queue). Paths
//! never leave this module: no trace, log or UI text names them. Flush and rename are not
//! verified power-loss durability.
use geppio_core::document::recovery::storage::{
    DraftStorage, Inspection, Presence, Reconciliation, Slot, SlotRead, StorageError, WritePlan,
    WriteStep,
};
use geppio_core::document::recovery::{DraftGeneration, Invalid};
use geppio_fs::{Disk, Profile, ProfileFile, RealDisk, limits};

/// The witness of a slot file.
pub type Witness = geppio_fs::Witness;

/// The data folder failed (missing, refused or changed).
#[derive(Debug)]
struct Failed;

/// The file of a slot in the data folder's layout.
fn slot_file(slot: Slot) -> ProfileFile {
    match slot {
        Slot::Primary => ProfileFile::DraftRecovery,
        Slot::Previous => ProfileFile::DraftRecoveryPrevious,
        Slot::Staging => ProfileFile::DraftRecoveryStaging,
    }
}

/// The storage's file-system state: the data folder and the core slot policy's state.
pub struct Io<D: Disk = RealDisk> {
    profile: Option<Profile<D>>,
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

impl<D: Disk> Io<D> {
    pub fn new(profile: Option<Profile<D>>) -> Self {
        Self {
            profile,
            storage: DraftStorage::new(),
        }
    }

    /// Whether this thread may write the drafts' copies: anywhere without a data folder
    /// (nothing is written), else where the data folder allows it ([`Profile::may_write`]).
    pub fn may_write(&self) -> bool {
        self.profile.as_ref().is_none_or(Profile::may_write)
    }

    fn profile(&self) -> Result<&Profile<D>, Failed> {
        self.profile.as_ref().ok_or(Failed)
    }

    /// `inspectFile`: absent, a safe regular file, or refused.
    fn presence(&self, slot: Slot) -> Result<Presence, Failed> {
        Ok(match self.profile()?.entry(slot_file(slot)) {
            Ok(None) => Presence::Absent,
            Ok(Some(entry)) if entry.plain_file().is_ok() => Presence::Present,
            Ok(Some(_)) => Presence::Unsafe,
            Err(_) => return Err(Failed),
        })
    }

    /// `readSlot`: one consistent read of a slot. `Err` only when the folder itself fails.
    fn read(&self, slot: Slot) -> Result<SlotRead<Witness>, Failed> {
        let profile = self.profile()?;
        let file = slot_file(slot);
        let before = match profile.entry(file) {
            Err(_) => return Err(Failed),
            Ok(None) => return Ok(SlotRead::Missing),
            Ok(Some(entry)) if entry.plain_file().is_err() => return Ok(SlotRead::Unsafe),
            Ok(Some(entry)) => entry.witness,
        };
        if before.size > limits::DRAFT_RECOVERY as u64 {
            return Ok(SlotRead::Invalid);
        }
        Ok(match profile.read(file, limits::DRAFT_RECOVERY) {
            Ok(Some(contents)) if contents.witness == before => {
                SlotRead::from_bytes(contents.bytes, contents.witness)
            }
            _ => SlotRead::Invalid,
        })
    }

    /// `removeSlot`: removes a slot file, through its handle, while it is the file found.
    fn remove(&self, slot: Slot) -> Result<(), StorageError> {
        let profile = self.profile().map_err(|_| StorageError::Invalid)?;
        let file = slot_file(slot);
        match profile.entry(file) {
            Ok(None) => Ok(()),
            Ok(Some(entry)) => profile
                .remove(file, &entry.witness)
                .map_err(|_| StorageError::Invalid),
            Err(_) => Err(StorageError::Invalid),
        }
    }

    /// Removes a slot file this write created, only while it is still that file (`witness`);
    /// an absent slot is already clean.
    fn remove_own(&self, slot: Slot, witness: &Witness) -> Result<(), StorageError> {
        let profile = self.profile().map_err(|_| StorageError::Invalid)?;
        let file = slot_file(slot);
        match profile.entry(file) {
            Ok(None) => Ok(()),
            Ok(Some(entry)) if entry.witness == *witness => profile
                .remove(file, witness)
                .map_err(|_| StorageError::Invalid),
            _ => Err(StorageError::Invalid),
        }
    }

    /// Creates a slot exclusively (never an existing file, held while it is written), writes
    /// `bytes`, flushes and reads them back, and closes it. Returns its witness after the
    /// close, which must name the file the handle wrote; a failure leaves no file behind.
    fn create(&self, slot: Slot, bytes: &[u8]) -> Result<Witness, StorageError> {
        self.profile()
            .map_err(|_| StorageError::Invalid)?
            .create(slot_file(slot), bytes)
            .map_err(|_| StorageError::Invalid)
    }

    /// The primary slot's inspection and the other slots' presence, for a write plan.
    fn inspect(&self) -> Result<(Inspection<Witness>, Presence, Presence), StorageError> {
        let profile = self.profile().map_err(|_| StorageError::Invalid)?;
        let primary = match profile.entry(ProfileFile::DraftRecovery) {
            Ok(None) => Inspection::Absent,
            Ok(Some(entry)) if entry.plain_file().is_ok() => Inspection::File(entry.witness),
            Ok(Some(_)) => Inspection::Unsafe,
            Err(_) => return Err(StorageError::Invalid),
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
                        staged = Some(stat);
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
    fn discard(&self, staged: Option<&Witness>, backup: Option<&Witness>) -> bool {
        let staging = staged.is_none_or(|w| self.remove_own(Slot::Staging, w).is_ok());
        let previous = backup.is_none_or(|w| self.remove_own(Slot::Previous, w).is_ok());
        staging && previous
    }

    /// The write will not be promoted (its caller lost its authority, or the window went):
    /// removes its staging file and backup and fails as stale.
    pub fn abandon(&mut self, prepared: &Prepared) -> StorageError {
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
        let witness_of = |file| {
            self.profile()
                .ok()
                .and_then(|profile| profile.entry(file).ok())
                .map(|entry| entry.map(|entry| entry.witness))
        };
        let unchanged = witness_of(ProfileFile::DraftRecoveryStaging)
            == Some(Some(prepared.staged))
            && witness_of(ProfileFile::DraftRecovery) == Some(prepared.primary);
        // The staging file replaces the primary one through its own handle, while it is the
        // file staged; any failure removes the staging file and the backup (each only while
        // it is still the file written).
        let renamed = unchanged
            && self.profile().is_ok_and(|profile| {
                profile
                    .rename(
                        ProfileFile::DraftRecoveryStaging,
                        &prepared.staged,
                        ProfileFile::DraftRecovery,
                        true,
                    )
                    .is_ok()
            });
        if !renamed {
            self.discard(Some(&prepared.staged), prepared.backup.as_ref());
            return Err(StorageError::Invalid);
        }
        // A rename can change the change time: the identity, the bytes and the witness of
        // the read must agree.
        match self.read(Slot::Primary) {
            Ok(SlotRead::Valid(file))
                if file.witness.same_object(&prepared.staged)
                    && file.bytes == prepared.plan.bytes =>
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
                let prepared = self.prepare(expected, true)?;
                self.promote(&prepared)?;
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

#[cfg(test)]
mod tests;
