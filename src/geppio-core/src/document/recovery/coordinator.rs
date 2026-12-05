//! `DraftRecovery` with the handling of the read, snapshot, restore, configure and clear
//! requests, as pure state transitions. The persisted key identifies plain text only; a live document binding
//! never survives a revocation.
//!
//! Every operation is serialized through a queue: the host
//! runs one operation at a time, and an operation that returns [`Step::Write`] holds the
//! queue until [`DraftRecovery::written`] receives the storage outcome. Randomness comes from
//! the host's `tokens` source, which must yield fresh lowercase UUID v4 strings
//! ([`super::document_token`]).
use std::collections::BTreeMap;

use super::codec::{DraftGeneration, StoredDraft, document_token, encode_generation};
use super::storage::StorageError;
use super::{DISK_ERROR, Draft, EXPIRED, QUOTA_ERROR, RecoveryStatus, Stale};
use crate::document::registry::DocumentId;
use crate::document::{DOCUMENT_LIMIT, SESSION_COUNT};
use crate::explorer::names::valid_basename;

/// An open document as the coordinator sees it (`DocumentStore.snapshots`): its revision
/// (which changes whenever the confirmed disk state changes), its name, whether it is
/// untitled, its mark and its confirmed disk text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveDocument<'a> {
    pub id: DocumentId,
    pub revision: u64,
    pub name: &'a str,
    pub untitled: bool,
    pub bom: bool,
    pub text: &'a str,
}

/// The refusal of an expired or invalid request: no epoch, disabled, no choices, [`EXPIRED`].
pub fn expired() -> RecoveryStatus {
    RecoveryStatus {
        epoch: String::new(),
        enabled: false,
        choices: Vec::new(),
        error: Some(EXPIRED),
        stale_ids: None,
    }
}

/// The snapshot request check for in-process drafts: a token epoch, a positive
/// safe sequence, one to eight drafts of distinct documents, each at most
/// [`DOCUMENT_LIMIT`] UTF-16 units.
pub fn valid_snapshot(epoch: &str, sequence: u64, drafts: &[Draft]) -> bool {
    document_token(epoch)
        && (1..=9_007_199_254_740_991).contains(&sequence)
        && (1..=SESSION_COUNT).contains(&drafts.len())
        && drafts
            .iter()
            .enumerate()
            .all(|(at, d)| !drafts[..at].iter().any(|o| o.id == d.id))
        && drafts
            .iter()
            .all(|d| d.text.encode_utf16().count() <= DOCUMENT_LIMIT)
}

/// The latest submitted sequence per document (`capture()`).
pub type Captured = BTreeMap<DocumentId, u64>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Binding {
    key: String,
    sequence: u64,
    revision: u64,
}

/// What a confirmed write commits.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Commit {
    /// `adopt`: bind the accepted documents that are still open.
    Adopt(Vec<(DocumentId, Binding)>),
    /// `forget` after a retirement.
    Forget {
        eligible: Vec<DocumentId>,
        ids: Vec<DocumentId>,
    },
    /// Enabling, disabling or clearing: forget pending removals and revoke.
    Reset,
    /// `finish` after the pending removals of a reconciliation.
    FinishRemoval {
        keys: Vec<String>,
        removals: Vec<String>,
    },
}

/// The `current()` of a write.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Authority {
    Epoch(String),
    Snapshot {
        epoch: String,
        sequence: u64,
        documents: Vec<(DocumentId, u64)>,
    },
}

/// What the operation returns after its write.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Then {
    /// The status; a stale write is refused.
    Status,
    /// A snapshot's status; a stale write reports these drafts' stale ids.
    Snapshot(Vec<Draft>),
    /// A retirement: a failed write remembers its keys for removal; stale is ignored.
    Retire(Vec<String>),
}

/// A storage write the coordinator waits for. The host plans it with
/// [`super::storage::DraftStorage::write_plan`] (`generation`, `reset`), checks
/// [`DraftRecovery::is_current`] before the promotion, and reports the outcome to
/// [`DraftRecovery::written`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    generation: DraftGeneration,
    reset: bool,
    commit: Commit,
    epoch: String,
    authority: Authority,
    bindings: Option<Vec<(DocumentId, Binding)>>,
    then: Then,
}

