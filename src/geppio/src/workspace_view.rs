//! The remembered project's documents: what the window's documents look like to the memory, the coalesced
//! update while they change, and a restoration's changed-file decisions and adoption.
//!
//! - **Remember**: the window's documents become an [`OpenTabs`] on the UI thread (each
//!   file's path and confirmed SHA-256 from the host's evidence, its dirty mark, chosen
//!   language, primary selection and scroll, the active document and the tab arrangement).
//!   An editor change or selection schedules a remember 600 ms later, and a 1.5 s tick
//!   schedules one too (the scroll has no event); an unchanged state is not sent again. The
//!   write runs off the UI thread under the memory's lock ([`explorer_fs::remember`]), only
//!   while no Explorer operation holds the grant, and is dropped when an Explorer operation
//!   started since the capture (it writes its own, newer record). The paths stay host side: the trace and the UI see counts and names.
//! - **Restore**: after the consent the reads run in the background
//!   ([`explorer_fs::Op::RestoreCommit`]); each changed file then asks "Abrir versão atual",
//!   "Ignorar arquivo" or "Cancelar restauração" (the default) in remembered order on a
//!   thread of its own; Cancel revokes the new grant and keeps the record. The kept files are
//!   checked once more ([`explorer_fs::Op::RestoreFinish`]), then open with the remembered
//!   arrangement; the language, selection and scroll come back only for unchanged clean files.
use geppio_core::document::DocumentLanguage;
use geppio_core::document::eol::editor_text;
use geppio_core::document::groups::{Side, map_tab_arrangement};
use geppio_core::document::registry::{DocumentId, Location};
use geppio_core::explorer::ExplorerSession;
use geppio_core::workspace::{
    self, Changed, OpenTab, OpenTabs, WorkspaceStatus, bounded_selection, chars_of_utf16,
    utf16_of_chars,
};
use geppui::Announce;
use gpui::{App, Context};

use crate::explorer_fs::{self, Held, Restored, Restoring};
use crate::workbench::Workbench;

/// `scheduleRemember`'s debounce.
const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(600);
/// The periodic check (`setInterval(…, 1500)`): the scroll and other quiet changes.
const TICK: std::time::Duration = std::time::Duration::from_millis(1500);

/// The coalesced remember's state.
#[derive(Debug, Default)]
pub struct RememberState {
    /// The latest scheduled update; an older timer does nothing.
    scheduled: u64,
    /// One update in flight at a time (`remembering`).
    running: bool,
    /// What was last remembered (the grant's generation and the documents): an unchanged
    /// state is not written again.
    signature: Option<String>,
    /// The periodic check runs.
    ticking: bool,
}

impl Workbench {
    /// The window's documents as the memory sees them (`workspaceState` resolved by Main):
    /// opening order, the host's path and fingerprint, the dirty mark, the chosen language,
    /// the focused group's view (else the other one) for the selection and scroll, the active
    /// document and the groups' arrangement over those positions.
    pub(crate) fn workspace_open_tabs(&self, cx: &App) -> OpenTabs {
        let documents = &self.documents;
        let registry = &documents.registry;
        let ids = registry.ids();
        let focused = documents.groups.active;
        let tabs = registry
            .documents()
            .iter()
            .map(|document| {
                if document.untitled {
                    return None;
                }
                let evidence = documents.evidence.get(&document.id)?;
                let view = documents
                    .view(document.id, focused)
                    .or_else(|| documents.any_view(document.id));
                let selection = view.map_or_else(
                    || bounded_selection(0, 0, 0.0, 0.0),
                    |view| {
                        // The editor counts UTF-16 units; the record counts characters.
                        let editor = view.read(cx);
                        let (anchor, head) = editor.selection_utf16();
                        let (left, top) = editor.scroll_offset();
                        let text = editor.text();
                        bounded_selection(
                            chars_of_utf16(&text, anchor),
                            chars_of_utf16(&text, head),
                            top,
                            left,
                        )
                    },
                );
                Some(OpenTab {
                    path: evidence.path.clone(),
                    hash: evidence.fingerprint.clone(),
                    dirty: document.dirty(),
                    language: document.language.map(|l| l.id().to_owned()),
                    selection,
                })
            })
            .collect();
        let active = registry
            .active_id()
            .and_then(|id| ids.iter().position(|i| *i == id));
        let positions: Vec<usize> = (0..ids.len()).collect();
        let arrangement = map_tab_arrangement(
            &documents.groups.snapshot(),
            |id| ids.iter().position(|i| i == id),
            &positions,
        );
        OpenTabs {
            tabs,
            active,
            arrangement: Some(arrangement),
        }
    }

