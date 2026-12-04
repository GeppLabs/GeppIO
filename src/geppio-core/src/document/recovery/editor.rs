//! The editor side of draft recovery,
//! subscribed to the editor even when no editor presentation is mounted.
//!
//! It decides which drafts are pending (`observe`), batches them with the debounce
//! ([`DEBOUNCE`] after the last change, at most [`MAX_WAIT`] after the first pending one),
//! and runs the phase machine ([`Phase`]). Every request to the host is a [`Call`]
//! the host answers (with the [`super::coordinator::DraftRecovery`]) and feeds back to the
//! matching `*_done` method; the ticket inside a call carries what the request
//! captured (the lifecycle, the epoch, the drafts), so late replies are ignored. Times are host milliseconds from any monotonic origin.
use std::collections::BTreeMap;

use super::{Draft, LOST, RESTORE_FAILED, RESTORED, RecoveryStatus};
use crate::document::registry::DocumentId;

/// The debounce after the last change (`Math.min(500, …)`).
pub const DEBOUNCE: u64 = 500;
/// The longest wait after the first pending change (`this.first + 2000`).
pub const MAX_WAIT: u64 = 2000;

/// The flush deadline set at `now` while the first pending change happened at `first`:
/// `now + max(0, min(500, first + 2000 - now))`.
pub fn debounce_deadline(first: u64, now: u64) -> u64 {
    now + (first + MAX_WAIT).saturating_sub(now).min(DEBOUNCE)
}

/// The control's state (`data-draft-state`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Phase {
    /// Before the first status arrives.
    #[default]
    Loading,
    Ready,
    /// Drafts wait for the next flush.
    Pending,
    /// The last flush was confirmed.
    Confirmed,
    Failed,
}

impl Phase {
    pub fn key(self) -> &'static str {
        match self {
            Phase::Loading => "loading",
            Phase::Ready => "ready",
            Phase::Pending => "pending",
            Phase::Confirmed => "confirmed",
            Phase::Failed => "failed",
        }
    }
}

/// What the controls render (`View`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveryView {
    pub status: Option<RecoveryStatus>,
    pub phase: Phase,
    pub message: Option<String>,
    pub busy: bool,
}

/// One open tab as `observe` reads it from the editor state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObservedTab<'a> {
    pub id: DocumentId,
    pub revision: u64,
    pub untitled: bool,
    /// The exact draft.
    pub text: &'a str,
    /// The confirmed disk text.
    pub disk: &'a str,
    /// The tab's document was closed elsewhere (never in the application so far).
    pub detached: bool,
}

/// The editor state the machine reads (the snapshot, the document state and the lock).
#[derive(Clone, Copy, Debug)]
pub struct EditorFacts<'a> {
    pub tabs: &'a [ObservedTab<'a>],
    /// Increments whenever disk state may have changed (saves, reloads, closes…).
    pub disk_version: u64,
    /// A document operation is running.
    pub busy: bool,
    pub locked: bool,
}

impl EditorFacts<'_> {
    fn live(&self, id: DocumentId) -> Option<&ObservedTab<'_>> {
        self.tabs.iter().find(|tab| tab.id == id)
    }
}

/// What a read continues with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterRead {
    Nothing,
    Connect,
    /// The `finally` of a flush whose failure refreshed first.
    FlushFinally,
    Retry,
}

/// The read request from `refresh()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadTicket {
    lifecycle: u64,
    previous: Option<String>,
    then: AfterRead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Flush,
    Restore,
}

/// The snapshot request: `(epoch, sequence, drafts)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotTicket {
    lifecycle: u64,
    pub epoch: String,
    pub sequence: u64,
    pub drafts: Vec<Draft>,
    purpose: Purpose,
}

/// Which control asked for a configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfigureAction {
    /// "Ativar recuperação" / "Desativar recuperação": `configure(epoch, !enabled)`.
    Toggle,
    /// "Limpar cópias locais": `clear(epoch)`.
    Clear,
}