impl Write {
    pub fn generation(&self) -> &DraftGeneration {
        &self.generation
    }
    pub fn reset(&self) -> bool {
        self.reset
    }
}

/// An operation's outcome: a reply now, or after a storage write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Done(RecoveryStatus),
    Write(Write),
}

/// A reconciliation that needs the storage's inspection
/// ([`super::storage::DraftStorage::reconcile`] with `expected` and `attempted`); its
/// result goes to [`DraftRecovery::inspected`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspect {
    epoch: String,
    pub expected: DraftGeneration,
    pub attempted: Option<DraftGeneration>,
}

/// `reconcile(epoch)`'s first step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reconcile {
    Done(RecoveryStatus),
    Storage(Inspect),
}

/// How `configure(epoch, enabled)` or `clear(epoch)` is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    /// The same `enabled`: an explicit inspection ([`DraftRecovery::reconcile`]).
    Reconcile,
    /// Disabling or clearing: show [`super::controls::confirm_dialog`]`(enabled)`; on
    /// "Confirmar" call [`DraftRecovery::reset`], else reply the current status.
    Confirm { enabled: bool },
    /// Enabling: [`DraftRecovery::reset`] at once.
    Reset { enabled: bool },
}

/// Where a restored copy opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestoreTarget {
    /// The untitled document already offered with this copy: activate it.
    Activate(DocumentId),
    /// A new untitled document with the copy's name and mark
    /// (`DocumentStore.create({ name, bom })`); creation can fail at the document limit.
    Create { name: String, bom: bool },
}

/// `restore(epoch, key)`'s decision. After the host activated or created the document it
/// calls [`DraftRecovery::restored`] and adopts `text` as the untitled draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restore {
    pub key: String,
    pub target: RestoreTarget,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Attempt {
    data: DraftGeneration,
    commit: Commit,
    epoch: String,
    bindings: Option<Vec<(DocumentId, Binding)>>,
}

/// `DraftRecovery`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftRecovery {
    data: DraftGeneration,
    bindings: BTreeMap<DocumentId, Binding>,
    submitted: Captured,
    /// Insertion-ordered (`Map` order decides which offered document a restore reuses).
    offered: Vec<(DocumentId, String)>,
    epoch: String,
    sequence: u64,
    error: Option<geppio_i18n::Msg>,
    attempted: Option<Attempt>,
    /// `key:version` of copies to remove once storage is confirmed again.
    pending_removal: Vec<String>,
    /// A copy's name when its document's name is not a valid file name
    /// ([`super::FALLBACK_NAME`], rendered by the host).
    fallback: String,
}

fn record<'a>(records: &'a [StoredDraft], key: &str) -> Option<&'a StoredDraft> {
    records.iter().find(|r| r.key == key)
}

impl DraftRecovery {
    /// The coordinator after the storage load: its generation, or an empty enabled one and
    /// [`DISK_ERROR`] when the load failed or found an interrupted rotation. `fallback` names
    /// a copy whose document's name is not a valid file name.
    pub fn new(
        epoch: String,
        loaded: Result<DraftGeneration, super::Invalid>,
        interrupted: bool,
        fallback: String,
    ) -> Self {
        let failed = loaded.is_err() || interrupted;
        Self {
            data: loaded.unwrap_or_default(),
            bindings: BTreeMap::new(),
            submitted: Captured::new(),
            offered: Vec::new(),
            epoch,
            sequence: 0,
            error: failed.then_some(DISK_ERROR),
            attempted: None,
            pending_removal: Vec::new(),
            fallback,
        }
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }
    /// The confirmed generation.
    pub fn data(&self) -> &DraftGeneration {
        &self.data
    }
    pub fn error(&self) -> Option<geppio_i18n::Msg> {
        self.error
    }

    /// `revoke()`: forgets every live binding and starts epoch `epoch` at sequence 0.
    pub fn revoke(&mut self, epoch: String) {
        self.bindings.clear();
        self.offered.clear();
        self.submitted.clear();
        self.epoch = epoch;
        self.sequence = 0;
    }

