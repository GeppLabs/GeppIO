//! The slot policy of `DraftStorage`, as pure decisions over what
//! the host found on disk. Three fixed slots share one byte budget: the primary file, a
//! `.previous` backup that exists only while a save rotates, and a `.tmp` staging file.
//!
//! The host owns every file operation and its verification: it inspects a slot without
//! following links (a slot that is not a regular file, is a link or has another hard link
//! is [`Presence::Unsafe`]), reads a file only while its identity witness `W` (volume,
//! file index, times, size…) stays the same, writes exclusively (`create_new`), flushes,
//! reads back and compares, and renames. Any failed check is [`StorageError::Invalid`]; a
//! write whose caller lost its authority is [`StorageError::Stale`].
use super::codec::{
    DraftGeneration, FILE_LIMIT, GenerationError, Invalid, RECOVERY_FILE, decode_generation,
    encode_generation,
};

/// One of the three slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Primary,
    Previous,
    Staging,
}

impl Slot {
    /// The slot's file name in the profile folder.
    pub fn file_name(self) -> &'static str {
        match self {
            Slot::Primary => RECOVERY_FILE,
            Slot::Previous => geppio_fs::ProfileFile::DraftRecoveryPrevious.name(),
            Slot::Staging => geppio_fs::ProfileFile::DraftRecoveryStaging.name(),
        }
    }
}

/// What inspecting a slot found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Presence {
    Absent,
    /// A regular file with a single link.
    Present,
    /// Not a regular file, a link, another hard link, or the inspection failed.
    Unsafe,
}

/// The primary slot's inspection, with the file's witness when present.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inspection<W> {
    Absent,
    File(W),
    Unsafe,
}

/// A slot file read consistently: its decoded generation, its exact bytes and the witness
/// that held during the read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotFile<W> {
    pub generation: DraftGeneration,
    pub bytes: Vec<u8>,
    pub witness: W,
}

/// One slot's read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotRead<W> {
    Missing,
    /// Inspection refused the slot (see [`Presence::Unsafe`]).
    Unsafe,
    /// A regular file that changed during the read, exceeds [`FILE_LIMIT`] or does not
    /// decode.
    Invalid,
    Valid(SlotFile<W>),
}

impl<W> SlotRead<W> {
    /// The read of a regular file whose `bytes` the host read under an unchanged `witness`.
    pub fn from_bytes(bytes: Vec<u8>, witness: W) -> Self {
        if bytes.len() > FILE_LIMIT {
            return SlotRead::Invalid;
        }
        match decode_generation(&bytes) {
            Ok(generation) => SlotRead::Valid(SlotFile {
                generation,
                bytes,
                witness,
            }),
            Err(Invalid) => SlotRead::Invalid,
        }
    }
    pub fn presence(&self) -> Presence {
        match self {
            SlotRead::Missing => Presence::Absent,
            SlotRead::Unsafe => Presence::Unsafe,
            SlotRead::Invalid | SlotRead::Valid(_) => Presence::Present,
        }
    }
    fn file(&self) -> Option<&SlotFile<W>> {
        match self {
            SlotRead::Valid(file) => Some(file),
            _ => None,
        }
    }
}

/// Which slot a load trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trusted {
    Primary,
    /// The primary file is damaged or missing and a rotation left its backup.
    Previous,
    /// Neither file exists: an enabled, empty generation.
    Empty,
}

/// Why a storage operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorageError {
    /// The generation exceeds the quotas (`RecoveryQuota`).
    Quota,
    /// A slot is invalid, changed, or a file operation failed.
    Invalid,
    /// The caller lost its authority before the promotion (`RecoveryStale`).
    Stale,
}

impl From<GenerationError> for StorageError {
    fn from(error: GenerationError) -> Self {
        match error {
            GenerationError::Quota => StorageError::Quota,
            GenerationError::Invalid => StorageError::Invalid,
        }
    }
}

/// One file operation of a write, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WriteStep {
    /// Remove an abandoned staging file (a reset only), checking it did not change.
    RemoveStaging,
    /// Create the staging file exclusively with the plan's bytes, flush it and read it back.
    CreateStaging,
    /// Re-read the primary file (its witness must not have changed), copy its bytes into a
    /// new `.previous` exclusively, flush and read back.
    BackupPrimary,
    /// Check the staging and primary witnesses and the caller's authority (else remove the
    /// staging file, and the backup unless resetting, and fail [`StorageError::Stale`]),
    /// rename the staging file over the primary one, then confirm the primary file is the
    /// staged file with the exact bytes and call [`DraftStorage::promoted`].
    Promote,
    /// Remove `.previous` if present, then call [`DraftStorage::completed`].
    RemovePrevious,
}