/// The configure request `(epoch, enabled)` or the clear request `(epoch)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigureTicket {
    /// `Some(Clear)` asks `clear(epoch)`; otherwise `configure(epoch, enabled)`.
    pub action: Option<ConfigureAction>,
    pub epoch: String,
    pub enabled: bool,
    before_enabled: bool,
    /// The epoch before a retry's refresh (`None` for the popover's actions).
    retry: Option<Option<String>>,
}

impl ConfigureTicket {
    /// Whether the host calls `clear(epoch)` rather than `configure(epoch, enabled)`.
    pub fn clears(&self) -> bool {
        self.action == Some(ConfigureAction::Clear)
    }
}

/// The restore request `(epoch, key)`, made while opening an authorized document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoreTicket {
    pub epoch: String,
    pub key: String,
}

/// A request the host answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    /// Answer [`super::coordinator::DraftRecovery::status`] to
    /// [`EditorRecovery::read_done`].
    Read(ReadTicket),
    /// Answer the coordinator's snapshot to [`EditorRecovery::snapshot_done`].
    Snapshot(SnapshotTicket),
    /// Route with `route_configure`/`route_clear`, answer to
    /// [`EditorRecovery::configure_done`].
    Configure(ConfigureTicket),
    /// Restore through the coordinator, open the document, adopt the text, then call
    /// [`EditorRecovery::restore_opened`].
    Restore(RestoreTicket),
}

/// A snapshot reply's effects: the next call and the editor feedback to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Next {
    pub call: Option<Call>,
    pub feedback: Option<&'static str>,
}

/// `EditorRecovery`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorRecovery {
    view: RecoveryView,
    seen: BTreeMap<DocumentId, Draft>,
    /// Insertion-ordered: the order of a flush's drafts.
    pending: Vec<Draft>,
    timer: Option<u64>,
    first: Option<u64>,
    sequence: u64,
    lifecycle: u64,
    writing: bool,
    disk_version: Option<u64>,
}

impl EditorRecovery {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn view(&self) -> &RecoveryView {
        &self.view
    }
    /// When the host must call [`EditorRecovery::flush`].
    pub fn deadline(&self) -> Option<u64> {
        self.timer
    }
    /// The drafts the next flush sends.
    pub fn pending(&self) -> &[Draft] {
        &self.pending
    }

    fn epoch(&self) -> Option<&str> {
        self.view.status.as_ref().map(|s| s.epoch.as_str())
    }
    fn enabled(&self) -> bool {
        self.view.status.as_ref().is_some_and(|s| s.enabled)
    }
    fn set_pending(&mut self, draft: Draft) {
        match self.pending.iter_mut().find(|d| d.id == draft.id) {
            Some(slot) => *slot = draft,
            None => self.pending.push(draft),
        }
    }
    fn has_pending(&self, id: DocumentId) -> bool {
        self.pending.iter().any(|d| d.id == id)
    }
    /// `status.error` (an empty message counts as none).
    fn error(status: &RecoveryStatus) -> Option<&String> {
        status.error.as_ref().filter(|e| !e.is_empty())
    }
    fn fail(&mut self, message: &str) {
        self.view.phase = Phase::Failed;
        self.view.message = Some(message.to_owned());
    }
    fn refresh(&self, then: AfterRead) -> Call {
        Call::Read(ReadTicket {
            lifecycle: self.lifecycle,
            previous: self.epoch().map(str::to_owned),
            then,
        })
    }

    /// `connect()`: starts a lifecycle with a read.
    pub fn connect(&mut self) -> Call {
        self.lifecycle += 1;
        self.refresh(AfterRead::Connect)
    }

    /// The disconnect function `connect()` returns: later replies are ignored.
    pub fn disconnect(&mut self) {
        self.lifecycle += 1;
        self.timer = None;
    }