    /// `status()` (`recovery:read`): the copies not bound to an open document.
    pub fn status(&self) -> RecoveryStatus {
        let live: Vec<&str> = self.bindings.values().map(|b| b.key.as_str()).collect();
        RecoveryStatus {
            epoch: self.epoch.clone(),
            enabled: self.data.enabled,
            error: self.error,
            choices: self
                .data
                .records
                .iter()
                .filter(|r| !live.contains(&r.key.as_str()))
                .map(StoredDraft::choice)
                .collect(),
            stale_ids: None,
        }
    }

    /// The reply to a stale snapshot: the status with the drafts whose document
    /// or revision is no longer open.
    pub fn stale_reply(&self, drafts: &[Draft], docs: &[LiveDocument]) -> RecoveryStatus {
        RecoveryStatus {
            stale_ids: Some(
                drafts
                    .iter()
                    .filter(|d| {
                        !docs
                            .iter()
                            .any(|doc| doc.id == d.id && doc.revision == d.revision)
                    })
                    .map(|d| d.id)
                    .collect(),
            ),
            ..self.status()
        }
    }

    fn remember_removal(&mut self, generation_records: &[StoredDraft], key: &str) {
        if let Some(r) = record(generation_records, key) {
            let entry = format!("{}:{}", r.key, r.version);
            if !self.pending_removal.contains(&entry) {
                self.pending_removal.push(entry);
            }
        }
    }

    fn authority_current(&self, authority: &Authority, docs: &[LiveDocument]) -> bool {
        match authority {
            Authority::Epoch(epoch) => self.epoch == *epoch,
            Authority::Snapshot {
                epoch,
                sequence,
                documents,
            } => {
                self.epoch == *epoch
                    && documents.iter().all(|(id, revision)| {
                        self.submitted.get(id) == Some(sequence)
                            && docs
                                .iter()
                                .any(|doc| doc.id == *id && doc.revision == *revision)
                    })
            }
        }
    }

    /// Whether `write` still has its caller's authority; the host checks it right before
    /// the promotion and reports [`StorageError::Stale`] otherwise.
    pub fn is_current(&self, write: &Write, docs: &[LiveDocument]) -> bool {
        self.authority_current(&write.authority, docs)
    }

    /// A write of `generation` in this epoch.
    fn request(
        &self,
        generation: DraftGeneration,
        authority: Authority,
        commit: Commit,
        reset: bool,
        bindings: Option<Vec<(DocumentId, Binding)>>,
        then: Then,
    ) -> Write {
        Write {
            generation,
            reset,
            commit,
            epoch: self.epoch.clone(),
            authority,
            bindings,
            then,
        }
    }

    /// `write(candidate, current, commit, reset, bindings)` up to the storage: stale
    /// without authority, skipped (`false`) after a disk error unless resetting.
    fn begin_write(&self, write: Write, docs: &[LiveDocument]) -> Result<Option<Write>, Stale> {
        if !self.authority_current(&write.authority, docs) {
            return Err(Stale);
        }
        if self.error == Some(DISK_ERROR) && !write.reset {
            return Ok(None);
        }
        Ok(Some(write))
    }

    fn commit(
        &mut self,
        commit: Commit,
        docs: &[LiveDocument],
        tokens: &mut dyn FnMut() -> String,
    ) {
        let live = |id: &DocumentId| docs.iter().any(|doc| doc.id == *id);
        match commit {
            Commit::Adopt(accepted) => {
                for (id, binding) in accepted {
                    if live(&id) {
                        self.bindings.insert(id, binding);
                        self.offered.retain(|(offered, _)| *offered != id);
                    }
                }
            }
            Commit::Forget { eligible, ids } => {
                for id in &eligible {
                    self.bindings.remove(id);
                }
                for id in ids.iter().filter(|id| !live(id)) {
                    self.submitted.remove(id);
                    self.offered.retain(|(offered, _)| offered != id);
                }
            }
            Commit::Reset => {
                self.pending_removal.clear();
                self.revoke(tokens());
            }
            Commit::FinishRemoval { keys, removals } => {
                self.bindings.retain(|_, b| !keys.contains(&b.key));
                self.pending_removal.retain(|r| !removals.contains(r));
            }
        }
    }