/// The bytes to write and the operations that write them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WritePlan {
    pub bytes: Vec<u8>,
    pub steps: Vec<WriteStep>,
}

/// How an explicit inspection resolves the slots (`reconcile`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reconciliation<W> {
    /// The confirmed generation survives only in `.previous` (or nowhere, while empty):
    /// rewrite it with this reset plan; the result is the expected generation.
    Rewrite(WritePlan),
    /// The primary file already holds the confirmed generation: run `steps` (retiring the
    /// abandoned staging and backup files; between them the host re-reads the primary file
    /// and fails [`StorageError::Invalid`] if its witness changed), then call
    /// [`DraftStorage::retired`] with `witness`. The result is `observed`.
    Retire {
        observed: DraftGeneration,
        steps: Vec<WriteStep>,
        witness: W,
    },
}

/// `this.witness`: never loaded, no primary file, or the primary file's witness.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Witness<W> {
    #[default]
    Unknown,
    Absent,
    File(W),
}

/// The storage state that outlives one operation: the primary file's witness after the last
/// load or write, and whether a rotation was interrupted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftStorage<W> {
    witness: Witness<W>,
    /// A backup or staging file was found, or the primary file was damaged: normal writes
    /// stop until a reset or a reconciliation.
    pub interrupted: bool,
}

impl<W> Default for DraftStorage<W> {
    fn default() -> Self {
        Self {
            witness: Witness::Unknown,
            interrupted: false,
        }
    }
}

impl<W: Clone + PartialEq> DraftStorage<W> {
    pub fn new() -> Self {
        Self::default()
    }

    /// `load()`: the primary generation when it reads; else the `.previous` backup of an
    /// interrupted rotation; else, with no file at all, an enabled empty generation. A
    /// damaged primary file without a backup, a damaged needed backup, or a refused backup
    /// or staging slot fails. Any backup or staging file marks the storage interrupted.
    pub fn load(
        &mut self,
        primary: &SlotRead<W>,
        previous: &SlotRead<W>,
        staging: Presence,
    ) -> Result<(DraftGeneration, Trusted), Invalid> {
        // The staging slot is inspected only
        // without a backup.
        self.interrupted = match previous.presence() {
            Presence::Unsafe => return Err(Invalid),
            Presence::Present => true,
            Presence::Absent => match staging {
                Presence::Unsafe => return Err(Invalid),
                Presence::Present => true,
                Presence::Absent => false,
            },
        };
        match primary {
            SlotRead::Unsafe | SlotRead::Invalid => {
                let backup = previous.file().ok_or(Invalid)?;
                self.interrupted = true;
                Ok((backup.generation.clone(), Trusted::Previous))
            }
            SlotRead::Valid(file) => {
                self.witness = Witness::File(file.witness.clone());
                Ok((file.generation.clone(), Trusted::Primary))
            }
            SlotRead::Missing => {
                self.witness = Witness::Absent;
                match previous {
                    SlotRead::Valid(file) => Ok((file.generation.clone(), Trusted::Previous)),
                    SlotRead::Missing => Ok((DraftGeneration::default(), Trusted::Empty)),
                    SlotRead::Unsafe | SlotRead::Invalid => Err(Invalid),
                }
            }
        }
    }

    /// `write(generation, current, reset)`: the plan for a new primary generation. A
    /// normal write needs the primary file unchanged since the last load or write and no
    /// interruption or backup; it backs up the current primary file before promoting. A
    /// reset (enabling, disabling, clearing, or repairing after an inspection) skips those
    /// checks, removes an abandoned staging file and writes no backup.
    pub fn write_plan(
        &self,
        generation: &DraftGeneration,
        reset: bool,
        primary: &Inspection<W>,
        previous: Presence,
        staging: Presence,
    ) -> Result<WritePlan, StorageError> {
        let bytes = encode_generation(generation)?;
        let witness = match primary {
            Inspection::Absent => Witness::Absent,
            Inspection::File(w) => Witness::File(w.clone()),
            Inspection::Unsafe => return Err(StorageError::Invalid),
        };
        if !reset && witness != self.witness {
            return Err(StorageError::Invalid);
        }
        let mut steps = Vec::with_capacity(5);
        if reset {
            match staging {
                Presence::Unsafe => return Err(StorageError::Invalid),
                Presence::Present => steps.push(WriteStep::RemoveStaging),
                Presence::Absent => {}
            }
        } else if self.interrupted || previous != Presence::Absent {
            return Err(StorageError::Invalid);
        }
        steps.push(WriteStep::CreateStaging);
        if !reset && matches!(primary, Inspection::File(_)) {
            steps.push(WriteStep::BackupPrimary);
        }
        steps.push(WriteStep::Promote);
        steps.push(WriteStep::RemovePrevious);
        Ok(WritePlan { bytes, steps })
    }

