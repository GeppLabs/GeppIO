//! Draft recovery copies of this window.
//!
//! The pure parts are `geppio_core::document::recovery`: the editor side
//! ([`EditorRecovery`]: which drafts are pending, the 500 ms / 2 s debounce, the phase), the
//! coordinator ([`DraftRecovery`]: epochs, bindings, snapshots, retirement, restoration and
//! configuration) and the controls' texts. This module drives them:
//! - Every [`Call`] of the editor side and every retirement after a document
//!   operation is a [`Job`] of one serial queue, so the
//!   coordinator is serialized: a job that writes holds the queue until the write is confirmed.
//! - File I/O runs off the UI thread ([`crate::draft_fs`]); the authority check before the
//!   promotion runs on the UI thread between the write's two phases.
//! - The confirmation before disabling or clearing is a task dialog with fixed
//!   texts; the document session is busy while it is open.
//! - Snapshots are taken from the registry's drafts; the clock is this window's monotonic
//!   milliseconds.
//!
//! The control shows the core label ("Recuperação ativa · texto simples"…) and opens the
//! "Cópias de rascunhos" popover; the Workbench's context bar shows "Ver rascunhos no Code
//! ({n})" while copies wait. Names only: no path ever reaches the UI or the trace.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use geppio_core::document::recovery::coordinator::{
    Captured, DraftRecovery, LiveDocument, Reconcile, RestoreTarget, Route, Step, Write, expired,
};
use geppio_core::document::recovery::editor::{
    Call, ConfigureAction, EditorFacts, EditorRecovery, ObservedTab,
};
use geppio_core::document::recovery::{Draft, RecoveryStatus, controls};
use geppio_core::document::registry::{DocumentId, Registry};
use geppui::{Accessible, AnchorHandle, Metrics, anchor_probe, button, popover};
use gpui::{
    AnyElement, App, AsyncApp, Context, Div, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, WeakEntity, Window, div,
    prelude::FluentBuilder as _,
};

use crate::document_text::{ask, copy_name, recovery_button};
use crate::draft_fs::Io;
use crate::panels::Menu;
use crate::workbench::Workbench;

/// One unit of the serial queue.
enum Job {
    /// Reads the three slots at startup, then connects the editor side.
    Load,
    /// A call of the editor side.
    Call(Call),
    /// Removes the copies a document operation resolved (`retire`); `close` resumes the
    /// window close afterwards.
    Retire {
        ids: Vec<DocumentId>,
        captured: Captured,
        resolved: Vec<Draft>,
        close: bool,
    },
}

/// The window close's retirement of the resolved drafts' copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseRetire {
    #[default]
    Idle,
    /// The retirement runs; the drafts stay locked.
    Waiting,
    /// Retired (or given up after the deadline): the window may go on closing.
    Done,
}

/// The longest a window close waits for the copies' retirement.
const CLOSE_DEADLINE: Duration = Duration::from_secs(3);
/// Pending snapshot copies accepted at once.
const SNAPSHOT_LIMIT: usize = 2;

/// The window's recovery state.
pub struct RecoveryUi {
    io: Arc<Mutex<Io>>,
    /// The coordinator once the startup read finished.
    coordinator: Option<DraftRecovery>,
    pub editor: EditorRecovery,
    /// The editor side is connected (after the startup read).
    connected: bool,
    queue: VecDeque<Job>,
    running: bool,
    origin: Instant,
    /// The flush deadline a timer waits for.
    armed: Option<u64>,
    /// Snapshot calls queued or running.
    snapshots: usize,
    pub anchor: AnchorHandle,
    pub close: CloseRetire,
    /// Taken when the window close began, before the drafts' decisions: the capture and
    /// the drafts the close resolves (`resolvedDrafts` of `close`).
    close_captured: Option<Captured>,
    close_resolved: Option<Vec<Draft>>,
}

impl RecoveryUi {
    pub fn new(profile: Option<std::path::PathBuf>) -> Self {
        Self {
            io: Arc::new(Mutex::new(Io::new(profile))),
            coordinator: None,
            editor: EditorRecovery::new(),
            connected: false,
            queue: VecDeque::new(),
            running: false,
            origin: Instant::now(),
            armed: None,
            snapshots: 0,
            anchor: AnchorHandle::default(),
            close: CloseRetire::Idle,
            close_captured: None,
            close_resolved: None,
        }
    }

    /// Host milliseconds for the debounce.
    fn now(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64
    }

    /// `capture()` before a document operation (empty before the startup read).
    pub fn capture(&self) -> Captured {
        self.coordinator
            .as_ref()
            .map(DraftRecovery::capture)
            .unwrap_or_default()
    }

    /// Whether a snapshot may be queued now: never once the window close began its
    /// retirement, and at most two at once.
    fn admits_snapshot(&self) -> bool {
        self.close == CloseRetire::Idle && self.snapshots < SNAPSHOT_LIMIT
    }