    /// The storage outcome of `write`: a confirmed write adopts the generation, clears the
    /// error and commits (within the same epoch); a quota failure pauses copies with
    /// [`QUOTA_ERROR`]; any other failure records [`DISK_ERROR`] and remembers the attempt
    /// for a later inspection. Returns the operation's reply.
    pub fn written(
        &mut self,
        write: Write,
        outcome: Result<(), StorageError>,
        docs: &[LiveDocument],
        tokens: &mut dyn FnMut() -> String,
    ) -> RecoveryStatus {
        let ok = match outcome {
            Ok(()) => {
                self.data = write.generation;
                self.attempted = None;
                self.error = None;
                if self.epoch == write.epoch {
                    self.commit(write.commit, docs, tokens);
                }
                true
            }
            Err(StorageError::Stale) => {
                return match &write.then {
                    Then::Status => expired(),
                    Then::Snapshot(drafts) => self.stale_reply(drafts, docs),
                    Then::Retire(_) => self.status(),
                };
            }
            Err(StorageError::Quota) => {
                self.error = Some(QUOTA_ERROR);
                false
            }
            Err(StorageError::Invalid) => {
                self.error = Some(DISK_ERROR);
                self.attempted = Some(Attempt {
                    data: write.generation,
                    commit: write.commit,
                    epoch: write.epoch,
                    bindings: write.bindings,
                });
                false
            }
        };
        if let (false, Then::Retire(keys)) = (ok, &write.then) {
            let records = self.data.records.clone();
            for key in keys {
                self.remember_removal(&records, key);
            }
        }
        self.status()
    }

    /// `recovery:snapshot(epoch, sequence, drafts)`: records the drafts of open documents
    /// whose revision matches. A clean saved document's copy is removed; an unchanged copy
    /// is kept; anything else gets a new version (a new key unless the document is bound or
    /// adopted the offered copy's exact text). An invalid or expired request is refused; a
    /// stale one reports the stale drafts.
    pub fn snapshot(
        &mut self,
        epoch: &str,
        sequence: u64,
        drafts: Vec<Draft>,
        docs: &[LiveDocument],
        tokens: &mut dyn FnMut() -> String,
    ) -> Step {
        if !valid_snapshot(epoch, sequence, &drafts) || self.epoch != epoch {
            return Step::Done(expired());
        }
        match self.snapshot_run(epoch, sequence, &drafts, docs, tokens) {
            Ok(step) => step,
            Err(Stale) => Step::Done(self.stale_reply(&drafts, docs)),
        }
    }