    /// `observe()` after every editor change: forgets closed tabs; a changed draft becomes
    /// pending unless its tab is detached or it is a saved document's clean text at a new
    /// revision; schedules a flush; and refreshes when the disk version moved.
    pub fn observe(&mut self, editor: &EditorFacts, now: u64) -> Option<Call> {
        let live = |id: &DocumentId| editor.tabs.iter().any(|tab| tab.id == *id);
        self.seen.retain(|id, _| live(id));
        self.pending.retain(|d| live(&d.id));
        let mut changed = false;
        for tab in editor.tabs {
            let old = self.seen.get(&tab.id);
            if old.is_some_and(|old| old.text == tab.text && old.revision == tab.revision) {
                continue;
            }
            let renewed = old.is_none_or(|old| old.revision != tab.revision);
            let draft = Draft {
                id: tab.id,
                revision: tab.revision,
                text: tab.text.to_owned(),
            };
            self.seen.insert(tab.id, draft.clone());
            if tab.detached || tab.text == tab.disk && !tab.untitled && renewed {
                self.pending.retain(|d| d.id != tab.id);
                continue;
            }
            self.set_pending(draft);
            changed = true;
        }
        if changed && self.enabled() && !self.view.busy && self.view.phase != Phase::Failed {
            self.schedule(now);
        }
        if self.disk_version != Some(editor.disk_version) {
            self.disk_version = Some(editor.disk_version);
            if self.view.status.is_some() && !self.view.busy {
                return Some(self.refresh(AfterRead::Nothing));
            }
        }
        None
    }

    /// `schedule()`.
    fn schedule(&mut self, now: u64) {
        if self.pending.is_empty() {
            return;
        }
        let first = *self.first.get_or_insert(now);
        self.view.phase = Phase::Pending;
        self.timer = Some(debounce_deadline(first, now));
    }

    /// `flush()` when the deadline passed: sends every pending draft, unless a write is
    /// running, the controls are busy, recovery is disabled or failed.
    pub fn flush(&mut self) -> Option<Call> {
        self.timer = None;
        if self.writing || self.view.busy || !self.enabled() || self.view.phase == Phase::Failed {
            return None;
        }
        let epoch = self.epoch()?.to_owned();
        if self.pending.is_empty() {
            self.first = None;
            self.view.phase = Phase::Ready;
            return None;
        }
        self.writing = true;
        self.first = None;
        self.sequence += 1;
        Some(Call::Snapshot(SnapshotTicket {
            lifecycle: self.lifecycle,
            epoch,
            sequence: self.sequence,
            drafts: std::mem::take(&mut self.pending),
            purpose: Purpose::Flush,
        }))
    }

    /// `flush()`'s `finally`.
    fn flush_finally(&mut self, lifecycle: u64, now: u64) {
        self.writing = false;
        if lifecycle == self.lifecycle
            && !self.pending.is_empty()
            && !self.view.busy
            && self.view.phase != Phase::Failed
        {
            self.schedule(now);
        }
    }

    /// The reply to a [`Call::Snapshot`] (`Err` is a rejected call).
    pub fn snapshot_done(
        &mut self,
        ticket: SnapshotTicket,
        reply: Result<RecoveryStatus, ()>,
        editor: &EditorFacts,
        now: u64,
    ) -> Next {
        match ticket.purpose {
            Purpose::Flush => Next {
                call: self.flushed(ticket, reply, editor, now),
                feedback: None,
            },
            Purpose::Restore => self.adopted(ticket, reply, editor, now),
        }
    }