    /// The window close began, before any decision: the capture and the drafts it
    /// resolves. A close already begun keeps its own.
    pub fn close_began(&mut self, drafts: Vec<Draft>) {
        if self.close_captured.is_none() {
            self.close_captured = Some(self.capture());
            self.close_resolved = Some(drafts);
        }
    }

    /// The close stopped (Cancelar or a save that did not end): a later close takes a new
    /// capture.
    pub fn close_canceled(&mut self) {
        self.close_captured = None;
        self.close_resolved = None;
    }

    /// A draft saved during the close retires its copy at once (`resolveAll`'s
    /// `afterSave`), with the close's capture and the draft it resolved.
    fn close_saved_job(&self, id: DocumentId) -> Option<Job> {
        let captured = self.close_captured.clone()?;
        let resolved = self
            .close_resolved
            .as_ref()?
            .iter()
            .filter(|d| d.id == id)
            .cloned()
            .collect();
        self.coordinator.as_ref()?;
        Some(Job::Retire {
            ids: vec![id],
            captured,
            resolved,
            close: false,
        })
    }

    /// Starts the close's retirement of every draft it resolved: the editor side
    /// disconnects (no more flushes; later snapshots are refused) and the job holds the
    /// close until it ends. `None` when nothing can be retired (no coordinator): the close
    /// goes on.
    fn close_retire_job(&mut self) -> Option<Job> {
        if self.close != CloseRetire::Idle {
            return None;
        }
        if self.coordinator.is_none() {
            self.close = CloseRetire::Done;
            return None;
        }
        self.editor.disconnect();
        self.connected = false;
        self.armed = None;
        self.close = CloseRetire::Waiting;
        let captured = self.close_captured.clone().unwrap_or_default();
        let resolved = self.close_resolved.clone().unwrap_or_default();
        Some(Job::Retire {
            ids: resolved.iter().map(|d| d.id).collect(),
            captured,
            resolved,
            close: true,
        })
    }

    /// The close's retirement ended (or its deadline passed: `timed_out`). The coordinator
    /// is revoked, so a snapshot still queued fails on its epoch. Returns whether to warn
    /// that copies may stay in the profile (a recovery error, or an unknown outcome);
    /// `None` when the close was not waiting.
    fn close_retired(&mut self, timed_out: bool) -> Option<bool> {
        if self.close != CloseRetire::Waiting {
            return None;
        }
        self.close = CloseRetire::Done;
        let failed = self
            .coordinator
            .as_ref()
            .is_some_and(|c| c.error().is_some());
        if let Some(coordinator) = self.coordinator.as_mut() {
            coordinator.revoke(token());
        }
        Some(timed_out || failed)
    }

    /// The trace's view: the phase, whether recovery is enabled and the copies' names.
    pub fn trace(&self) -> serde_json::Value {
        let view = self.editor.view();
        serde_json::json!({
            "phase": view.phase.key(),
            "enabled": view.status.as_ref().map(|s| s.enabled),
            "choices": view
                .status
                .as_ref()
                .map(|s| s.choices.iter().map(|c| c.name.clone()).collect::<Vec<_>>())
                .unwrap_or_default(),
            "label": crate::i18n::text(&controls::control_label(view)),
        })
    }
}

fn lock(io: &Mutex<Io>) -> MutexGuard<'_, Io> {
    io.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Fresh lowercase UUID v4 strings for keys, versions and epochs.
fn token() -> String {
    crate::bars::uuid()
}

/// The open documents as the coordinator sees them.
fn live_documents(registry: &Registry) -> Vec<LiveDocument<'_>> {
    registry
        .documents()
        .iter()
        .map(|d| LiveDocument {
            id: d.id,
            revision: d.revision,
            name: &d.name,
            untitled: d.untitled,
            bom: d.bom,
            text: &d.disk,
        })
        .collect()
}

/// The open tabs as the editor side observes them.
fn observed_tabs(registry: &Registry) -> Vec<ObservedTab<'_>> {
    registry
        .documents()
        .iter()
        .map(|d| ObservedTab {
            id: d.id,
            revision: d.revision,
            untitled: d.untitled,
            text: &d.draft,
            disk: &d.disk,
            detached: false,
        })
        .collect()
}

/// The drafts a document operation resolves (`resolvedDrafts`).
pub(crate) fn resolved_drafts(registry: &Registry, ids: &[DocumentId]) -> Vec<Draft> {
    ids.iter()
        .filter_map(|id| registry.get(*id))
        .map(|d| Draft {
            id: d.id,
            revision: d.revision,
            text: d.draft.clone(),
        })
        .collect()
}