    fn snapshot_run(
        &mut self,
        epoch: &str,
        sequence: u64,
        drafts: &[Draft],
        docs: &[LiveDocument],
        tokens: &mut dyn FnMut() -> String,
    ) -> Result<Step, Stale> {
        if self.epoch != epoch || sequence <= self.sequence {
            return Err(Stale);
        }
        self.sequence = sequence;
        let mut changes = Vec::with_capacity(drafts.len());
        for draft in drafts {
            let doc = docs
                .iter()
                .find(|doc| doc.id == draft.id && doc.revision == draft.revision)
                .ok_or(Stale)?;
            changes.push((draft, *doc));
        }
        for (draft, _) in &changes {
            self.submitted.insert(draft.id, sequence);
        }
        let authority = Authority::Snapshot {
            epoch: epoch.to_owned(),
            sequence,
            documents: changes.iter().map(|(d, _)| (d.id, d.revision)).collect(),
        };
        if !self.authority_current(&authority, docs) {
            return Err(Stale);
        }
        if !self.data.enabled {
            return Ok(Step::Done(self.status()));
        }
        let mut records = self.data.records.clone();
        let mut changed = false;
        let mut accepted: Vec<(DocumentId, Binding)> = Vec::with_capacity(changes.len());
        for (draft, doc) in &changes {
            let original = self
                .offered
                .iter()
                .find(|(id, _)| *id == doc.id)
                .and_then(|(_, key)| record(&records, key));
            // Only exact text adopted by the editor takes over the offered copy.
            let key = match self.bindings.get(&doc.id) {
                Some(binding) => binding.key.clone(),
                None => match original {
                    Some(original) if original.text == draft.text => original.key.clone(),
                    _ => tokens(),
                },
            };
            let name = if valid_basename(doc.name) {
                doc.name
            } else {
                self.fallback.as_str()
            };
            accepted.retain(|(id, _)| *id != doc.id);
            accepted.push((
                doc.id,
                Binding {
                    key: key.clone(),
                    sequence,
                    revision: doc.revision,
                },
            ));
            let at = records.iter().position(|r| r.key == key);
            if !doc.untitled && draft.text == doc.text {
                if let Some(at) = at {
                    records.remove(at);
                    changed = true;
                }
                continue;
            }
            if let Some(old) = at.map(|at| &records[at])
                && old.name == name
                && old.bom == doc.bom
                && old.text == draft.text
            {
                continue;
            }
            let copy = StoredDraft {
                key,
                version: tokens(),
                name: name.to_owned(),
                bom: doc.bom,
                text: draft.text.clone(),
            };
            match at {
                Some(at) => records[at] = copy,
                None => records.push(copy),
            }
            changed = true;
        }
        if !changed {
            self.commit(Commit::Adopt(accepted), docs, tokens);
            return Ok(Step::Done(self.status()));
        }
        let candidate = DraftGeneration {
            enabled: true,
            records,
        };
        match self.begin_write(
            self.request(
                candidate,
                authority,
                Commit::Adopt(accepted.clone()),
                false,
                Some(accepted),
                Then::Snapshot(drafts.to_vec()),
            ),
            docs,
        )? {
            Some(write) => Ok(Step::Write(write)),
            None => Ok(Step::Done(self.status())),
        }
    }

    /// `capture()`: taken before a document operation's native decision; later edits own
    /// later sequences.
    pub fn capture(&self) -> Captured {
        self.submitted.clone()
    }