    fn flushed(
        &mut self,
        ticket: SnapshotTicket,
        reply: Result<RecoveryStatus, ()>,
        editor: &EditorFacts,
        now: u64,
    ) -> Option<Call> {
        let lifecycle = ticket.lifecycle;
        let epoch = ticket.epoch.as_str();
        let outcome: Result<(), String> = match reply {
            Err(()) => Err(String::new()),
            Ok(status) => 'reply: {
                if lifecycle != self.lifecycle || self.epoch() != Some(epoch) {
                    break 'reply Ok(());
                }
                if let Some(stale) = status.stale_ids.as_ref().filter(|ids| !ids.is_empty())
                    && status.epoch == epoch
                    && Self::error(&status).is_none()
                {
                    for d in &ticket.drafts {
                        if let Some(live) = editor.live(d.id)
                            && !stale.contains(&d.id)
                            && !live.detached
                            && live.revision == d.revision
                            && !self.has_pending(d.id)
                        {
                            self.set_pending(Draft {
                                text: live.text.to_owned(),
                                ..d.clone()
                            });
                        }
                    }
                    self.view.phase = if self.pending.is_empty() {
                        Phase::Ready
                    } else {
                        Phase::Pending
                    };
                    break 'reply Ok(());
                }
                if status.stale_ids.is_some() {
                    break 'reply Err(LOST.to_owned());
                }
                if status.epoch.is_empty() || Self::error(&status).is_some() {
                    // A save or rename may supersede this in-flight revision; its older
                    // receipt has no authority over new edits.
                    let superseded = ticket
                        .drafts
                        .iter()
                        .all(|d| editor.live(d.id).is_none_or(|l| l.revision != d.revision));
                    if status.epoch.is_empty() && superseded {
                        self.view.phase = Phase::Ready;
                        break 'reply Ok(());
                    }
                    break 'reply Err(status.error.unwrap_or_else(|| LOST.to_owned()));
                }
                self.view.phase = if self.pending.is_empty() {
                    Phase::Confirmed
                } else {
                    Phase::Pending
                };
                self.view.status = Some(status);
                self.view.message = None;
                Ok(())
            }
        };
        if let Err(message) = outcome {
            if lifecycle == self.lifecycle && self.epoch() == Some(epoch) {
                let known = self.view.status.as_ref().and_then(|s| s.error.as_deref());
                let message = if !message.is_empty() && Some(message.as_str()) == known {
                    message
                } else {
                    LOST.to_owned()
                };
                self.fail(&message);
            }
            if lifecycle == self.lifecycle {
                return Some(Call::Read(ReadTicket {
                    lifecycle,
                    previous: self.epoch().map(str::to_owned),
                    then: AfterRead::FlushFinally,
                }));
            }
        }
        self.flush_finally(lifecycle, now);
        None
    }

    /// The reply to a [`Call::Read`] (`Err` is a rejected call), then what the read was for.
    pub fn read_done(
        &mut self,
        ticket: ReadTicket,
        reply: Result<RecoveryStatus, ()>,
        editor: &EditorFacts,
        now: u64,
    ) -> Option<Call> {
        let current = ticket.lifecycle == self.lifecycle;
        match reply {
            Ok(status) if current && ticket.previous.as_deref() == self.epoch() => {
                if status.epoch.is_empty() {
                    self.fail(LOST);
                } else {
                    if let Some(error) = Self::error(&status) {
                        self.view.phase = Phase::Failed;
                        self.view.message = Some(error.clone());
                    }
                    self.view.status = Some(status);
                }
            }
            Ok(_) => {}
            Err(()) => {
                if current {
                    self.fail(LOST);
                }
            }
        }
        match ticket.then {
            AfterRead::Nothing => None,
            AfterRead::Connect => {
                if !current {
                    return None;
                }
                if self.view.phase == Phase::Loading {
                    self.view.phase = Phase::Ready;
                }
                let call = self.observe(editor, now);
                if self.enabled() && self.view.phase != Phase::Failed {
                    self.schedule(now);
                }
                call
            }
            AfterRead::FlushFinally => {
                self.flush_finally(ticket.lifecycle, now);
                None
            }
            AfterRead::Retry => {
                let status = self.view.status.as_ref()?;
                Some(Call::Configure(ConfigureTicket {
                    action: None,
                    epoch: status.epoch.clone(),
                    enabled: status.enabled,
                    before_enabled: status.enabled,
                    retry: Some(ticket.previous),
                }))
            }
        }
    }

    fn can_act(&self, editor: &EditorFacts) -> bool {
        !self.view.busy && !editor.locked && !editor.busy && self.view.status.is_some()
    }

    /// `configure(action)` from the popover.
    pub fn configure(&mut self, action: ConfigureAction, editor: &EditorFacts) -> Option<Call> {
        if !self.can_act(editor) {
            return None;
        }
        let status = self.view.status.as_ref()?;
        let ticket = ConfigureTicket {
            action: Some(action),
            epoch: status.epoch.clone(),
            enabled: match action {
                ConfigureAction::Toggle => !status.enabled,
                ConfigureAction::Clear => status.enabled,
            },
            before_enabled: status.enabled,
            retry: None,
        };
        self.view.busy = true;
        self.timer = None;
        Some(Call::Configure(ticket))
    }

    /// `retry()` ("Conferir cópias"): a refresh, then `configure(epoch, enabled)` with the
    /// same `enabled`, which asks for the storage's inspection.
    pub fn retry(&mut self, editor: &EditorFacts) -> Option<Call> {
        if self.view.busy || editor.locked || editor.busy || self.writing {
            return None;
        }
        Some(self.refresh(AfterRead::Retry))
    }

    /// The reply to a [`Call::Configure`] (`Err` is a rejected call).
    pub fn configure_done(
        &mut self,
        ticket: ConfigureTicket,
        reply: Result<RecoveryStatus, ()>,
        editor: &EditorFacts,
        now: u64,
    ) -> Option<Call> {
        if let Some(previous) = ticket.retry {
            let status = match reply {
                Ok(status) if !status.epoch.is_empty() => status,
                _ => {
                    self.fail(LOST);
                    return None;
                }
            };
            if let Some(error) = Self::error(&status) {
                self.view.message = Some(error.clone());
                self.view.phase = Phase::Failed;
                self.view.status = Some(status);
                return None;
            }
            self.pending.clear();
            if previous.as_deref() == Some(status.epoch.as_str()) && status.enabled {
                self.seen.clear();
            }
            self.view.status = Some(status);
            self.view.phase = Phase::Ready;
            self.view.message = None;
            return self.observe(editor, now);
        }
        match reply {
            Ok(next) if !next.epoch.is_empty() => {
                if next.epoch != ticket.epoch {
                    self.pending.clear();
                    self.first = None;
                    if !ticket.before_enabled && next.enabled {
                        self.seen.clear();
                    }
                }
                self.view.message = next.error.clone();
                self.view.phase = if Self::error(&next).is_some() {
                    Phase::Failed
                } else {
                    Phase::Ready
                };
                self.view.status = Some(next);
            }
            _ => self.fail(LOST),
        }
        self.view.busy = false;
        let call = self.observe(editor, now);
        if self.enabled() && self.view.phase != Phase::Failed {
            self.schedule(now);
        }
        call
    }

    /// `restore(key)` ("Recuperar {name}").
    pub fn restore(&mut self, key: &str, editor: &EditorFacts) -> Option<Call> {
        if !self.can_act(editor) {
            return None;
        }
        let epoch = self.epoch()?.to_owned();
        self.view.busy = true;
        Some(Call::Restore(RestoreTicket {
            epoch,
            key: key.to_owned(),
        }))
    }

    /// The restoration opened (or not): `recovered` is the reopened untitled document with
    /// its revision and the adopted text, `None` when the restore, the opening or the
    /// adoption failed. A success snapshots the adopted draft.
    pub fn restore_opened(
        &mut self,
        ticket: RestoreTicket,
        recovered: Option<Draft>,
        editor: &EditorFacts,
        now: u64,
    ) -> Option<Call> {
        let Some(recovered) = recovered else {
            self.fail(RESTORE_FAILED);
            return self.restore_finally(editor, now);
        };
        self.pending.retain(|d| d.id != recovered.id);
        self.sequence += 1;
        Some(Call::Snapshot(SnapshotTicket {
            lifecycle: self.lifecycle,
            epoch: ticket.epoch,
            sequence: self.sequence,
            drafts: vec![recovered],
            purpose: Purpose::Restore,
        }))
    }

    fn adopted(
        &mut self,
        ticket: SnapshotTicket,
        reply: Result<RecoveryStatus, ()>,
        editor: &EditorFacts,
        now: u64,
    ) -> Next {
        let feedback = match reply {
            Ok(adopted) if adopted.epoch == ticket.epoch && adopted.stale_ids.is_none() => {
                self.view.phase = if Self::error(&adopted).is_some() {
                    Phase::Failed
                } else {
                    Phase::Confirmed
                };
                self.view.message = adopted.error.clone();
                self.view.status = Some(adopted);
                Some(RESTORED)
            }
            _ => {
                self.fail(RESTORE_FAILED);
                None
            }
        };
        Next {
            call: self.restore_finally(editor, now),
            feedback,
        }
    }

    fn restore_finally(&mut self, editor: &EditorFacts, now: u64) -> Option<Call> {
        self.view.busy = false;
        let call = self.observe(editor, now);
        if self.view.phase != Phase::Failed {
            self.schedule(now);
        }
        call
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(epoch: &str) -> RecoveryStatus {
        RecoveryStatus {
            epoch: epoch.to_owned(),
            enabled: true,
            choices: Vec::new(),
            error: None,
            stale_ids: None,
        }
    }
    fn tab<'a>(id: u64, revision: u64, text: &'a str, disk: &'a str) -> ObservedTab<'a> {
        ObservedTab {
            id: DocumentId(id),
            revision,
            untitled: false,
            text,
            disk,
            detached: false,
        }
    }

    #[test]
    fn debounce_waits_500ms_and_at_most_2s() {
        assert_eq!(debounce_deadline(0, 0), 500);
        assert_eq!(debounce_deadline(0, 1700), 2000);
        assert_eq!(debounce_deadline(0, 2600), 2600);
    }

    #[test]
    fn drafts_debounce_flush_and_confirm() {
        let mut r = EditorRecovery::new();
        let tabs = [tab(1, 1, "a", "a")];
        let facts = EditorFacts {
            tabs: &tabs,
            disk_version: 0,
            busy: false,
            locked: false,
        };
        let Call::Read(read) = r.connect() else {
            panic!()
        };
        assert_eq!(r.view().phase, Phase::Loading);
        let next = r.read_done(read, Ok(status("e")), &facts, 0);
        assert_eq!(r.view().phase, Phase::Ready);
        // The first observe sees a new disk version (the initial version is -1).
        let Some(Call::Read(again)) = next else {
            panic!("a second read")
        };
        assert!(r.read_done(again, Ok(status("e")), &facts, 0).is_none());
        assert_eq!(r.deadline(), None, "a clean saved tab is not pending");
        let tabs = [tab(1, 1, "ab", "a")];
        let facts = EditorFacts {
            tabs: &tabs,
            ..facts
        };
        assert!(r.observe(&facts, 100).is_none());
        assert_eq!(r.view().phase, Phase::Pending);
        assert_eq!(r.deadline(), Some(600));
        assert_eq!(r.pending().len(), 1);
        let Some(Call::Snapshot(snapshot)) = r.flush() else {
            panic!()
        };
        assert_eq!(snapshot.drafts[0].text, "ab");
        let next = r.snapshot_done(snapshot, Ok(status("e")), &facts, 700);
        assert_eq!(next, Next::default());
        assert_eq!(r.view().phase, Phase::Confirmed);
        // A rejected flush fails and refreshes.
        let tabs = [tab(1, 1, "abc", "a")];
        let facts = EditorFacts {
            tabs: &tabs,
            ..facts
        };
        r.observe(&facts, 800);
        let Some(Call::Snapshot(snapshot)) = r.flush() else {
            panic!()
        };
        let next = r.snapshot_done(snapshot, Err(()), &facts, 900);
        assert_eq!(r.view().phase, Phase::Failed);
        assert_eq!(r.view().message.as_deref(), Some(LOST));
        let Some(Call::Read(read)) = next.call else {
            panic!()
        };
        assert!(r.read_done(read, Ok(status("e")), &facts, 950).is_none());
        assert_eq!(
            r.view().phase,
            Phase::Failed,
            "a refresh without error keeps the failure"
        );
    }
}