impl Workbench {
    /// Runs `f` with the recovery state, the editor facts, the live documents and the clock.
    fn with_recovery<R>(
        &mut self,
        f: impl FnOnce(&mut RecoveryUi, &EditorFacts, &[LiveDocument], u64) -> R,
    ) -> R {
        let locked = self.editing() || self.window_closing();
        let documents = &mut self.documents;
        let tabs = observed_tabs(&documents.registry);
        let live = live_documents(&documents.registry);
        let facts = EditorFacts {
            tabs: &tabs,
            disk_version: documents.disk_version,
            busy: documents.busy,
            locked,
        };
        let now = documents.recovery.now();
        f(&mut documents.recovery, &facts, &live, now)
    }

    /// Starts recovery at window creation: the copies are read off the UI thread.
    pub(crate) fn recovery_start(&mut self, cx: &mut Context<Self>) {
        self.recovery_enqueue(Job::Load, cx);
    }

    /// `observe()` after a change of the drafts, tabs, revisions or the disk version.
    pub(crate) fn recovery_observe(&mut self, cx: &mut Context<Self>) {
        if !self.documents.recovery.connected {
            return;
        }
        let call = self.with_recovery(|r, facts, _, now| r.editor.observe(facts, now));
        self.recovery_call(call, cx);
    }

    /// Queues the retirement of `ids`' copies after a document operation resolved them.
    pub(crate) fn recovery_retire(
        &mut self,
        ids: Vec<DocumentId>,
        captured: Captured,
        resolved: Vec<Draft>,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() || self.documents.recovery.coordinator.is_none() {
            return;
        }
        self.recovery_enqueue(
            Job::Retire {
                ids,
                captured,
                resolved,
                close: false,
            },
            cx,
        );
    }

    /// Dispatches the editor side's next call and re-arms the flush timer.
    fn recovery_call(&mut self, call: Option<Call>, cx: &mut Context<Self>) {
        if let Some(call) = call {
            if let Call::Snapshot(ticket) = call {
                if !self.documents.recovery.admits_snapshot() {
                    // A third source-bearing call is refused, and nothing is copied
                    // once the window close retires the drafts' copies.
                    let next = self.with_recovery(|r, facts, _, now| {
                        r.editor.snapshot_done(ticket, Ok(expired()), facts, now)
                    });
                    self.recovery_next(next, cx);
                    return;
                }
                self.documents.recovery.snapshots += 1;
                self.recovery_enqueue(Job::Call(Call::Snapshot(ticket)), cx);
            } else {
                self.recovery_enqueue(Job::Call(call), cx);
            }
        }
        self.recovery_arm(cx);
        cx.notify();
    }

    fn recovery_next(
        &mut self,
        next: geppio_core::document::recovery::editor::Next,
        cx: &mut Context<Self>,
    ) {
        if let Some(feedback) = next.feedback {
            self.documents.notice = Some(feedback.into());
        }
        self.recovery_call(next.call, cx);
    }