    /// `retire(ids, captured, current, resolved)` after a document operation resolved `ids`
    /// (saved, clean, released or closed): removes the copies of documents whose binding
    /// the operation covered (captured before it, or a resolved draft equal to the copy).
    /// While the disk error stands, the removals wait for a reconciliation. A stale
    /// retirement does nothing; its reply is informational.
    pub fn retire(
        &mut self,
        ids: &[DocumentId],
        captured: &Captured,
        resolved: &[Draft],
        docs: &[LiveDocument],
    ) -> Step {
        let epoch = self.epoch.clone();
        let covered = |id: &DocumentId, binding: &Binding, records: &[StoredDraft]| {
            if captured.get(id).is_some_and(|&c| binding.sequence <= c) {
                return true;
            }
            resolved
                .iter()
                .find(|d| d.id == *id && d.revision == binding.revision)
                .is_some_and(|draft| {
                    records
                        .iter()
                        .any(|r| r.key == binding.key && r.text == draft.text)
                })
        };
        let eligible: Vec<DocumentId> = ids
            .iter()
            .filter(|id| {
                self.bindings
                    .get(id)
                    .is_some_and(|b| covered(id, b, &self.data.records))
            })
            .copied()
            .collect();
        let mut keys: Vec<String> = Vec::new();
        for id in &eligible {
            let key = &self.bindings[id].key;
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        if self.error == Some(DISK_ERROR) {
            let records = self.data.records.clone();
            for key in &keys {
                self.remember_removal(&records, key);
            }
            if let Some(attempt) = self.attempted.clone().filter(|a| a.epoch == epoch) {
                for id in ids {
                    let binding = attempt
                        .bindings
                        .as_ref()
                        .and_then(|b| b.iter().find(|(bound, _)| bound == id))
                        .map(|(_, b)| b.clone());
                    if let Some(binding) = binding
                        && covered(id, &binding, &attempt.data.records)
                    {
                        self.remember_removal(&attempt.data.records, &binding.key);
                    }
                }
            }
        }
        let records: Vec<StoredDraft> = self
            .data
            .records
            .iter()
            .filter(|r| !keys.contains(&r.key))
            .cloned()
            .collect();
        let forget = Commit::Forget {
            eligible,
            ids: ids.to_vec(),
        };
        if records.len() == self.data.records.len() {
            self.commit(forget, docs, &mut || unreachable!("forget needs no token"));
            return Step::Done(self.status());
        }
        let candidate = DraftGeneration {
            enabled: self.data.enabled,
            records,
        };
        match self.begin_write(
            self.request(
                candidate,
                Authority::Epoch(epoch),
                forget,
                false,
                None,
                Then::Retire(keys.clone()),
            ),
            docs,
        ) {
            Err(Stale) => Step::Done(self.status()),
            Ok(None) => {
                let records = self.data.records.clone();
                for key in &keys {
                    self.remember_removal(&records, key);
                }
                Step::Done(self.status())
            }
            Ok(Some(write)) => Step::Write(write),
        }
    }

    /// `restore(epoch, key)`: the copy must be offered in this epoch. It reopens in the
    /// untitled document it was already offered in, else in a new one.
    pub fn restore(
        &mut self,
        epoch: &str,
        key: &str,
        docs: &[LiveDocument],
    ) -> Result<Restore, Stale> {
        if !document_token(epoch)
            || !document_token(key)
            || self.epoch != epoch
            || !self.status().choices.iter().any(|c| c.key == key)
        {
            return Err(Stale);
        }
        let copy = record(&self.data.records, key).ok_or(Stale)?;
        let offered = self.offered.iter().find(|(id, offered)| {
            offered == key && docs.iter().any(|doc| doc.id == *id && doc.untitled)
        });
        let target = match offered {
            Some((id, _)) => RestoreTarget::Activate(*id),
            None => RestoreTarget::Create {
                name: copy.name.clone(),
                bom: copy.bom,
            },
        };
        Ok(Restore {
            key: key.to_owned(),
            target,
            text: copy.text.clone(),
        })
    }

    /// The restored copy opened in `id`: only that document is offered the copy now.
    pub fn restored(&mut self, restore: &Restore, id: DocumentId) {
        self.offered.retain(|(_, key)| *key != restore.key);
        match self.offered.iter_mut().find(|(offered, _)| *offered == id) {
            Some(entry) => entry.1 = restore.key.clone(),
            None => self.offered.push((id, restore.key.clone())),
        }
    }

    /// `configure(epoch, enabled)`; `None` is an expired request.
    pub fn route_configure(&self, epoch: &str, enabled: bool) -> Option<Route> {
        if !document_token(epoch) || self.epoch != epoch {
            return None;
        }
        Some(if enabled == self.data.enabled {
            Route::Reconcile
        } else if !enabled {
            Route::Confirm { enabled }
        } else {
            Route::Reset { enabled }
        })
    }

    /// `clear(epoch)`: confirm, then reset with the same `enabled`.
    pub fn route_clear(&self, epoch: &str) -> Option<Route> {
        if !document_token(epoch) || self.epoch != epoch {
            return None;
        }
        Some(Route::Confirm {
            enabled: self.data.enabled,
        })
    }

    /// `configure(epoch, enabled)`: an empty generation written as a reset; once confirmed
    /// it drops pending removals and revokes (a new epoch).
    pub fn reset(&mut self, epoch: &str, enabled: bool, docs: &[LiveDocument]) -> Step {
        if self.epoch != epoch {
            return Step::Done(expired());
        }
        let generation = DraftGeneration {
            enabled,
            records: Vec::new(),
        };
        match self.begin_write(
            self.request(
                generation,
                Authority::Epoch(epoch.to_owned()),
                Commit::Reset,
                true,
                None,
                Then::Status,
            ),
            docs,
        ) {
            Ok(Some(write)) => Step::Write(write),
            Ok(None) | Err(Stale) => Step::Done(expired()),
        }
    }

    /// `reconcile(epoch)`: after a disk error, the storage's inspection; after a quota
    /// pause, clearing the error; otherwise the status.
    pub fn reconcile(&mut self, epoch: &str) -> Reconcile {
        if self.epoch != epoch {
            return Reconcile::Done(expired());
        }
        match self.error {
            Some(DISK_ERROR) => Reconcile::Storage(Inspect {
                epoch: epoch.to_owned(),
                expected: self.data.clone(),
                attempted: self.attempted.as_ref().map(|a| a.data.clone()),
            }),
            Some(QUOTA_ERROR) => {
                self.error = None;
                Reconcile::Done(self.status())
            }
            _ => Reconcile::Done(self.status()),
        }
    }

    /// The storage's inspection for `inspect`: the confirmed generation becomes the data;
    /// an attempt it equals commits (the user explicitly inspected a failed write; an
    /// unknown write is never replayed); then the removals that waited are written.
    pub fn inspected(
        &mut self,
        inspect: Inspect,
        result: Result<DraftGeneration, StorageError>,
        docs: &[LiveDocument],
        tokens: &mut dyn FnMut() -> String,
    ) -> Step {
        let Ok(data) = result else {
            return Step::Done(expired());
        };
        if self.epoch != inspect.epoch {
            return Step::Done(expired());
        }
        let attempted = self.attempted.clone();
        let equal = match &attempted {
            Some(attempt) if attempt.epoch == self.epoch => {
                match (encode_generation(&data), encode_generation(&attempt.data)) {
                    (Ok(a), Ok(b)) => a == b,
                    _ => {
                        self.data = data;
                        return Step::Done(expired());
                    }
                }
            }
            _ => false,
        };
        self.data = data;
        if let (true, Some(attempt)) = (equal, attempted) {
            self.commit(attempt.commit, docs, tokens);
        }
        self.error = None;
        self.attempted = None;
        let removals = self.pending_removal.clone();
        if removals.is_empty() || self.epoch != inspect.epoch {
            return Step::Done(self.status());
        }
        let keys: Vec<String> = self
            .data
            .records
            .iter()
            .filter(|r| removals.contains(&format!("{}:{}", r.key, r.version)))
            .map(|r| r.key.clone())
            .collect();
        let records: Vec<StoredDraft> = self
            .data
            .records
            .iter()
            .filter(|r| !keys.contains(&r.key))
            .cloned()
            .collect();
        let finish = Commit::FinishRemoval { keys, removals };
        if records.len() == self.data.records.len() {
            self.commit(finish, docs, tokens);
            return Step::Done(self.status());
        }
        let candidate = DraftGeneration {
            enabled: self.data.enabled,
            records,
        };
        match self.begin_write(
            self.request(
                candidate,
                Authority::Epoch(inspect.epoch),
                finish,
                false,
                None,
                Then::Status,
            ),
            docs,
        ) {
            Ok(Some(write)) => Step::Write(write),
            Ok(None) => Step::Done(self.status()),
            Err(Stale) => Step::Done(expired()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tokens(u64);
    impl Tokens {
        fn next(&mut self) -> String {
            self.0 += 1;
            format!("00000000-0000-4000-8000-{:012}", self.0)
        }
    }
    fn doc(id: u64, revision: u64, untitled: bool, text: &'static str) -> LiveDocument<'static> {
        LiveDocument {
            id: DocumentId(id),
            revision,
            name: if untitled { "Sem título 1" } else { "a.txt" },
            untitled,
            bom: false,
            text,
        }
    }
    fn draft(id: u64, revision: u64, text: &str) -> Draft {
        Draft {
            id: DocumentId(id),
            revision,
            text: text.to_owned(),
        }
    }
    fn write(step: Step) -> Write {
        match step {
            Step::Write(w) => w,
            other => panic!("expected a write, got {other:?}"),
        }
    }

    #[test]
    fn snapshots_write_bind_and_retire_copies() {
        let mut t = Tokens(0);
        let mut tokens = || t.next();
        let epoch = "00000000-0000-4000-8000-000000000999".to_owned();
        let mut r = DraftRecovery::new(
            epoch.clone(),
            Ok(DraftGeneration::default()),
            false,
            "Rascunho".into(),
        );
        let docs = [doc(1, 10, false, "disk"), doc(2, 20, true, "")];
        let step = r.snapshot(
            &epoch,
            1,
            vec![draft(1, 10, "edited"), draft(2, 20, "new")],
            &docs,
            &mut tokens,
        );
        let w = write(step);
        assert_eq!(w.generation().records.len(), 2);
        assert_eq!(
            w.generation().records[0].key,
            "00000000-0000-4000-8000-000000000001"
        );
        assert_eq!(
            w.generation().records[0].version,
            "00000000-0000-4000-8000-000000000002"
        );
        let status = r.written(w, Ok(()), &docs, &mut tokens);
        assert!(
            status.choices.is_empty(),
            "both copies are bound to open tabs"
        );
        // An older sequence is stale.
        let stale = r.snapshot(&epoch, 1, vec![draft(1, 10, "x")], &docs, &mut tokens);
        assert_eq!(
            stale,
            Step::Done(RecoveryStatus {
                stale_ids: Some(vec![]),
                ..r.status()
            })
        );
        // Saving document 1 retires its copy.
        let captured = r.capture();
        let docs = [doc(1, 11, false, "edited"), doc(2, 20, true, "")];
        let w = write(r.retire(&[DocumentId(1)], &captured, &[], &docs));
        assert_eq!(w.generation().records.len(), 1);
        r.written(w, Ok(()), &docs, &mut tokens);
        // A disk failure stops normal writes until an inspection.
        let w = write(r.snapshot(&epoch, 2, vec![draft(2, 20, "newer")], &docs, &mut tokens));
        let status = r.written(w, Err(StorageError::Invalid), &docs, &mut tokens);
        assert_eq!(status.error, Some(DISK_ERROR));
        assert!(matches!(
            r.snapshot(&epoch, 3, vec![draft(2, 20, "newest")], &docs, &mut tokens),
            Step::Done(_)
        ));
        let Reconcile::Storage(inspect) = r.reconcile(&epoch) else {
            panic!("an inspection")
        };
        let attempted = inspect.attempted.clone().unwrap();
        let step = r.inspected(inspect, Ok(attempted), &docs, &mut tokens);
        let Step::Done(status) = step else { panic!() };
        assert_eq!(status.error, None);
        assert_eq!(r.data().records[0].text, "newer");
    }

    #[test]
    fn restore_reset_and_routes() {
        let mut t = Tokens(0);
        let mut tokens = || t.next();
        let epoch = "00000000-0000-4000-8000-000000000999".to_owned();
        let copy = StoredDraft {
            key: "00000000-0000-4000-8000-000000000500".into(),
            version: "00000000-0000-4000-8000-000000000501".into(),
            name: "notes.md".into(),
            bom: true,
            text: "texto".into(),
        };
        let generation = DraftGeneration {
            enabled: true,
            records: vec![copy.clone()],
        };
        let mut r = DraftRecovery::new(epoch.clone(), Ok(generation), true, "Rascunho".into());
        assert_eq!(r.status().error, Some(DISK_ERROR), "interrupted");
        assert_eq!(r.status().choices.len(), 1);
        let restore = r.restore(&epoch, &copy.key, &[]).unwrap();
        assert_eq!(
            restore.target,
            RestoreTarget::Create {
                name: "notes.md".into(),
                bom: true
            }
        );
        r.restored(&restore, DocumentId(7));
        let docs = [LiveDocument {
            id: DocumentId(7),
            revision: 1,
            name: "notes.md",
            untitled: true,
            bom: true,
            text: "",
        }];
        assert_eq!(
            r.restore(&epoch, &copy.key, &docs).unwrap().target,
            RestoreTarget::Activate(DocumentId(7))
        );
        assert_eq!(r.route_configure(&epoch, true), Some(Route::Reconcile));
        assert_eq!(
            r.route_configure(&epoch, false),
            Some(Route::Confirm { enabled: false })
        );
        assert_eq!(
            r.route_clear(&epoch),
            Some(Route::Confirm { enabled: true })
        );
        assert_eq!(r.route_configure("x", true), None);
        let w = write(r.reset(&epoch, false, &docs));
        assert!(w.reset());
        let status = r.written(w, Ok(()), &docs, &mut tokens);
        assert!(!status.enabled);
        assert_ne!(status.epoch, epoch, "a reset revokes");
        assert_eq!(status.error, None);
    }
}