    /// The promotion was confirmed: the primary file is now `witness`.
    pub fn promoted(&mut self, witness: W) {
        self.witness = Witness::File(witness);
    }

    /// The write finished (the backup is gone).
    pub fn completed(&mut self) {
        self.interrupted = false;
    }

    /// `reconcile(expected, current, attempted)` after the user inspected a failed write:
    /// loads again (which can fail), then accepts only the confirmed generation `expected`
    /// or the `attempted` one; anything else is [`StorageError::Stale`]. The primary file's
    /// re-read is `primary` (an unreadable one counts as missing), the backup's `previous`.
    pub fn reconcile(
        &mut self,
        primary: &SlotRead<W>,
        previous: &SlotRead<W>,
        staging: Presence,
        expected: &DraftGeneration,
        attempted: Option<&DraftGeneration>,
    ) -> Result<Reconciliation<W>, StorageError> {
        let (observed, _) = self
            .load(primary, previous, staging)
            .map_err(|Invalid| StorageError::Invalid)?;
        let bytes = encode_generation(expected)?;
        let observed_bytes = encode_generation(&observed)?;
        if observed_bytes != bytes {
            let matches_attempt = match attempted {
                Some(attempted) => encode_generation(attempted)? == observed_bytes,
                None => false,
            };
            if !matches_attempt {
                return Err(StorageError::Stale);
            }
        }
        match primary.file() {
            Some(file) if file.bytes == observed_bytes => {
                let mut steps = Vec::with_capacity(2);
                match staging {
                    Presence::Unsafe => return Err(StorageError::Invalid),
                    Presence::Present => steps.push(WriteStep::RemoveStaging),
                    Presence::Absent => {}
                }
                match previous.presence() {
                    Presence::Unsafe => return Err(StorageError::Invalid),
                    Presence::Present => steps.push(WriteStep::RemovePrevious),
                    Presence::Absent => {}
                }
                Ok(Reconciliation::Retire {
                    observed,
                    steps,
                    witness: file.witness.clone(),
                })
            }
            _ => {
                let backup = match previous {
                    SlotRead::Valid(file) => Some(file),
                    SlotRead::Missing => None,
                    SlotRead::Unsafe | SlotRead::Invalid => return Err(StorageError::Invalid),
                };
                if backup.is_some_and(|file| file.bytes != bytes)
                    || backup.is_none() && !expected.records.is_empty()
                {
                    return Err(StorageError::Invalid);
                }
                let inspection = match primary {
                    SlotRead::Missing => Inspection::Absent,
                    SlotRead::Unsafe => Inspection::Unsafe,
                    // A reset ignores the primary witness.
                    SlotRead::Invalid | SlotRead::Valid(_) => Inspection::Absent,
                };
                let plan =
                    self.write_plan(expected, true, &inspection, previous.presence(), staging)?;
                Ok(Reconciliation::Rewrite(plan))
            }
        }
    }

    /// A [`Reconciliation::Retire`] finished: the primary file is confirmed.
    pub fn retired(&mut self, witness: W) {
        self.witness = Witness::File(witness);
        self.interrupted = false;
    }
}

#[cfg(test)]
mod tests {
    use super::super::codec::StoredDraft;
    use super::*;

    fn generation(text: &str) -> DraftGeneration {
        DraftGeneration {
            enabled: true,
            records: vec![StoredDraft {
                key: "00000000-0000-4000-8000-000000000001".into(),
                version: "00000000-0000-4000-8000-000000000002".into(),
                name: "a.txt".into(),
                bom: false,
                text: text.into(),
            }],
        }
    }
    fn file(text: &str, witness: u32) -> SlotRead<u32> {
        SlotRead::from_bytes(encode_generation(&generation(text)).unwrap(), witness)
    }