    /// One timer for the current flush deadline (`setTimeout(flush, …)`).
    fn recovery_arm(&mut self, cx: &mut Context<Self>) {
        let r = &mut self.documents.recovery;
        let Some(deadline) = r.editor.deadline() else {
            r.armed = None;
            return;
        };
        if r.armed == Some(deadline) {
            return;
        }
        r.armed = Some(deadline);
        let wait = deadline.saturating_sub(r.now());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(wait))
                .await;
            let _ = this.update(cx, |this, cx| {
                let r = &mut this.documents.recovery;
                if r.armed != Some(deadline) {
                    return;
                }
                r.armed = None;
                let call = if r.close == CloseRetire::Idle && r.editor.deadline() == Some(deadline)
                {
                    r.editor.flush()
                } else {
                    None
                };
                this.recovery_call(call, cx);
            });
        })
        .detach();
    }

    fn recovery_enqueue(&mut self, job: Job, cx: &mut Context<Self>) {
        let r = &mut self.documents.recovery;
        r.queue.push_back(job);
        if r.running {
            return;
        }
        r.running = true;
        cx.spawn(async move |this, cx| {
            loop {
                let job = this.update(cx, |this, _| {
                    let r = &mut this.documents.recovery;
                    let job = r.queue.pop_front();
                    if job.is_none() {
                        r.running = false;
                    }
                    job
                });
                match job {
                    Ok(Some(job)) => run_job(this.clone(), job, cx).await,
                    _ => break,
                }
            }
        })
        .detach();
    }

    // ---- the popover's actions ----------------------------------------------------------

    fn recovery_configure(&mut self, action: ConfigureAction, cx: &mut Context<Self>) {
        let call = self.with_recovery(|r, facts, _, _| r.editor.configure(action, facts));
        self.recovery_call(call, cx);
    }

    fn recovery_retry(&mut self, cx: &mut Context<Self>) {
        let call = self.with_recovery(|r, facts, _, _| r.editor.retry(facts));
        self.recovery_call(call, cx);
    }

    fn recovery_restore(&mut self, key: &str, cx: &mut Context<Self>) {
        let call = self.with_recovery(|r, facts, _, _| r.editor.restore(key, facts));
        self.recovery_call(call, cx);
    }

    /// `restore(epoch, key)` with the editor's `openAuthorized`: the copy reopens in its
    /// offered untitled document or a new one, which adopts the copy's text. `None` when
    /// any step failed.
    fn recovery_reopen(&mut self, epoch: &str, key: &str, cx: &mut Context<Self>) -> Option<Draft> {
        if self.documents.busy || self.window_closing() {
            return None;
        }
        let restore = self.with_recovery(|r, _, live, _| {
            r.coordinator.as_mut()?.restore(epoch, key, live).ok()
        })?;
        let id = match &restore.target {
            RestoreTarget::Activate(id) => {
                if !self.documents.registry.activate(*id) {
                    return None;
                }
                *id
            }
            RestoreTarget::Create { name, bom } => {
                let id = self.documents.registry.create_recovered(name, *bom).ok()?;
                self.document_editor(id, "", cx);
                id
            }
        };
        self.documents_view(Some(id), cx);
        if let Some(coordinator) = self.documents.recovery.coordinator.as_mut() {
            coordinator.restored(&restore, id);
        }
        let document = self.documents.registry.get(id)?;
        let (revision, before) = (document.revision, document.draft.clone());
        if !self
            .documents
            .registry
            .adopt_recovered(id, revision, &restore.text)
        {
            return None;
        }
        if before != restore.text {
            self.document_replace_model(id, cx);
        }
        self.documents_changed(cx);
        Some(Draft {
            id,
            revision,
            text: restore.text,
        })
    }

    // ---- the window close ---------------------------------------------------------------

    /// The window close began, before any decision: the capture and the drafts it resolves
    /// (later edits own later sequences).
    pub(crate) fn recovery_close_began(&mut self) {
        let ids = self.documents.registry.ids();
        let drafts = resolved_drafts(&self.documents.registry, &ids);
        self.documents.recovery.close_began(drafts);
    }

    /// The close stopped before the window went (Cancelar or a failed save).
    pub(crate) fn recovery_close_canceled(&mut self) {
        self.documents.recovery.close_canceled();
    }

    /// A draft was saved during the close: its copy is retired right away.
    pub(crate) fn recovery_close_saved(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if let Some(job) = self.documents.recovery.close_saved_job(id) {
            self.recovery_enqueue(job, cx);
        }
    }

    /// Whether the resolved drafts' copies were retired for the window close; otherwise the
    /// retirement starts (once), stops every later copy, and resumes the close when it ends
    /// or after [`CLOSE_DEADLINE`].
    pub(crate) fn recovery_close_ready(&mut self, cx: &mut Context<Self>) -> bool {
        match self.documents.recovery.close {
            CloseRetire::Done => return true,
            CloseRetire::Waiting => return false,
            CloseRetire::Idle => {}
        }
        // A close without dirty drafts begins here.
        self.recovery_close_began();
        let Some(job) = self.documents.recovery.close_retire_job() else {
            return true;
        };
        self.document_sync_editing(cx);
        self.recovery_enqueue(job, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CLOSE_DEADLINE).await;
            let _ = this.update(cx, |this, cx| this.recovery_close_retired(true, cx));
        })
        .detach();
        false
    }

    /// The retirement for the window close ended (`timed_out`: its deadline passed first).
    /// A recovery error, or an outcome still unknown, makes the close warn that copies may
    /// stay in the profile ("Sessão local", shown once after the project
    /// save: [`Workbench::explorer_close_finish`]); then the close goes on.
    fn recovery_close_retired(&mut self, timed_out: bool, cx: &mut Context<Self>) {
        let Some(warn) = self.documents.recovery.close_retired(timed_out) else {
            return;
        };
        if warn {
            self.explorer.profile_warning = true;
        }
        self.recovery_close_resume(cx);
    }

    fn recovery_close_resume(&mut self, cx: &mut Context<Self>) {
        let may_close = self.explorer_close_resume(cx);
        self.document_sync_editing(cx);
        if may_close {
            self.explorer_close_now(cx);
        }
        cx.notify();
    }

    // ---- rendering ----------------------------------------------------------------------

    /// The control in the group tools row (`DraftRecoveryControls`): the core label; it
    /// stays enabled while the session is busy (its popover's actions do not).
    pub(crate) fn recovery_control(&self, cx: &mut Context<Self>) -> Div {
        let open = self.menu == Some(Menu::DraftRecovery);
        let label = controls::control_label(self.documents.recovery.editor.view());
        div()
            .relative()
            .flex_none()
            .child(anchor_probe(&self.documents.recovery.anchor))
            .child(
                button("code-editor-recovery")
                    .plain()
                    .label(crate::i18n::text(&label))
                    .text(12.0, 400.0)
                    .expanded(open)
                    .focus(&self.documents.recovery_trigger)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.menu == Some(Menu::DraftRecovery) {
                            this.set_menu(None, None, Some(window), cx);
                        } else {
                            let trigger = this.documents.recovery_trigger.clone();
                            this.set_menu(Some(Menu::DraftRecovery), Some(trigger), None, cx);
                        }
                    })),
            )
    }

    /// "Cópias de rascunhos" (a bare popover: the title is only its accessible name).
    pub(crate) fn recovery_popover(
        &self,
        m: Metrics,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let blocked = self.documents.busy || self.editing();
        let full = self.documents.registry.len() >= geppio_core::document::SESSION_COUNT;
        let content = controls::popover(self.documents.recovery.editor.view(), blocked, full);
        let tr = crate::i18n::tr(cx);
        let view = cx.entity().downgrade();
        let close = move |window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.set_menu(None, None, Some(window), cx));
        };
        let paragraph = |text: crate::i18n::Msg| div().child(tr.t(text));
        let mut buttons: Vec<AnyElement> = Vec::new();
        for (index, choice) in content.choices.iter().enumerate() {
            let key = choice.key.clone();
            buttons.push(
                recovery_button(
                    SharedString::from(format!("draft-recovery-restore-{index}")),
                    &choice.button,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.recovery_restore(&key, cx)))
                .into_any_element(),
            );
        }
        if let Some(later) = &content.later {
            buttons.push(
                recovery_button("draft-recovery-later".into(), later)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_menu(None, None, Some(window), cx)
                    }))
                    .into_any_element(),
            );
        }
        buttons.push(
            recovery_button("draft-recovery-toggle".into(), &content.toggle)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.recovery_configure(ConfigureAction::Toggle, cx)
                }))
                .into_any_element(),
        );
        buttons.push(
            recovery_button("draft-recovery-clear".into(), &content.clear)
                .on_click(
                    cx.listener(|this, _, _, cx| {
                        this.recovery_configure(ConfigureAction::Clear, cx)
                    }),
                )
                .into_any_element(),
        );
        if let Some(retry) = &content.retry {
            buttons.push(
                recovery_button("draft-recovery-retry".into(), retry)
                    .on_click(cx.listener(|this, _, _, cx| this.recovery_retry(cx)))
                    .into_any_element(),
            );
        }
        popover("draft-recovery", &self.documents.recovery.anchor)
            .width(260.0)
            .padding(9.0, 11.0)
            .on_dismiss(close.clone())
            .on_escape(close)
            .child(
                div()
                    .id("draft-recovery-content")
                    .accessible(gpui::Role::Region, tr.t(content.title))
                    .flex()
                    .flex_col()
                    .text_size(m.px(13.0))
                    .line_height(m.px(17.0))
                    .child(paragraph(content.intro))
                    .when_some(content.message, |el, message| {
                        el.child(
                            div()
                                .id("draft-recovery-message")
                                .accessible_role(gpui::Role::Status)
                                .child(tr.t(message)),
                        )
                    })
                    .when_some(content.hint, |el, hint| el.child(paragraph(hint)))
                    // The buttons flow inline after the paragraphs, as `.ui-button`s do.
                    .child(div().flex().flex_wrap().items_center().children(buttons)),
            )
            .into_any_element()
    }

    /// `DraftRecoveryNotice` beside the title bar's app switcher while the Workbench shows
    /// and copies wait (compact, to fit the 34px bar): it opens GeppIO Code.
    pub(crate) fn recovery_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = controls::notice(
            self.documents.recovery.editor.view(),
            self.experience_blocked(),
        )?;
        Some(
            button("draft-recovery-notice")
                .label(crate::i18n::text(&notice.label))
                .height(24.0, 7.0)
                .padding_x(9.0)
                .text(12.0, 600.0)
                .disabled(!notice.enabled)
                .when_some(notice.title, |b, title| {
                    b.tooltip(crate::i18n::current().arg(&title))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.select_experience("geppio-code", cx);
                }))
                .into_any_element(),
        )
    }
}