    /// `scheduleRemember`: a remember 600 ms from now (a later call replaces it). The first
    /// call also starts the periodic check.
    pub(crate) fn workspace_schedule_remember(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.explorer.remember;
        state.scheduled += 1;
        let ticket = state.scheduled;
        if !state.ticking {
            state.ticking = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(TICK).await;
                    if this
                        .update(cx, |this, cx| this.workspace_schedule_remember(cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                if this.explorer.remember.scheduled == ticket {
                    this.workspace_remember(cx);
                }
            });
        })
        .detach();
    }

    /// `remember()`: with the preference on and a project open, while nothing else runs
    /// (no Explorer operation, document operation, restoration, Edit or window close), the
    /// documents are remembered when they changed since the last confirmed update.
    fn workspace_remember(&mut self, cx: &mut Context<Self>) {
        let remember = self
            .explorer
            .workspace
            .as_ref()
            .is_some_and(|status| status.remember);
        if self.explorer.remember.running
            || !remember
            || self.explorer.session().root().is_none()
            || self.explorer.busy
            || self.documents_disabled()
        {
            return;
        }
        let Some(held) = self.explorer.held() else {
            return;
        };
        let Some(descriptor) = held
            .store
            .descriptor()
            .map(|(path, chain)| (path.to_owned(), chain.to_owned()))
        else {
            return;
        };
        let generation = held.store.generation();
        let memory = held.memory.clone();
        // An Explorer operation that starts after this capture (the window close's save
        // among them) makes the write stale.
        let epoch = self.explorer.epoch.clone();
        let started = epoch.load(std::sync::atomic::Ordering::SeqCst);
        let open = self.workspace_open_tabs(cx);
        // A digest of the state, so no path stays in the UI's memory.
        let signature =
            geppio_core::digest::sha256_hex(format!("{generation}:{open:?}").as_bytes());
        if self.explorer.remember.signature.as_deref() == Some(signature.as_str()) {
            return;
        }
        self.explorer.remember.running = true;
        let task = cx.background_executor().spawn(async move {
            explorer_fs::remember(&memory, (generation, &epoch, started), &descriptor, &open)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.explorer.remember.running = false;
                let Some((ok, status)) = result else {
                    return;
                };
                if ok {
                    this.explorer.remember.signature = Some(signature);
                }
                // A record written as it was says nothing new: nothing is drawn.
                if this.explorer.workspace.as_ref() != Some(&status) {
                    this.workspace_status(status, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The project popover's state from now on. Its message is said when it is another one: the
    /// popover that shows it may be closed.
    pub(crate) fn workspace_status(&mut self, status: WorkspaceStatus, cx: &mut Context<Self>) {
        let before = self.explorer.workspace.replace(status);
        let before = before.and_then(|status| status.message());
        let message = (self.explorer.workspace.as_ref()).and_then(WorkspaceStatus::message);
        if let Some(message) = message.filter(|now| Some(now) != before.as_ref()) {
            self.say(Announce::Status, &message, cx);
        }
    }

    /// The restoration read the remembered files (`restoring`, on `session` and `held`,
    /// which the Explorer does not show yet): each changed file's decision, in remembered
    /// order, on a thread of its own owned by the window the restoration started in.
    pub(crate) fn workspace_decide(
        &mut self,
        session: ExplorerSession,
        held: Held,
        restoring: Restoring,
        cx: &mut Context<Self>,
    ) {
        let owner = self.explorer.restore_owner;
        let questions: Vec<(usize, String)> = restoring
            .files
            .iter()
            .filter(|file| file.changed)
            .map(|file| (file.index, file.names.join("/")))
            .collect();
        self.explorer.consent_open = !questions.is_empty();
        cx.spawn(async move |this, cx| {
            let mut skipped = Vec::new();
            let mut canceled = false;
            for (index, name) in questions {
                let answer =
                    geppio_app_core::questions::ask(cx, owner, workspace::changed_dialog(&name))
                        .await;
                match Changed::from_button(answer) {
                    Changed::Current => {}
                    Changed::Skip => skipped.push(index),
                    Changed::Cancel => {
                        canceled = true;
                        break;
                    }
                }
            }
            let _ = this.update(cx, move |this, cx| {
                let kept = (!canceled).then(|| {
                    let Restoring {
                        record,
                        files,
                        missing,
                    } = restoring;
                    Restoring {
                        record,
                        files: files
                            .into_iter()
                            .filter(|file| !skipped.contains(&file.index))
                            .collect(),
                        missing,
                    }
                });
                this.explorer_restore_decided(session, held, kept, cx);
            });
        })
        .detach();
    }

    /// The committed restoration opens (`restoreViews`, `groups.restore`): the files in
    /// remembered order through the registry's limits, the remembered arrangement mapped to
    /// them (else every tab in one group), the active document, and for unchanged clean files
    /// the remembered language, selection (clamped to the text) and scroll.
    pub(crate) fn workspace_adopt(&mut self, restored: Restored, cx: &mut Context<Self>) {
        let root = self.explorer.session().root().map(|root| root.id.0);
        let mut opened: Vec<(usize, DocumentId)> = Vec::new();
        for (file, _) in &restored.files {
            let evidence = &file.opened.evidence;
            if self.documents.registry.admit(evidence.bytes.len()).is_err() {
                continue;
            }
            let location = root.map(|root| Location {
                root,
                names: file.names.clone(),
            });
            let decoded = &file.opened.decoded;
            let id = self.documents.registry.open(
                file.opened.name.clone(),
                file.opened.label.clone(),
                location,
                decoded.text.clone(),
                decoded.bom,
            );
            self.documents.evidence.insert(id, evidence.clone());
            self.document_editor(id, &decoded.text, cx);
            opened.push((file.index, id));
        }
        let ids: Vec<DocumentId> = opened.iter().map(|(_, id)| *id).collect();
        let id_of = |index: &usize| opened.iter().find(|(i, _)| i == index).map(|(_, id)| *id);
        let fallback = restored.active.as_ref().and_then(id_of);
        let current = match &restored.arrangement {
            Some(arrangement) => {
                let mapped = map_tab_arrangement(arrangement, id_of, &ids);
                self.documents.groups.restore(&mapped);
                mapped.selected[mapped.active.index()].or(fallback)
            }
            None => fallback,
        };
        self.documents_view(current, cx);
        for (file, view) in &restored.files {
            let (true, Some(id)) = (*view, id_of(&file.index)) else {
                continue;
            };
            let remembered = &restored.record.files[file.index];
            if let Some(language) = remembered
                .language
                .as_deref()
                .and_then(DocumentLanguage::from_id)
            {
                self.documents.registry.set_language(id, language);
            }
            // The record counts characters; the editor takes UTF-16 units (past the end is
            // the end).
            let text = self
                .documents
                .registry
                .get(id)
                .map(|d| editor_text(&d.draft).into_owned())
                .unwrap_or_default();
            let selection = remembered.selection;
            let start = utf16_of_chars(&text, selection.start);
            let end = utf16_of_chars(&text, selection.end);
            let scroll = (selection.left as f32, selection.top as f32);
            for side in Side::BOTH {
                if let Some(editor) = self.documents.view(id, side).cloned() {
                    editor.update(cx, |e, cx| {
                        e.set_selection_utf16(start, end, cx);
                        e.set_scroll_offset(scroll, cx);
                    });
                }
            }
        }
        self.document_sync_editing(cx);
        self.documents_changed(cx);
        // The restored state is what the memory holds now (its notice stays until the next
        // confirmed update).
        self.explorer.remember.signature = None;
        cx.notify();
    }

    /// A restoration canceled or expired: its grant is revoked and the tree shows no folder;
    /// what the grant held, the restoration's session and its reads are freed off the
    /// interface's thread.
    pub(crate) fn workspace_restore_canceled(
        &mut self,
        held: &mut Held,
        reads: (ExplorerSession, Option<Restoring>),
    ) {
        let ui = &mut self.explorer;
        let released = ui.update(None, |s| explorer_fs::cancel_restoration(held, s));
        ui.tree.drop_later((released, reads));
    }

    /// A restoration ended (committed, refused, canceled or expired): the documents unlock.
    pub(crate) fn workspace_restore_ended(&mut self, cx: &mut Context<Self>) {
        if !self.explorer.restoring {
            return;
        }
        self.explorer.restoring = false;
        self.explorer.restore_owner = None;
        self.document_sync_editing(cx);
        cx.notify();
    }
}