    #[test]
    fn load_trusts_the_primary_then_the_backup() {
        let mut storage = DraftStorage::new();
        let (data, trusted) = storage
            .load(&file("new", 1), &SlotRead::Missing, Presence::Absent)
            .unwrap();
        assert_eq!((data, trusted), (generation("new"), Trusted::Primary));
        assert!(!storage.interrupted);
        // Interrupted after the promotion: the primary file wins, the backup marks it.
        let (data, _) = storage
            .load(&file("new", 1), &file("old", 2), Presence::Absent)
            .unwrap();
        assert_eq!(data, generation("new"));
        assert!(storage.interrupted);
        // A damaged primary file falls back to the backup.
        let (data, trusted) = storage
            .load(&SlotRead::Invalid, &file("old", 2), Presence::Present)
            .unwrap();
        assert_eq!((data, trusted), (generation("old"), Trusted::Previous));
        assert_eq!(
            storage.load(&SlotRead::Invalid, &SlotRead::Missing, Presence::Absent),
            Err(Invalid)
        );
        assert_eq!(
            storage.load(&file("x", 1), &SlotRead::Unsafe, Presence::Absent),
            Err(Invalid)
        );
        // The staging slot is not inspected when a backup exists.
        assert!(
            storage
                .load(&file("x", 1), &file("y", 2), Presence::Unsafe)
                .is_ok()
        );
        let (empty, trusted) = storage
            .load(&SlotRead::Missing, &SlotRead::Missing, Presence::Absent)
            .unwrap();
        assert_eq!(
            (empty, trusted),
            (DraftGeneration::default(), Trusted::Empty)
        );
        assert!(matches!(
            SlotRead::from_bytes(vec![0; 3], 0u32),
            SlotRead::Invalid
        ));
    }

    #[test]
    fn writes_rotate_through_a_backup() {
        let mut storage = DraftStorage::new();
        storage
            .load(&file("a", 1), &SlotRead::Missing, Presence::Absent)
            .unwrap();
        let plan = storage
            .write_plan(
                &generation("b"),
                false,
                &Inspection::File(1),
                Presence::Absent,
                Presence::Absent,
            )
            .unwrap();
        assert_eq!(
            plan.steps,
            [
                WriteStep::CreateStaging,
                WriteStep::BackupPrimary,
                WriteStep::Promote,
                WriteStep::RemovePrevious
            ]
        );
        assert_eq!(
            storage.write_plan(
                &generation("b"),
                false,
                &Inspection::File(9),
                Presence::Absent,
                Presence::Absent
            ),
            Err(StorageError::Invalid),
            "the primary file changed"
        );
        storage.promoted(3);
        storage.completed();
        assert!(
            storage
                .write_plan(
                    &generation("c"),
                    false,
                    &Inspection::File(3),
                    Presence::Present,
                    Presence::Absent
                )
                .is_err(),
            "a leftover backup stops normal writes"
        );
        let reset = storage
            .write_plan(
                &generation("c"),
                true,
                &Inspection::File(7),
                Presence::Present,
                Presence::Present,
            )
            .unwrap();
        assert_eq!(
            reset.steps,
            [
                WriteStep::RemoveStaging,
                WriteStep::CreateStaging,
                WriteStep::Promote,
                WriteStep::RemovePrevious
            ]
        );
    }

    #[test]
    fn reconciliation_keeps_only_confirmed_generations() {
        let mut storage = DraftStorage::new();
        // A promotion happened but the backup remained: retire it, keep the primary file.
        match storage
            .reconcile(
                &file("new", 4),
                &file("old", 2),
                Presence::Absent,
                &generation("old"),
                Some(&generation("new")),
            )
            .unwrap()
        {
            Reconciliation::Retire {
                observed,
                steps,
                witness,
            } => {
                assert_eq!(observed, generation("new"));
                assert_eq!(steps, [WriteStep::RemovePrevious]);
                assert_eq!(witness, 4);
            }
            other => panic!("{other:?}"),
        }
        // Neither confirmed nor attempted: stale.
        assert_eq!(
            storage.reconcile(
                &file("other", 4),
                &SlotRead::Missing,
                Presence::Absent,
                &generation("old"),
                None
            ),
            Err(StorageError::Stale)
        );
        // The primary file is damaged and the backup is the confirmed one: rewrite it.
        assert!(matches!(
            storage.reconcile(
                &SlotRead::Invalid,
                &file("old", 2),
                Presence::Present,
                &generation("old"),
                None
            ),
            Ok(Reconciliation::Rewrite(_))
        ));
    }
}