/// Runs one job to its end (writes included).
async fn run_job(this: WeakEntity<Workbench>, job: Job, cx: &mut AsyncApp) {
    match job {
        Job::Load => {
            let Ok(io) = this.update(cx, |this, _| this.documents.recovery.io.clone()) else {
                return;
            };
            let (loaded, interrupted) = cx
                .background_executor()
                .spawn(async move {
                    let mut io = lock(&io);
                    let loaded = io.load();
                    (loaded, io.storage.interrupted)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let r = &mut this.documents.recovery;
                r.coordinator = Some(DraftRecovery::new(
                    token(),
                    loaded,
                    interrupted,
                    copy_name(),
                ));
                r.connected = true;
                let call = r.editor.connect();
                this.recovery_call(Some(call), cx);
            });
        }
        Job::Call(call) => run_call(this, call, cx).await,
        Job::Retire {
            ids,
            captured,
            resolved,
            close,
        } => {
            let step = this
                .update(cx, |this, _| {
                    this.with_recovery(|r, _, live, _| {
                        r.coordinator
                            .as_mut()
                            .map(|c| c.retire(&ids, &captured, &resolved, live))
                    })
                })
                .ok()
                .flatten();
            if let Some(Step::Write(write)) = step {
                finish_write(this.clone(), write, cx).await;
            }
            let _ = this.update(cx, |this, cx| {
                if close {
                    this.recovery_close_retired(false, cx);
                }
                cx.notify();
            });
        }
    }
}

/// Answers one call and feeds the reply back to the editor side.
async fn run_call(this: WeakEntity<Workbench>, call: Call, cx: &mut AsyncApp) {
    match call {
        Call::Read(ticket) => {
            let _ = this.update(cx, |this, cx| {
                let next = this.with_recovery(|r, facts, _, now| {
                    let status = r.coordinator.as_ref().map(DraftRecovery::status).ok_or(());
                    r.editor.read_done(ticket, status, facts, now)
                });
                this.recovery_call(next, cx);
            });
        }
        Call::Snapshot(ticket) => {
            // Once the window close retires the copies, a snapshot writes nothing.
            let step = this
                .update(cx, |this, _| {
                    this.with_recovery(|r, _, live, _| {
                        if r.close != CloseRetire::Idle {
                            return Some(Step::Done(expired()));
                        }
                        r.coordinator.as_mut().map(|c| {
                            c.snapshot(
                                &ticket.epoch,
                                ticket.sequence,
                                ticket.drafts.clone(),
                                live,
                                &mut token,
                            )
                        })
                    })
                })
                .ok()
                .flatten();
            let reply = match step {
                Some(Step::Done(status)) => Ok(status),
                Some(Step::Write(write)) => finish_write(this.clone(), write, cx).await.ok_or(()),
                None => Err(()),
            };
            let _ = this.update(cx, |this, cx| {
                // The cap counts a snapshot until its reply (write included).
                let next = this.with_recovery(|r, facts, _, now| {
                    r.snapshots = r.snapshots.saturating_sub(1);
                    r.editor.snapshot_done(ticket, reply, facts, now)
                });
                this.recovery_next(next, cx);
            });
        }
        Call::Configure(ticket) => {
            let status = configure(
                this.clone(),
                &ticket.epoch,
                ticket.clears(),
                ticket.enabled,
                cx,
            )
            .await
            .unwrap_or_else(expired);
            let _ = this.update(cx, |this, cx| {
                let next = this.with_recovery(|r, facts, _, now| {
                    r.editor.configure_done(ticket, Ok(status), facts, now)
                });
                this.recovery_call(next, cx);
            });
        }
        Call::Restore(ticket) => {
            let _ = this.update(cx, |this, cx| {
                let recovered = this.recovery_reopen(&ticket.epoch, &ticket.key, cx);
                let next = this.with_recovery(|r, facts, _, now| {
                    r.editor.restore_opened(ticket, recovered, facts, now)
                });
                this.recovery_call(next, cx);
            });
        }
    }
}

/// The `configure(epoch, enabled)` or `clear(epoch)`. `None` is an expired request.
async fn configure(
    this: WeakEntity<Workbench>,
    epoch: &str,
    clears: bool,
    enabled: bool,
    cx: &mut AsyncApp,
) -> Option<RecoveryStatus> {
    // Exclusive: refused while a document operation or the window close runs.
    let route = this
        .update(cx, |this, _| {
            if this.documents.busy || this.window_closing() {
                return None;
            }
            let coordinator = this.documents.recovery.coordinator.as_ref()?;
            if clears {
                coordinator.route_clear(epoch)
            } else {
                coordinator.route_configure(epoch, enabled)
            }
        })
        .ok()
        .flatten()?;
    match route {
        Route::Reconcile => {
            let reconcile = this
                .update(cx, |this, _| {
                    this.documents
                        .recovery
                        .coordinator
                        .as_mut()
                        .map(|c| c.reconcile(epoch))
                })
                .ok()
                .flatten()?;
            match reconcile {
                Reconcile::Done(status) => Some(status),
                Reconcile::Storage(inspect) => {
                    let io = this
                        .update(cx, |this, _| this.documents.recovery.io.clone())
                        .ok()?;
                    let (expected, attempted) =
                        (inspect.expected.clone(), inspect.attempted.clone());
                    let result = cx
                        .background_executor()
                        .spawn(async move { lock(&io).reconcile(&expected, attempted.as_ref()) })
                        .await;
                    let step = this
                        .update(cx, |this, _| {
                            this.with_recovery(|r, _, live, _| {
                                r.coordinator
                                    .as_mut()
                                    .map(|c| c.inspected(inspect, result, live, &mut token))
                            })
                        })
                        .ok()
                        .flatten()?;
                    finish_step(this, step, cx).await
                }
            }
        }
        Route::Confirm { enabled } => {
            let owner = crate::platform::active_window();
            this.update(cx, |this, cx| {
                this.documents.busy = true;
                this.document_sync_editing(cx);
                cx.notify();
            })
            .ok()?;
            let answer = ask(cx, owner, controls::confirm_dialog(enabled)).await;
            // The session stays busy through the reset's write, as the session holds `busy`
            // for the whole exclusive request.
            let status = if answer == controls::CONFIRM {
                reset(this.clone(), epoch, enabled, cx).await
            } else {
                this.update(cx, |this, _| {
                    this.documents
                        .recovery
                        .coordinator
                        .as_ref()
                        .map(DraftRecovery::status)
                })
                .ok()
                .flatten()
            };
            let _ = this.update(cx, |this, cx| {
                this.documents.busy = false;
                this.document_sync_editing(cx);
                cx.notify();
            });
            status
        }
        Route::Reset { enabled } => reset(this, epoch, enabled, cx).await,
    }
}

async fn reset(
    this: WeakEntity<Workbench>,
    epoch: &str,
    enabled: bool,
    cx: &mut AsyncApp,
) -> Option<RecoveryStatus> {
    let step = this
        .update(cx, |this, _| {
            this.with_recovery(|r, _, live, _| {
                r.coordinator
                    .as_mut()
                    .map(|c| c.reset(epoch, enabled, live))
            })
        })
        .ok()
        .flatten()?;
    finish_step(this, step, cx).await
}

async fn finish_step(
    this: WeakEntity<Workbench>,
    step: Step,
    cx: &mut AsyncApp,
) -> Option<RecoveryStatus> {
    match step {
        Step::Done(status) => Some(status),
        Step::Write(write) => finish_write(this, write, cx).await,
    }
}

/// Executes a coordinator write and reports its outcome: the staging phase off the UI
/// thread, the authority check, then the promotion (or the abandonment) off the UI thread.
/// Every path that does not promote leaves no staging file or backup of its own
/// ([`Io::prepare`], [`Io::promote`] and [`Io::abandon`] remove them).
async fn finish_write(
    this: WeakEntity<Workbench>,
    write: Write,
    cx: &mut AsyncApp,
) -> Option<RecoveryStatus> {
    let io = this
        .update(cx, |this, _| this.documents.recovery.io.clone())
        .ok()?;
    let (generation, reset) = (write.generation().clone(), write.reset());
    let staged = io.clone();
    let prepared = cx
        .background_executor()
        .spawn(async move { lock(&staged).prepare(&generation, reset) })
        .await;
    let outcome = match prepared {
        Err(error) => Err(error),
        Ok(prepared) => {
            // A window that went meanwhile has no authority: the staged files are removed.
            let current = this
                .update(cx, |this, _| {
                    this.with_recovery(|r, _, live, _| {
                        r.coordinator
                            .as_ref()
                            .is_some_and(|c| c.is_current(&write, live))
                    })
                })
                .unwrap_or(false);
            cx.background_executor()
                .spawn(async move {
                    let mut io = lock(&io);
                    if current {
                        io.promote(&prepared)
                    } else {
                        Err(io.abandon(&prepared))
                    }
                })
                .await
        }
    };
    this.update(cx, |this, _| {
        this.with_recovery(|r, _, live, _| {
            r.coordinator
                .as_mut()
                .map(|c| c.written(write, outcome, live, &mut token))
        })
    })
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_core::document::recovery::DraftGeneration;

    const ID: DocumentId = DocumentId(1);

    /// A connected recovery state with an empty, enabled generation, and its epoch.
    fn connected() -> (RecoveryUi, String) {
        let mut r = RecoveryUi::new(None);
        let epoch = token();
        r.coordinator = Some(DraftRecovery::new(
            epoch.clone(),
            Ok(DraftGeneration::default()),
            false,
            "Rascunho".into(),
        ));
        r.connected = true;
        (r, epoch)
    }

    fn draft(id: DocumentId, text: &str) -> Draft {
        Draft {
            id,
            revision: 1,
            text: text.to_owned(),
        }
    }

    /// The coordinator's answer to a snapshot of document 1 with `text`.
    fn snapshot(r: &mut RecoveryUi, epoch: &str, sequence: u64, text: &str) -> Step {
        let docs = [LiveDocument {
            id: ID,
            revision: 1,
            name: "LEIA-ME.md",
            untitled: false,
            bom: false,
            text: "",
        }];
        r.coordinator.as_mut().unwrap().snapshot(
            epoch,
            sequence,
            vec![draft(ID, text)],
            &docs,
            &mut token,
        )
    }

    #[test]
    fn a_snapshot_while_closing_is_refused() {
        let (mut r, epoch) = connected();
        // A pending flush: the editor side read the status and saw a changed draft.
        let Call::Read(read) = r.editor.connect() else {
            panic!("a read first")
        };
        let tabs = [ObservedTab {
            id: ID,
            revision: 1,
            untitled: false,
            text: "editado",
            disk: "",
            detached: false,
        }];
        let facts = EditorFacts {
            tabs: &tabs,
            disk_version: 0,
            busy: false,
            locked: false,
        };
        let status = r.coordinator.as_ref().unwrap().status();
        r.editor.read_done(read, Ok(status), &facts, 0);
        r.editor.observe(&facts, 10);
        assert!(r.editor.deadline().is_some(), "a flush is scheduled");
        assert!(r.admits_snapshot());
        r.snapshots = SNAPSHOT_LIMIT;
        assert!(!r.admits_snapshot(), "at most two at once");
        r.snapshots = 0;
        // The close begins and starts retiring: no more flushes or snapshots.
        r.close_began(vec![draft(ID, "editado")]);
        assert!(r.admits_snapshot(), "the decisions are still running");
        let Some(Job::Retire {
            ids, close: true, ..
        }) = r.close_retire_job()
        else {
            panic!("the close's retirement")
        };
        assert_eq!(ids, vec![ID]);
        assert_eq!(r.close, CloseRetire::Waiting);
        assert!(!r.admits_snapshot() && !r.connected);
        assert_eq!(r.editor.deadline(), None, "the editor side disconnected");
        // A flush asked anyway (a timer armed earlier) still offers its drafts; the host
        // refuses them before any write.
        assert!(matches!(r.editor.flush(), Some(Call::Snapshot(_))));
        assert!(!r.admits_snapshot());
        assert!(r.close_retire_job().is_none(), "one retirement");
        // Once retired the coordinator is revoked: a queued snapshot fails on its epoch.
        assert_eq!(r.close_retired(false), Some(false));
        assert_eq!(r.close, CloseRetire::Done);
        assert!(!r.admits_snapshot());
        let Step::Done(refused) = snapshot(&mut r, &epoch, 1, "tarde") else {
            panic!("no write after the close")
        };
        assert!(refused.epoch.is_empty(), "expired");
        assert_eq!(r.close_retired(true), None, "the deadline comes too late");
    }

    #[test]
    fn cancelar_resets_the_capture() {
        let (mut r, epoch) = connected();
        assert!(matches!(snapshot(&mut r, &epoch, 1, "a"), Step::Write(_)));
        r.close_began(vec![draft(ID, "a")]);
        assert_eq!(r.close_captured, Some(Captured::from([(ID, 1)])));
        // A second request of the same close keeps the first capture.
        r.close_began(vec![draft(ID, "x")]);
        assert_eq!(r.close_resolved, Some(vec![draft(ID, "a")]));
        r.close_canceled();
        assert_eq!(
            (r.close_captured.clone(), r.close_resolved.clone()),
            (None, None)
        );
        // A later edit is copied; the next close captures it.
        assert!(matches!(snapshot(&mut r, &epoch, 2, "ab"), Step::Write(_)));
        r.close_began(vec![draft(ID, "ab")]);
        assert_eq!(r.close_captured, Some(Captured::from([(ID, 2)])));
        assert_eq!(r.close_resolved, Some(vec![draft(ID, "ab")]));
    }

    #[test]
    fn a_saved_draft_retires_at_once_and_the_deadline_warns() {
        let (mut r, _) = connected();
        assert!(r.close_saved_job(ID).is_none(), "no close yet");
        let other = DocumentId(2);
        r.close_began(vec![draft(ID, "a"), draft(other, "b")]);
        let Some(Job::Retire {
            ids,
            resolved,
            close: false,
            ..
        }) = r.close_saved_job(other)
        else {
            panic!("the saved draft's retirement")
        };
        assert_eq!((ids, resolved), (vec![other], vec![draft(other, "b")]));
        // The deadline passed first: the outcome is unknown, so the warning shows.
        assert!(r.close_retire_job().is_some());
        assert_eq!(r.close_retired(true), Some(true));
        // Without a coordinator (the startup read never ended) the close goes on at once.
        let mut none = RecoveryUi::new(None);
        assert!(none.close_retire_job().is_none());
        assert_eq!(none.close, CloseRetire::Done);
    }
}
