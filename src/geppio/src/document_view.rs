//! The document session of this window: one registry of up to eight documents shared by GeppIO
//! Code's editor card and the `host:file-editor` widget, shown in one or two editor groups
//! with a [`geppui::editor::CodeEditor`] view per group that shows the
//! document (the views share the LF model and the undo history; each keeps its own
//! selections, scroll and find widget).
//!
//! - Every disk operation runs off the UI thread ([`document_fs`]); while one runs, or while
//!   a native dialog is open, the session is busy: every control is disabled and every
//!   editor is read-only. One operation at a time.
//! - Native dialogs are task dialogs on a thread of their own ([`crate::platform::choose`]),
//!   with their texts, buttons and default button ([`dialogs`]). The file pickers
//!   are GPUI's (the system dialogs keep their own titles; only the open button is named).
//! - A model change becomes the exact draft through this sequence
//!   ([`EndingsLedger`], the window's [`DocumentHistoryBudget`], [`Registry::propose`]); a
//!   refused change is undone in the model; a history that is full makes that tab
//!   history-only (undo and redo stay).
//! - The groups, their tab order, the focused group, the split and the pins are
//!   `geppio_core::document::groups` ([`EditorGroups`]); the session's decisions (focus,
//!   close an occurrence or release the document, bulk closes, send, merge) are its
//!   `plan_*`/`apply_*` pairs. The project remembers the arrangement with the documents
//!   ([`crate::workspace_view`]).
//! - Draft recovery copies are [`crate::recovery_view`]; a save, reload, release or the
//!   window close retires the copies it resolved.
//! - Paths stay in the host's evidence map; the registry, the UI and the trace see names.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use geppio_core::document::draft::{Candidate, ModelStep};
use geppio_core::document::eol::{document_eol, editor_text, model_endings};
use geppio_core::document::groups::{
    self, Close, CloseScope, DividerKey, EditorGroups, GroupTools, Side, SplitGeometry, TabAction,
};
use geppio_core::document::history::{self, edit_cost};
use geppio_core::document::recovery::Draft;
use geppio_core::document::recovery::coordinator::Captured;
use geppio_core::document::registry::{DocumentId, Location, Registry, SaveStatus, save_summary};
use geppio_core::document::status::{self, DocumentState, FeedbackDocument};
use geppio_core::document::{
    DOCUMENT_LANGUAGES, DocumentError, DocumentHistoryBudget, DocumentLanguage, EndingsLedger,
    InvalidChange, SESSION_COUNT, TextChange, codec, dialogs, registry,
};
use geppio_core::explorer::NodeId;
use geppio_core::search::replace;
use geppui::editor::{
    ChangeKind, CodeEditor, CodeEditorEvent, Editing, EditorChange, EditorColors, EditorStyle,
};
use geppui::{
    Accessible, AnchorHandle, AutomationId, Metrics, Theme, anchor_probe, button, css_weight,
    menu_item, popover, titled,
};
use gpui::{
    AnyElement, App, AppContext, AsyncApp, ClipboardItem, Context, Div, Entity, FocusHandle,
    Focusable as _, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled, WeakEntity,
    Window, div, prelude::FluentBuilder,
};

use crate::document_fs::{self, Destination, Evidence, Opened};
use crate::panels::Menu;
use crate::recovery_view::{CloseRetire, RecoveryUi, resolved_drafts};
use crate::workbench::Workbench;

/// The pilot note shown under the editor.
const LIMIT_NOTE: &str = "Piloto para arquivos comuns em pasta privada. Salvar substitui o arquivo: permissões específicas e metadados adicionais do Windows não são preservados.";
/// The editor's accessible label.
const EDITOR_LABEL: &str = "Conteúdo do arquivo";
const COPIED: &str = "Rascunho copiado.";
/// The dirty mark's accessible name.
const UNSAVED_MARK: &str = "Alterações não salvas";

/// The window's documents, their groups and their editor views.
pub struct DocumentUi {
    pub registry: Registry,
    /// The host side of each file document: its path and disk witness.
    pub(crate) evidence: HashMap<DocumentId, Evidence>,
    /// Each group's view of a document (by [`Side::index`]). An open document keeps at least
    /// one view; a document both groups show has two views of the same model.
    views: HashMap<DocumentId, [Option<Entity<CodeEditor>>; 2]>,
    ledgers: HashMap<DocumentId, EndingsLedger>,
    /// Accepted history shared by the window's tabs (`DocumentHistoryBudget` of the
    /// presentation: 32 MiB after every slot's reserve, 20,000 versions per tab).
    budget: DocumentHistoryBudget,
    /// Tabs that reached a history limit or needed a repair: history only.
    limited: HashSet<DocumentId>,
    tab_focus: HashMap<(Side, DocumentId), FocusHandle>,
    /// A disk operation or a native dialog is running.
    pub busy: bool,
    /// The feedback line's notice (`state.notice`).
    pub notice: Option<String>,
    /// Editor versions produced by the host itself (a refusal's undo or repair): their
    /// change events, which GPUI delivers after the update, are not edits.
    ignored: HashSet<(DocumentId, u64)>,
    /// The window close asks about each draft.
    pub(crate) closing: bool,
    /// Every draft was resolved for the window close.
    close_resolved: bool,
    /// Folders a Save As destination may not lie in (the app profiles).
    protected: Vec<PathBuf>,
    /// The two editor groups (presentation only; the registry owns the documents).
    pub groups: EditorGroups<DocumentId>,
    /// The session's document (`state.document`): the focused group's tab, or none while an
    /// empty group has the focus.
    current: Option<DocumentId>,
    /// Moves whenever the disk state may have changed (`state.diskVersion`).
    pub disk_version: u64,
    divider_focus: FocusHandle,
    divider_drag: bool,
    /// The groups area as last laid out (window pixels) and its width (CSS px).
    area: AnchorHandle,
    area_width: f32,
    pub organize_anchor: AnchorHandle,
    pub organize_trigger: FocusHandle,
    pub recovery: RecoveryUi,
    /// The recovery control (focus returns to it when its popover closes).
    pub recovery_trigger: FocusHandle,
}

impl DocumentUi {
    pub fn new(protected: Vec<PathBuf>, profile: Option<PathBuf>, cx: &mut App) -> Self {
        Self {
            registry: Registry::new(),
            evidence: HashMap::new(),
            views: HashMap::new(),
            ledgers: HashMap::new(),
            budget: DocumentHistoryBudget::presentation(),
            limited: HashSet::new(),
            tab_focus: HashMap::new(),
            busy: false,
            notice: None,
            ignored: HashSet::new(),
            closing: false,
            close_resolved: false,
            protected,
            groups: EditorGroups::new(),
            current: None,
            disk_version: 0,
            divider_focus: cx.focus_handle(),
            divider_drag: false,
            area: AnchorHandle::default(),
            area_width: 0.0,
            organize_anchor: AnchorHandle::default(),
            organize_trigger: cx.focus_handle(),
            recovery: RecoveryUi::new(profile),
            recovery_trigger: cx.focus_handle(),
        }
    }

    /// The session's document id.
    pub fn current_id(&self) -> Option<DocumentId> {
        self.current.filter(|id| self.registry.get(*id).is_some())
    }

    /// The session's document.
    pub fn current(&self) -> Option<&registry::Document> {
        self.current_id().and_then(|id| self.registry.get(id))
    }

    /// `id`'s view in `side`.
    pub(crate) fn view(&self, id: DocumentId, side: Side) -> Option<&Entity<CodeEditor>> {
        self.views.get(&id).and_then(|v| v[side.index()].as_ref())
    }

    /// Any view of `id` (they share the text, the history and the editing mode).
    pub(crate) fn any_view(&self, id: DocumentId) -> Option<&Entity<CodeEditor>> {
        self.views.get(&id).and_then(|v| v.iter().flatten().next())
    }

    fn all_views(&self) -> Vec<(DocumentId, Entity<CodeEditor>)> {
        self.views
            .iter()
            .flat_map(|(id, v)| v.iter().flatten().map(move |e| (*id, e.clone())))
            .collect()
    }

    /// The folders a document may not be written in (the app profiles).
    pub fn protected_folders(&self) -> Vec<PathBuf> {
        self.protected.clone()
    }

    /// The view the status bar and the trace read: the session's document in the focused
    /// group.
    pub fn active_editor(&self) -> Option<&Entity<CodeEditor>> {
        let id = self.current_id()?;
        self.view(id, self.groups.active)
            .or_else(|| self.any_view(id))
    }

    fn names(&self, ids: &[DocumentId]) -> Vec<String> {
        ids.iter()
            .filter_map(|id| self.registry.get(*id))
            .map(|d| d.name.clone())
            .collect()
    }
}

/// How one save ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SaveEnd {
    Done,
    Canceled,
    Failed,
}

/// What a save needs from the UI thread.
struct SaveJob {
    untitled: bool,
    /// The document's last outcome could not be confirmed: saving is refused.
    uncertain: bool,
    text: String,
    bytes: Result<Vec<u8>, DocumentError>,
    evidence: Option<Evidence>,
    name: String,
    /// The Save As picker's starting folder (the project's, else none).
    folder: PathBuf,
    protected: Vec<PathBuf>,
    /// The paths other documents hold (lower case): a Save As may not take them.
    reserved: Vec<String>,
    owner: Option<isize>,
}

/// A native message box on a thread of its own; Escape and failures answer its cancel.
pub(crate) async fn ask(
    cx: &mut AsyncApp,
    owner: Option<isize>,
    dialog: dialogs::MessageBox,
) -> usize {
    let cancel = dialog.cancel;
    let (sender, receiver) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("geppio-document-dialog".into())
        .spawn(move || {
            let answer = crate::platform::choose(
                owner,
                dialog.title,
                &dialog.message,
                &dialog.detail,
                dialog.buttons,
                dialog.default,
                dialog.warning,
            );
            let _ = sender.send(answer.unwrap_or(dialog.cancel));
        });
    if spawned.is_err() {
        return cancel;
    }
    cx.background_executor()
        .spawn(async move { receiver.recv().unwrap_or(cancel) })
        .await
}

/// A picked path as the plain drive spelling the document side uses.
fn picked_path(path: &std::path::Path) -> Option<String> {
    let text = path.to_str()?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    drive.then(|| text.to_owned())
}

/// Saves the document `id` (`saveDocument`): an untitled document, or `choose`, asks for a
/// destination (Save As); a file document is saved over its file.
async fn save_document(
    this: WeakEntity<Workbench>,
    id: DocumentId,
    choose: bool,
    cx: &mut AsyncApp,
) -> SaveEnd {
    let Ok(Some(job)) = this.update(cx, |this, _| this.document_save_job(id)) else {
        return SaveEnd::Failed;
    };
    // An uncertain outcome (an unconfirmed save, rename or replacement) is resolved by a
    // confirmed reload or by closing the tab; until then nothing is saved.
    if job.uncertain {
        let _ = this.update(cx, |this, cx| {
            this.document_failed(id, DocumentError::Unconfirmed, cx)
        });
        return SaveEnd::Failed;
    }
    let bytes = match job.bytes {
        Ok(bytes) => bytes,
        Err(code) => {
            let _ = this.update(cx, |this, cx| this.document_failed(id, code, cx));
            return SaveEnd::Failed;
        }
    };
    if !job.untitled && !choose {
        let Some(evidence) = job.evidence else {
            return SaveEnd::Failed;
        };
        let result = cx
            .background_executor()
            .spawn(async move { document_fs::save(&evidence, &bytes) })
            .await;
        return match result {
            Ok(evidence) => {
                let _ = this.update(cx, |this, cx| {
                    this.document_saved(id, evidence, job.text, false, cx)
                });
                SaveEnd::Done
            }
            Err(code) => {
                let _ = this.update(cx, |this, cx| this.document_failed(id, code, cx));
                SaveEnd::Failed
            }
        };
    }
    // Save As: the system picker, then the destination's checks off the UI thread.
    let picked = cx.update(|cx| cx.prompt_for_new_path(&job.folder, Some(&job.name)));
    let path = match picked.await {
        Ok(Ok(Some(path))) => path,
        _ => return SaveEnd::Canceled,
    };
    let Some(path) = picked_path(&path) else {
        let _ = this.update(cx, |this, cx| {
            this.document_failed(id, DocumentError::Unsupported, cx)
        });
        return SaveEnd::Failed;
    };
    if job.reserved.contains(&path.to_lowercase()) {
        let _ = this.update(cx, |this, cx| {
            this.document_failed(id, DocumentError::Conflict, cx)
        });
        return SaveEnd::Failed;
    }
    let protected = job.protected;
    let checked = path.clone();
    let destination = cx
        .background_executor()
        .spawn(async move { document_fs::destination(&checked, &protected) })
        .await;
    let destination: Destination = match destination {
        Ok(destination) => destination,
        Err(code) => {
            let _ = this.update(cx, |this, cx| this.document_failed(id, code, cx));
            return SaveEnd::Failed;
        }
    };
    // Save As onto the document's own file: the disk must still be what the document read
    // (a conflict otherwise, a deleted file included), else an
    // external change is lost. The spelling's case may differ; everything else must match.
    let own = job
        .evidence
        .as_ref()
        .filter(|own| own.path.to_lowercase() == path.to_lowercase());
    let changed = |own: &Evidence| {
        destination.existing.as_ref().is_none_or(|existing| {
            existing.chain != own.chain
                || existing.stamp != own.stamp
                || existing.size != own.size
                || existing.bytes != own.bytes
        })
    };
    if own.is_some_and(changed) {
        let _ = this.update(cx, |this, cx| {
            this.document_failed(id, DocumentError::Conflict, cx)
        });
        return SaveEnd::Failed;
    }
    let result = match destination.existing.clone() {
        Some(existing) => {
            if ask(cx, job.owner, dialogs::overwrite(&path)).await != 1 {
                return SaveEnd::Canceled;
            }
            cx.background_executor()
                .spawn(async move { document_fs::save(&existing, &bytes) })
                .await
        }
        None => {
            cx.background_executor()
                .spawn(async move { document_fs::create(&destination, &bytes) })
                .await
        }
    };
    match result {
        Ok(evidence) => {
            let _ = this.update(cx, |this, cx| {
                this.document_saved(id, evidence, job.text, true, cx)
            });
            SaveEnd::Done
        }
        Err(code) => {
            let _ = this.update(cx, |this, cx| this.document_failed(id, code, cx));
            SaveEnd::Failed
        }
    }
}

/// The highlighting of a document: the session choice, else its name's language.
/// Names the editor can colour (`.rs`, `.ps1`, `.yaml`, `.toml`) take their extension's
/// highlighting unless "Texto simples" was chosen.
fn highlight_language(document: &registry::Document) -> geppui::editor::Language {
    use geppui::editor::Language;
    let named = Language::from_id(document.language().editor_id());
    if document.language.is_some() || named != Language::PlainText {
        return named;
    }
    document
        .name
        .rsplit_once('.')
        .map_or(Language::PlainText, |(_, extension)| {
            Language::from_id(extension)
        })
}

/// The exact draft a model change proposes (`onDidChangeContent`): every edit at once, each
/// range read in the text before the change, through the endings ledger (an undo or redo to
/// a known version takes that version's exact endings). The edits come in descending order
/// and never overlap, as simultaneous edits do; applying them together also keeps the
/// draft's first ending for every inserted break.
fn draft_candidate(
    ledger: &EndingsLedger,
    exact: &str,
    disk: &str,
    change: &EditorChange,
    model: &str,
) -> Result<Candidate, InvalidChange> {
    let step = match change.kind {
        ChangeKind::Edit => ModelStep::Edit,
        ChangeKind::Undo => ModelStep::Undo,
        ChangeKind::Redo => ModelStep::Redo,
    };
    let changes: Vec<TextChange> = change
        .edits
        .iter()
        .map(|e| TextChange::new(e.range.start, e.range.len(), e.text.clone()))
        .collect();
    ledger.candidate(
        exact,
        disk,
        &changes,
        step,
        change.alternative_version,
        model,
    )
}

/// How a close step goes on (`closeOccurrence`).
enum CloseStep {
    /// It ended (with its outcome) without a dialog.
    Done(bool),
    /// The dirty document's release needs the unsaved-changes decision.
    Ask(Release),
}

/// A release waiting for its decision.
struct Release {
    side: Side,
    id: DocumentId,
    then: Option<DocumentId>,
    name: String,
    path: Option<String>,
    owner: Option<isize>,
    captured: Captured,
    resolved: Vec<Draft>,
}

/// Runs the unsaved-changes decision of a release: Salvar saves (an untitled document asks
/// for a destination), Descartar discards, Cancelar keeps the tab. Returns whether the
/// document closed (and the focus step after it succeeded).
async fn decide_release(this: WeakEntity<Workbench>, release: Release, cx: &mut AsyncApp) -> bool {
    let answer = ask(
        cx,
        release.owner,
        dialogs::unsaved(&release.name, release.path.as_deref()),
    )
    .await;
    let close = match answer {
        dialogs::SAVE => save_document(this.clone(), release.id, false, cx).await == SaveEnd::Done,
        dialogs::DISCARD => true,
        _ => false,
    };
    this.update(cx, |this, cx| {
        if close {
            this.document_released(
                release.side,
                release.id,
                release.then,
                release.captured,
                release.resolved,
                cx,
            )
        } else {
            this.document_release_kept(cx);
            false
        }
    })
    .unwrap_or(false)
}

/// One `closeOccurrence(side, id)` step, the decision included.
async fn close_occurrence(
    this: WeakEntity<Workbench>,
    side: Side,
    id: DocumentId,
    cx: &mut AsyncApp,
) -> bool {
    match this.update(cx, |this, cx| this.document_close_step(side, id, cx)) {
        Ok(CloseStep::Done(done)) => done,
        Ok(CloseStep::Ask(release)) => decide_release(this, release, cx).await,
        Err(_) => false,
    }
}

/// A tab being dragged to a new place in its group.
#[derive(Clone)]
struct TabDrag {
    id: DocumentId,
    name: SharedString,
}

/// What follows the pointer while a tab is dragged (the drag image of the tab).
struct TabDragView {
    name: SharedString,
}

impl Render for TabDragView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = geppui::theme(cx);
        let m = geppui::metrics(window, cx);
        div()
            .py(m.px(5.0))
            .px(m.px(8.0))
            .bg(t.border)
            .opacity(0.8)
            .font_family(geppui::UI_FONT)
            .text_size(m.px(12.0))
            .line_height(m.px(16.0))
            .text_color(t.text)
            .child(self.name.clone())
    }
}

impl Workbench {
    /// `disabled` of the toolbar: an operation or dialog, Edit (`session.locked`) or the
    /// window close (the drafts' decisions, then the project's memory until the window goes).
    pub(crate) fn documents_disabled(&self) -> bool {
        self.documents.busy
            || self.editing()
            || self.window_closing()
            || self.explorer_writing()
            || self.git.index_writing()
            // A restoration runs (one busy state across documents and projects).
            || self.explorer.restoring
    }

    /// An Explorer write is running (busy is one flag): no document may
    /// save, open or change while a rename may move one of them.
    fn explorer_writing(&self) -> bool {
        self.explorer.form.as_ref().is_some_and(|f| f.submitting)
    }

    /// The window close has begun: the drafts are being decided, their copies retired, or
    /// they were decided and the window closes once the project is remembered. Nothing may
    /// change a draft then.
    pub(crate) fn window_closing(&self) -> bool {
        self.documents.closing
            || self.documents.recovery.close == CloseRetire::Waiting
            || self.explorer.closing != crate::explorer_view::Closing::Open
    }

    /// The open documents' paths, lowercased (`workspace.hasFileBinding`): the Explorer
    /// refuses to write over or rename them.
    pub(crate) fn document_bound_paths(&self) -> Vec<String> {
        self.documents
            .evidence
            .values()
            .map(|e| e.path.to_lowercase())
            .collect()
    }

    /// The Explorer renamed an open document's file: when
    /// the file read again at the new name is the same file with the same bytes, the document
    /// takes the new name, label, location and evidence and keeps its draft; otherwise the
    /// binding is unconfirmed and saving stays refused until a reload.
    pub(crate) fn document_renamed(
        &mut self,
        from: &str,
        result: Result<Evidence, DocumentError>,
        cx: &mut Context<Self>,
    ) {
        let from = from.to_lowercase();
        let Some((id, old)) = self
            .documents
            .evidence
            .iter()
            .find(|(_, e)| e.path.to_lowercase() == from)
            .map(|(id, e)| (*id, e.clone()))
        else {
            return;
        };
        match result {
            Ok(evidence)
                if document_fs::same_file(evidence.stamp.identity, old.stamp.identity)
                    && evidence.bytes == old.bytes =>
            {
                let (name, label) = document_fs::name_and_label(&evidence.path);
                let location = self.project_folder().and_then(|(root, folder)| {
                    document_fs::names_below(&folder, &evidence.path)
                        .map(|names| Location { root, names })
                });
                self.documents.evidence.insert(id, evidence);
                self.documents.registry.relocate(id, name, label, location);
                self.documents.disk_version += 1;
                self.document_sync_editing(cx);
                self.documents_changed(cx);
            }
            _ => {
                // The old path no longer names the file: a save must not recreate it there.
                self.documents.registry.set_error(
                    id,
                    DocumentError::Unconfirmed,
                    geppio_core::explorer::write::RENAME_UNCONFIRMED,
                );
                self.documents.notice =
                    Some(geppio_core::explorer::write::RENAME_UNCONFIRMED.to_owned());
            }
        }
        cx.notify();
    }

    /// The open project's id and folder, for the documents' locations.
    fn project_folder(&self) -> Option<(u64, String)> {
        let root = self.explorer.session.root()?.id;
        let folder = self.explorer.root_folder()?;
        Some((root.0, folder))
    }

    /// Every editor's mode: read-only while busy or in Edit, history-only when limited. The
    /// mode, the language and the highlighting belong to the shared document; the colours to
    /// each view.
    pub(crate) fn document_sync_editing(&mut self, cx: &mut Context<Self>) {
        let locked = self.documents_disabled();
        let theme = geppui::theme(cx).name;
        let colors = EditorColors::standard(theme);
        for (id, editor) in self.documents.all_views() {
            let wanted = if locked {
                Editing::ReadOnly
            } else if self.documents.limited.contains(&id) {
                Editing::HistoryOnly
            } else {
                Editing::Enabled
            };
            let language = self
                .documents
                .registry
                .get(id)
                .map(highlight_language)
                .unwrap_or(geppui::editor::Language::PlainText);
            let (mode, style, shown) = {
                let e = editor.read(cx);
                (e.editing(), e.style().colors, e.language())
            };
            if mode != wanted || style != Some(colors) || shown != language {
                editor.update(cx, |e, cx| {
                    if e.editing() != wanted {
                        e.set_editing(wanted, cx);
                    }
                    if e.language() != language {
                        e.set_language(language, cx);
                    }
                    if e.style().colors != Some(colors) {
                        let style = EditorStyle {
                            colors: Some(colors),
                            ..e.style().clone()
                        };
                        e.set_style(style, cx);
                    }
                });
            }
        }
        // Only the focused group's view accepts edits (the other
        // pane is read-only); that view stays selectable, scrollable and copyable.
        let active = self.documents.groups.active;
        let views: Vec<(bool, Entity<CodeEditor>)> = self
            .documents
            .views
            .values()
            .flat_map(|slots| {
                Side::BOTH
                    .into_iter()
                    .filter_map(move |side| Some((side != active, slots[side.index()].clone()?)))
            })
            .collect();
        for (read_only, editor) in views {
            if editor.read(cx).read_only() != read_only {
                editor.update(cx, |e, cx| e.set_read_only(read_only, cx));
            }
        }
    }

    /// A view of document `id`: a new model, or another view of `source`'s model.
    fn document_new_view(
        &mut self,
        id: DocumentId,
        side: Side,
        source: Option<Entity<CodeEditor>>,
        cx: &mut Context<Self>,
    ) -> Entity<CodeEditor> {
        let colors = EditorColors::standard(geppui::theme(cx).name);
        let view_id = format!("editor-{side:?}-{}", id.0).to_lowercase();
        let editor = match source {
            Some(source) => cx.new(|cx| CodeEditor::shared_view(view_id, &source, cx)),
            None => cx.new(|cx| {
                let mut editor = CodeEditor::new(view_id, cx).label(EDITOR_LABEL);
                editor.set_style(
                    EditorStyle {
                        colors: Some(colors),
                        ..EditorStyle::default()
                    },
                    cx,
                );
                editor
            }),
        };
        cx.subscribe(&editor, move |this, editor, event: &CodeEditorEvent, cx| {
            this.document_editor_event(id, &editor, event, cx)
        })
        .detach();
        editor
    }

    /// The first view of document `id`, holding `text` (exact; the editor keeps its LF
    /// model). It belongs to the focused group, where the view synchronisation puts a new
    /// document.
    pub(crate) fn document_editor(&mut self, id: DocumentId, text: &str, cx: &mut Context<Self>) {
        let side = self.documents.groups.active;
        let editor = self.document_new_view(id, side, None, cx);
        editor.update(cx, |e, cx| e.set_text(text, cx));
        let version = editor.read(cx).alternative_version();
        self.documents
            .ledgers
            .insert(id, EndingsLedger::new(version, text));
        self.documents.views.entry(id).or_default()[side.index()] = Some(editor);
        // Mode, colours and highlighting from the start.
        self.document_sync_editing(cx);
    }

    /// Replaces document `id`'s model with its draft (a recovered copy adopted by an
    /// untitled document): the history restarts.
    pub(crate) fn document_replace_model(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let Some(text) = self.documents.registry.get(id).map(|d| d.draft.clone()) else {
            return;
        };
        let Some(editor) = self.documents.any_view(id).cloned() else {
            return;
        };
        editor.update(cx, |e, cx| e.set_text(&text, cx));
        let version = editor.read(cx).alternative_version();
        self.documents
            .ledgers
            .insert(id, EndingsLedger::new(version, &text));
        self.documents.budget.release(&id.0.to_string());
        self.documents.limited.remove(&id);
        self.document_sync_editing(cx);
    }

    /// Every group shows its documents through a view of its own: a document a group shows
    /// gets a view there (sharing the model of an existing one), and a view no group shows is
    /// dropped while another view of its document stays.
    fn document_sync_views(&mut self, cx: &mut Context<Self>) {
        let ids = self.documents.registry.ids();
        for id in &ids {
            for side in Side::BOTH {
                if self.documents.groups.group(side).tabs.contains(id)
                    && self.documents.view(*id, side).is_none()
                    && let Some(source) = self.documents.any_view(*id).cloned()
                {
                    let view = self.document_new_view(*id, side, Some(source), cx);
                    self.documents.views.entry(*id).or_default()[side.index()] = Some(view);
                }
            }
            for side in Side::BOTH {
                let shown = self.documents.groups.group(side).tabs.contains(id);
                let other = self.documents.view(*id, side.opposite()).is_some();
                if !shown
                    && other
                    && let Some(slots) = self.documents.views.get_mut(id)
                {
                    slots[side.index()] = None;
                }
            }
        }
        self.documents.views.retain(|id, _| ids.contains(id));
        let groups = &self.documents.groups;
        self.documents
            .tab_focus
            .retain(|(side, id), _| groups.group(*side).tabs.contains(id));
        self.document_sync_editing(cx);
    }

    fn document_editor_event(
        &mut self,
        id: DocumentId,
        editor: &Entity<CodeEditor>,
        event: &CodeEditorEvent,
        cx: &mut Context<Self>,
    ) {
        if let CodeEditorEvent::Changed(change) = event
            && !self.documents.ignored.remove(&(id, change.version))
        {
            self.document_change(id, editor, change, cx);
        }
        // The remembered view follows (coalesced, `scheduleRemember`).
        self.workspace_schedule_remember(cx);
        cx.notify();
    }

    /// `onDidChangeContent`: the exact draft for the model's new version, charged to the
    /// history budget unless it returns to a known version; a refusal is undone in the model.
    fn document_change(
        &mut self,
        id: DocumentId,
        editor: &Entity<CodeEditor>,
        change: &EditorChange,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.registry.get(id) else {
            return;
        };
        let (exact, disk) = (document.draft.clone(), document.disk.clone());
        let version = change.alternative_version;
        let ledger = self.documents.ledgers.entry(id).or_default();
        let candidate = {
            let model = editor.read(cx).text();
            draft_candidate(ledger, &exact, &disk, change, &model)
        };
        let key = id.0.to_string();
        let accepted = match candidate {
            Ok(candidate) => {
                let cost = edit_cost(
                    model_endings(&candidate.text).len(),
                    change
                        .edits
                        .iter()
                        .map(|e| (e.removed_utf16, e.inserted_utf16())),
                );
                let capacity = candidate.known
                    || (!self.documents.limited.contains(&id)
                        && self.documents.budget.fits(&key, cost));
                if !capacity {
                    self.documents.limited.insert(id);
                    self.documents.notice = Some(history::HISTORY_LIMIT_NOTICE.to_owned());
                }
                if capacity && self.documents.registry.propose(id, &candidate.text) {
                    if !candidate.known {
                        self.documents.budget.retain(&key, cost);
                    }
                    let draft = self
                        .documents
                        .registry
                        .get(id)
                        .map(|d| d.draft.clone())
                        .unwrap_or_default();
                    if let Some(ledger) = self.documents.ledgers.get_mut(&id) {
                        ledger.record(version, &draft);
                    }
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        };
        if accepted {
            self.documents_changed(cx);
        } else {
            self.document_refuse(id, change.kind, &exact, editor, cx);
        }
        self.document_sync_editing(cx);
    }

    /// Undoes a refused model change; when the model still differs from the draft, replaces
    /// it with the draft once and keeps the tab history-only.
    fn document_refuse(
        &mut self,
        id: DocumentId,
        kind: ChangeKind,
        exact: &str,
        editor: &Entity<CodeEditor>,
        cx: &mut Context<Self>,
    ) {
        let before = editor.read(cx).version();
        editor.update(cx, |e, cx| {
            if kind == ChangeKind::Undo {
                e.redo(cx);
            } else {
                e.undo(cx);
            }
            e.clear_redo();
        });
        self.document_ignore_since(id, editor, before, cx);
        let model = editor_text(exact).into_owned();
        if *editor.read(cx).text() != *model {
            let before = editor.read(cx).version();
            editor.update(cx, |e, cx| {
                let len = e.text().len();
                e.replace(0..len, &model, cx);
                e.clear_redo();
            });
            self.document_ignore_since(id, editor, before, cx);
            self.documents.limited.insert(id);
            self.documents.notice = Some(history::EDIT_REPAIRED_NOTICE.to_owned());
        }
        let version = editor.read(cx).alternative_version();
        if let Some(ledger) = self.documents.ledgers.get_mut(&id) {
            ledger.record(version, exact);
        }
    }

    /// Marks the editor versions after `before` as the host's own changes.
    fn document_ignore_since(
        &mut self,
        id: DocumentId,
        editor: &Entity<CodeEditor>,
        before: u64,
        cx: &mut Context<Self>,
    ) {
        let after = editor.read(cx).version();
        for version in before + 1..=after {
            self.documents.ignored.insert((id, version));
        }
    }

    /// The drafts, the tabs or the disk state changed: the recovery side observes them.
    pub(crate) fn documents_changed(&mut self, cx: &mut Context<Self>) {
        self.recovery_observe(cx);
        self.workspace_schedule_remember(cx);
    }

    // ---- the session's view (`view(id)`) -------------------------------------------------

    /// `view(id)`: the groups follow the registry and `id` becomes the session's document.
    pub(crate) fn documents_view(&mut self, id: Option<DocumentId>, cx: &mut Context<Self>) {
        let ids = self.documents.registry.ids();
        let id = id.filter(|id| ids.contains(id));
        self.documents.groups.sync(&ids, id.as_ref());
        self.documents_settle(id, cx);
    }

    /// After a group step: `id` is the session's document (and the registry's active one)
    /// and every group shows its views.
    fn documents_settle(&mut self, id: Option<DocumentId>, cx: &mut Context<Self>) {
        let id = id.filter(|id| self.documents.registry.get(*id).is_some());
        if let Some(id) = id {
            self.documents.registry.activate(id);
        }
        self.documents.current = id;
        self.document_sync_views(cx);
        cx.notify();
    }

    /// `focusGroup(side, id)`: `None` focuses the group's selected tab, `Some(None)` the
    /// group without a document. Refused while busy or locked, and for the second group
    /// without a split.
    pub(crate) fn document_focus_group(
        &mut self,
        side: Side,
        id: Option<Option<DocumentId>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.documents_disabled() {
            return false;
        }
        self.document_focus(side, id, cx)
    }

    /// The focus step itself (also inside a bulk close, which holds the session busy).
    fn document_focus(
        &mut self,
        side: Side,
        id: Option<Option<DocumentId>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let current = self.documents.current_id();
        let groups = &self.documents.groups;
        let plan = match id {
            None => groups.plan_focus_selected(side, current.as_ref()),
            Some(id) => groups.plan_focus(side, id, current.as_ref()),
        };
        let Some(plan) = plan else {
            return false;
        };
        if plan.activate
            && let Some(id) = plan.id
            && !self.documents.registry.activate(id)
        {
            return false;
        }
        let ids = self.documents.registry.ids();
        self.documents.groups.apply_focus(&plan, &ids);
        self.documents_settle(plan.id, cx);
        true
    }

    /// A tab click (`focusTab`): the tab's group and document become the session's.
    fn document_tab_click(&mut self, side: Side, id: DocumentId, cx: &mut Context<Self>) {
        if self.documents.groups.active == side && self.documents.current_id() == Some(id) {
            return;
        }
        self.document_focus_group(side, Some(Some(id)), cx);
    }

    /// The focus inside the other group's editor (a click or Tab) focuses that group.
    fn document_follow_focus(&mut self, window: &Window, cx: &mut Context<Self>) {
        let groups = &self.documents.groups;
        if !groups.split || self.documents_disabled() {
            return;
        }
        let side = groups.active.opposite();
        let Some(id) = groups.group(side).selected else {
            return;
        };
        let focused = self
            .documents
            .view(id, side)
            .is_some_and(|view| view.focus_handle(cx).contains_focused(window, cx));
        if focused {
            self.document_focus_group(side, Some(Some(id)), cx);
        }
    }

    // ---- closing tabs ------------------------------------------------------------------

    /// `closeOccurrence(side, id)` up to the decision: an occurrence the other group also
    /// shows goes (after moving the focus off it); otherwise the document is released, at
    /// once when it is clean.
    fn document_close_step(
        &mut self,
        side: Side,
        id: DocumentId,
        cx: &mut Context<Self>,
    ) -> CloseStep {
        let Some(plan) = self.documents.groups.plan_close(side, Some(id)) else {
            return CloseStep::Done(false);
        };
        match plan {
            Close::Occurrence { side, id, focus } => {
                if let Some((to, next)) = focus
                    && !self.document_focus(to, Some(Some(next)), cx)
                {
                    return CloseStep::Done(false);
                }
                let ids = self.documents.registry.ids();
                let current = self.documents.current_id();
                self.documents
                    .groups
                    .apply_occurrence(side, &id, &ids, current.as_ref());
                self.documents_settle(current, cx);
                CloseStep::Done(true)
            }
            Close::Release { side, id, then } => {
                let Some(document) = self.documents.registry.get(id) else {
                    return CloseStep::Done(false);
                };
                let dirty = document.dirty();
                let name = document.label.clone();
                let captured = self.documents.recovery.capture();
                let resolved = resolved_drafts(&self.documents.registry, &[id]);
                self.documents.notice = None;
                if !dirty {
                    return CloseStep::Done(
                        self.document_released(side, id, then, captured, resolved, cx),
                    );
                }
                CloseStep::Ask(Release {
                    side,
                    id,
                    then,
                    name,
                    path: self.documents.evidence.get(&id).map(|e| e.path.clone()),
                    owner: crate::platform::active_window(),
                    captured,
                    resolved,
                })
            }
        }
    }

    /// The document closed: the groups follow the registry's new active document, its copy
    /// is retired, and the neighbour tab takes the focus when the closed tab had it.
    fn document_released(
        &mut self,
        side: Side,
        id: DocumentId,
        then: Option<DocumentId>,
        captured: Captured,
        resolved: Vec<Draft>,
        cx: &mut Context<Self>,
    ) -> bool {
        let active = self.document_remove(id, cx);
        let ids = self.documents.registry.ids();
        self.documents.groups.apply_release(&ids, active.as_ref());
        self.documents_settle(active, cx);
        self.recovery_retire(vec![id], captured, resolved, cx);
        self.documents_changed(cx);
        match then.filter(|next| self.documents.registry.get(*next).is_some()) {
            Some(next) => self.document_focus(side, Some(Some(next)), cx),
            None => true,
        }
    }

    /// A release kept its document (Cancelar, or a save that did not end).
    fn document_release_kept(&mut self, cx: &mut Context<Self>) {
        let ids = self.documents.registry.ids();
        let current = self.documents.current_id();
        self.documents.groups.apply_release(&ids, current.as_ref());
        self.documents_settle(current, cx);
    }

    /// A tab's close button, Delete on a tab, "Fechar arquivo" (`id` `None`: the focused
    /// group's tab).
    pub(crate) fn document_close_occurrence(
        &mut self,
        side: Side,
        id: Option<DocumentId>,
        cx: &mut Context<Self>,
    ) {
        if self.documents_disabled() {
            return;
        }
        let Some(id) = id.or(self.documents.groups.group(side).selected) else {
            return;
        };
        if let CloseStep::Ask(release) = self.document_close_step(side, id, cx) {
            self.document_begin(cx);
            cx.spawn(async move |this, cx| {
                decide_release(this.clone(), release, cx).await;
                let _ = this.update(cx, |this, cx| this.document_end(cx));
            })
            .detach();
        }
    }

    /// "Fechar outras abas", "Fechar grupo", "Fechar todas as abas" (`closeTabs`): the
    /// unpinned occurrences in group order; each dirty document asks in turn; the first
    /// step that does not complete stops the rest. The feedback counts what closed.
    fn document_close_tabs(&mut self, scope: CloseScope, cx: &mut Context<Self>) {
        if self.documents_disabled() {
            return;
        }
        let plan = self.documents.groups.plan_close_tabs(scope);
        self.documents.busy = true;
        self.document_sync_editing(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (mut closed, mut stopped) = (0, false);
            for (side, id) in &plan {
                let done = close_occurrence(this.clone(), *side, *id, cx).await;
                let gone = this
                    .update(cx, |this, _| {
                        !this.documents.groups.group(*side).tabs.contains(id)
                    })
                    .unwrap_or(false);
                if gone {
                    closed += 1;
                }
                if !done {
                    stopped = true;
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                let notice = this.documents.notice.take();
                this.documents.notice = Some(groups::close_tabs_feedback(
                    closed,
                    plan.len(),
                    stopped,
                    notice.as_deref(),
                ));
                this.document_end(cx);
            });
        })
        .detach();
    }

    // ---- arranging tabs ------------------------------------------------------------------

    /// `reorderTab(side, id, index)`.
    fn document_reorder(
        &mut self,
        side: Side,
        id: DocumentId,
        index: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.documents_disabled() {
            return false;
        }
        let ids = self.documents.registry.ids();
        let current = self.documents.current_id();
        let moved = self
            .documents
            .groups
            .move_tab(side, &id, index, &ids, current.as_ref());
        if moved {
            self.documents_settle(current, cx);
        }
        moved
    }

    /// `togglePin(id)`: a pin belongs to the document, in both groups.
    fn document_toggle_pin(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if self.documents_disabled() || self.documents.registry.get(id).is_none() {
            return;
        }
        let ids = self.documents.registry.ids();
        let current = self.documents.current_id();
        self.documents.groups.pin(&id, &ids, current.as_ref());
        self.documents_settle(current, cx);
    }

    /// One "Organizar abas" item, for the focused group's selected tab.
    fn document_tab_action(&mut self, action: TabAction, cx: &mut Context<Self>) {
        let side = self.documents.groups.active;
        let group = self.documents.groups.group(side);
        let selected = group.selected;
        let index = selected.and_then(|id| group.tabs.iter().position(|tab| *tab == id));
        match (action, selected, index) {
            (TabAction::MoveLeft, Some(id), Some(index)) if index > 0 => {
                self.document_reorder(side, id, index - 1, cx);
            }
            (TabAction::MoveRight, Some(id), Some(index)) => {
                self.document_reorder(side, id, index + 1, cx);
            }
            (TabAction::TogglePin, Some(id), _) => self.document_toggle_pin(id, cx),
            (TabAction::CloseOthers, ..) => self.document_close_tabs(CloseScope::Others, cx),
            (TabAction::CloseGroup, ..) => self.document_close_tabs(CloseScope::Group, cx),
            (TabAction::CloseAll, ..) => self.document_close_tabs(CloseScope::All, cx),
            _ => {}
        }
    }

    /// "Abrir no outro grupo" / "Mover para o outro grupo" (`sendToOtherGroup`): the session's
    /// document shows (or moves) in the other group, which splits and takes the focus.
    fn document_send(&mut self, move_tab: bool, cx: &mut Context<Self>) {
        if self.documents_disabled() {
            return;
        }
        let ids = self.documents.registry.ids();
        let current = self.documents.current_id();
        self.documents
            .groups
            .send_current(move_tab, &ids, current.as_ref());
        self.documents_settle(current, cx);
    }

    /// "Unir grupos" (`mergeGroups`): one group with the left tabs then the right ones.
    fn document_merge(&mut self, cx: &mut Context<Self>) {
        if self.documents_disabled() {
            return;
        }
        let current = self.documents.current_id();
        let plan = self.documents.groups.plan_merge(current.as_ref());
        if plan.activate
            && let Some(id) = plan.selected
            && !self.documents.registry.activate(id)
        {
            return;
        }
        let ids = self.documents.registry.ids();
        self.documents.groups.apply_merge(&plan, &ids);
        self.documents_settle(plan.selected, cx);
    }

    /// "Dividir editor" / "Unir grupos".
    fn document_toggle_split(&mut self, cx: &mut Context<Self>) {
        if self.documents.groups.split {
            self.document_merge(cx);
        } else {
            self.document_send(false, cx);
        }
    }

    /// The divider's keys: ±16 px, Home and End (230 px from either side).
    fn document_divider_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let key = match key {
            "left" => DividerKey::Left,
            "right" => DividerKey::Right,
            "home" => DividerKey::Home,
            "end" => DividerKey::End,
            _ => return false,
        };
        let geometry = SplitGeometry::new(
            f64::from(self.documents.area_width),
            self.documents.groups.ratio,
        );
        self.documents.groups.set_ratio(geometry.key(key));
        cx.notify();
        true
    }

    /// The divider follows the pointer while it is held (pointer capture: anywhere in the
    /// window). `pos` is in CSS px.
    pub(crate) fn document_divider_move(
        &mut self,
        pos: (f32, f32),
        pressed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.documents.divider_drag {
            return false;
        }
        if !pressed {
            self.documents.divider_drag = false;
            return false;
        }
        let Some(bounds) = self.documents.area.bounds() else {
            return false;
        };
        let m = self.metrics;
        let left = m.css(bounds.origin.x);
        let geometry = SplitGeometry::new(
            f64::from(self.documents.area_width),
            self.documents.groups.ratio,
        );
        self.documents
            .groups
            .set_ratio(geometry.drag(f64::from(pos.0 - left)));
        cx.notify();
        true
    }

    /// The pointer released the divider.
    pub(crate) fn document_divider_up(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.documents.divider_drag {
            return false;
        }
        self.documents.divider_drag = false;
        cx.notify();
        true
    }

    // ---- operations ------------------------------------------------------------------------

    pub(crate) fn document_begin(&mut self, cx: &mut Context<Self>) {
        self.documents.busy = true;
        self.documents.notice = None;
        self.document_sync_editing(cx);
        cx.notify();
    }

    pub(crate) fn document_end(&mut self, cx: &mut Context<Self>) {
        self.documents.busy = false;
        self.document_sync_editing(cx);
        cx.notify();
    }

    /// "Novo documento": an untitled document (at most eight documents).
    pub(crate) fn document_new(&mut self, cx: &mut Context<Self>) {
        if self.documents_disabled() {
            return;
        }
        self.documents.notice = None;
        match self.documents.registry.create() {
            Ok(id) => {
                self.document_editor(id, "", cx);
                self.documents_view(Some(id), cx);
                self.documents_changed(cx);
            }
            Err(code) => self.documents.notice = Some(code.message().to_owned()),
        }
        self.document_sync_editing(cx);
        cx.notify();
    }

    /// "Abrir arquivo neste grupo" / "Novo documento neste grupo": the empty group takes the
    /// focus first.
    fn document_into_group(&mut self, side: Side, create: bool, cx: &mut Context<Self>) {
        if !self.document_focus_group(side, Some(None), cx) {
            return;
        }
        if create {
            self.document_new(cx);
        } else {
            self.document_open(false, cx);
        }
    }

    /// "Abrir arquivo" (the system picker) or, from the project popover, "Abrir arquivo
    /// avulso" (`standalone`: once the file is authorized the project closes).
    pub(crate) fn document_open(&mut self, standalone: bool, cx: &mut Context<Self>) {
        if self.documents_disabled() || (standalone && self.explorer_disabled()) {
            return;
        }
        self.document_begin(cx);
        let prompt = if standalone {
            dialogs::STANDALONE_BUTTON
        } else {
            dialogs::OPEN_BUTTON
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match picked.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => paths.into_iter().next(),
                _ => None,
            };
            let Some(path) = path else {
                let _ = this.update(cx, |this, cx| this.document_end(cx));
                return;
            };
            let result = match picked_path(&path) {
                Some(path) => {
                    cx.background_executor()
                        .spawn(async move { document_fs::open(&path) })
                        .await
                }
                None => Err(DocumentError::Unsupported),
            };
            let _ = this.update(cx, |this, cx| {
                let opened = this.document_adopt(result.map(|o| (o, None)), cx);
                this.document_end(cx);
                if opened && standalone {
                    if this.explorer.session.root().is_some() {
                        let standalone = this.documents.registry.active_id();
                        this.release_project_excluding(standalone, cx);
                    }
                    if this.menu == Some(crate::panels::Menu::Project) {
                        this.set_menu(None, None, None, cx);
                    }
                    this.browse_project(cx);
                }
            });
        })
        .detach();
    }

    /// A file the Explorer opened through its grant (`ExplorerSession.open`).
    pub(crate) fn document_open_node(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if self.documents_disabled() || self.explorer_disabled() {
            return;
        }
        self.document_begin(cx);
        self.explorer_open_file(id, cx);
    }

    /// The Explorer's open ended (on the UI thread, with its result). Whether the file is
    /// now the active document.
    pub(crate) fn document_explorer_opened(
        &mut self,
        node: NodeId,
        result: Result<(Opened, Vec<String>), (Option<DocumentError>, String)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let root = self.explorer.session.root().map(|r| r.id.0);
        // A refusal shows in the editor's feedback; the Explorer keeps no error of its own
        // (an open refusal never sets the active tab's error).
        let outcome = match result {
            Ok((opened, names)) => {
                let location = root.map(|root| Location { root, names });
                if self.document_adopt(Ok((opened, location)), cx) {
                    Ok(())
                } else {
                    Err(None)
                }
            }
            Err((_, message)) => {
                self.documents.notice = Some(message);
                Err(None)
            }
        };
        let opened = outcome.is_ok();
        self.explorer
            .session
            .open(node, geppio_core::explorer::NodeKind::File, |_, _| outcome);
        self.document_end(cx);
        opened
    }

    /// Takes an opened file into the registry (`select`): a file already open activates its
    /// tab in the focused group; otherwise it must fit the limits and opens there. Returns
    /// whether a document is now active for it.
    fn document_adopt(
        &mut self,
        result: Result<(Opened, Option<Location>), DocumentError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (opened, location) = match result {
            Ok(value) => value,
            Err(code) => {
                self.documents.notice = Some(code.message().to_owned());
                return false;
            }
        };
        let path = opened.evidence.path.to_lowercase();
        let existing = self
            .documents
            .evidence
            .iter()
            .find(|(_, e)| e.path.to_lowercase() == path)
            .map(|(id, _)| *id);
        if let Some(id) = existing {
            self.documents.registry.activate(id);
            self.documents_view(Some(id), cx);
            return true;
        }
        if let Err(code) = self.documents.registry.admit(opened.evidence.bytes.len()) {
            self.documents.notice = Some(code.message().to_owned());
            return false;
        }
        let Opened {
            evidence,
            decoded,
            name,
            label,
        } = opened;
        let id =
            self.documents
                .registry
                .open(name, label, location, decoded.text.clone(), decoded.bom);
        self.documents.evidence.insert(id, evidence);
        self.document_editor(id, &decoded.text, cx);
        self.documents_view(Some(id), cx);
        self.documents_changed(cx);
        true
    }

    /// A file the project search or Quick Open read through the grant, taken into the
    /// registry like [`Self::document_adopt`]. An open document at the same path keeps its
    /// model, draft and undo history and becomes active only when [`reuse_tab`] accepts it:
    /// for a search match (`witness`) its saved evidence must be the scanned file, for Quick
    /// Open the same file. Returns the document, or the refusal's message (a stale match or
    /// file, the eight-tab and byte limits).
    pub(crate) fn document_adopt_found(
        &mut self,
        opened: Opened,
        location: Option<Location>,
        witness: Option<&crate::search_fs::Witness>,
        cx: &mut Context<Self>,
    ) -> Result<DocumentId, String> {
        let path = opened.evidence.path.to_lowercase();
        let existing = self
            .documents
            .evidence
            .iter()
            .find(|(_, e)| e.path.to_lowercase() == path)
            .map(|(id, e)| (*id, e.clone()));
        if let Some((id, held)) = existing {
            reuse_tab(&held, &opened.evidence, witness)?;
            self.documents.registry.activate(id);
            self.documents_view(Some(id), cx);
            return Ok(id);
        }
        if let Err(code) = self.documents.registry.admit(opened.evidence.bytes.len()) {
            return Err(code.message().to_owned());
        }
        let Opened {
            evidence,
            decoded,
            name,
            label,
        } = opened;
        let id =
            self.documents
                .registry
                .open(name, label, location, decoded.text.clone(), decoded.bom);
        self.documents.evidence.insert(id, evidence);
        self.document_editor(id, &decoded.text, cx);
        self.documents_view(Some(id), cx);
        self.documents_changed(cx);
        Ok(id)
    }

    /// `revealMatch`: selects `line:column` (UTF-16, from 1) and `length` units in the
    /// focused group's view of `id` and centres it, only while `id` is the session's
    /// document, its draft equals the saved text and the model shows it. The editor takes
    /// the focus at the next frame.
    pub(crate) fn document_reveal(
        &mut self,
        id: DocumentId,
        (line, column, length): (usize, usize, usize),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(document) = self.documents.registry.get(id) else {
            return false;
        };
        if self.documents.current_id() != Some(id) || document.dirty() {
            return false;
        }
        let expected = editor_text(&document.draft).into_owned();
        let Some(editor) = self.documents.active_editor().cloned() else {
            return false;
        };
        let range = {
            let model = editor.read(cx).text();
            if *model != *expected {
                return false;
            }
            model_range(&model, line, column, length)
        };
        let Some(range) = range else {
            return false;
        };
        editor.update(cx, |e, cx| e.reveal_range(range, cx));
        self.pending_handle_focus = Some(editor.focus_handle(cx));
        true
    }

    fn document_save_job(&self, id: DocumentId) -> Option<SaveJob> {
        let document = self.documents.registry.get(id)?;
        let folder = self
            .explorer
            .root_folder()
            .map(PathBuf::from)
            .unwrap_or_default();
        Some(SaveJob {
            untitled: document.untitled,
            uncertain: self.documents.registry.may_save(id).is_err(),
            text: document.draft.clone(),
            bytes: codec::encode(&document.draft, document.bom),
            evidence: self.documents.evidence.get(&id).cloned(),
            name: document.name.clone(),
            folder,
            protected: self.documents.protected.clone(),
            reserved: self
                .documents
                .evidence
                .iter()
                .filter(|(other, _)| **other != id)
                .map(|(_, e)| e.path.to_lowercase())
                .collect(),
            owner: crate::platform::active_window(),
        })
    }

    /// A confirmed save (`renamed` for a Save As: the new name, label and location).
    fn document_saved(
        &mut self,
        id: DocumentId,
        evidence: Evidence,
        text: String,
        renamed: bool,
        cx: &mut Context<Self>,
    ) {
        let destination = renamed.then(|| {
            let (name, label) = document_fs::name_and_label(&evidence.path);
            let location = self.project_folder().and_then(|(root, folder)| {
                document_fs::names_below(&folder, &evidence.path)
                    .map(|names| Location { root, names })
            });
            (name, label, location)
        });
        self.documents.evidence.insert(id, evidence);
        self.documents.registry.saved(id, text, destination);
        self.documents.disk_version += 1;
        self.document_sync_editing(cx);
        self.documents_changed(cx);
        // The saved disk changed: the Git status follows (`diskVersion`).
        self.git_sync(Some(crate::git_view::DiskChange::Saved), cx);
        cx.notify();
    }

    /// A refused or failed operation on `id`: its error, and the notice (named when it is not
    /// the session's document).
    fn document_failed(&mut self, id: DocumentId, code: DocumentError, cx: &mut Context<Self>) {
        let message = code.message();
        self.documents.registry.set_error(id, code, message);
        if code == DocumentError::Unconfirmed {
            self.documents.disk_version += 1;
        }
        let label = self
            .documents
            .registry
            .get(id)
            .map(|d| d.label.clone())
            .unwrap_or_default();
        self.documents.notice = Some(if self.documents.current_id() == Some(id) {
            message.to_owned()
        } else {
            format!("{label} — {message}")
        });
        self.documents_changed(cx);
        cx.notify();
    }

    /// The capture and the drafts a document operation on `ids` resolves.
    fn document_resolving(&self, ids: &[DocumentId]) -> (Captured, Vec<Draft>) {
        (
            self.documents.recovery.capture(),
            resolved_drafts(&self.documents.registry, ids),
        )
    }

    /// "Salvar arquivo" and Ctrl+S: the session's document (an untitled one asks for a
    /// destination).
    pub(crate) fn document_save(&mut self, choose: bool, cx: &mut Context<Self>) {
        let Some(id) = self.documents.current_id() else {
            return;
        };
        if self.documents_disabled() {
            return;
        }
        let (captured, resolved) = self.document_resolving(&[id]);
        self.document_begin(cx);
        cx.spawn(async move |this, cx| {
            let end = save_document(this.clone(), id, choose, cx).await;
            let _ = this.update(cx, |this, cx| {
                if end == SaveEnd::Done {
                    this.recovery_retire(vec![id], captured, resolved, cx);
                    this.documents_changed(cx);
                }
                this.document_end(cx)
            });
        })
        .detach();
    }

    /// "Salvar todos": every document in opening order; a clean file is skipped, an untitled
    /// document asks for its destination; the first cancel or failure stops. The feedback
    /// lists every document's outcome.
    pub(crate) fn document_save_all(&mut self, cx: &mut Context<Self>) {
        if self.documents_disabled() || self.documents.registry.is_empty() {
            return;
        }
        let ids = self.documents.registry.ids();
        let (captured, resolved) = self.document_resolving(&ids);
        self.document_begin(cx);
        cx.spawn(async move |this, cx| {
            let mut statuses: Vec<(DocumentId, SaveStatus)> =
                ids.iter().map(|id| (*id, SaveStatus::Pending)).collect();
            for (id, status) in statuses.iter_mut() {
                let clean = this
                    .update(cx, |this, _| {
                        this.documents
                            .registry
                            .get(*id)
                            .is_some_and(|d| !d.untitled && !d.dirty())
                    })
                    .unwrap_or(false);
                if clean {
                    *status = SaveStatus::Clean;
                    continue;
                }
                *status = match save_document(this.clone(), *id, false, cx).await {
                    SaveEnd::Done => SaveStatus::Saved,
                    SaveEnd::Canceled => SaveStatus::Canceled,
                    SaveEnd::Failed => SaveStatus::Failed,
                };
                if *status != SaveStatus::Saved {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                let entries: Vec<(String, SaveStatus)> = statuses
                    .iter()
                    .map(|(id, status)| {
                        let name = this
                            .documents
                            .registry
                            .get(*id)
                            .map_or_else(|| "Documento".to_owned(), |d| d.name.clone());
                        (name, *status)
                    })
                    .collect();
                let failure = this
                    .documents
                    .notice
                    .clone()
                    .filter(|_| statuses.iter().any(|(_, s)| *s == SaveStatus::Failed));
                let mut summary = save_summary(&entries);
                if let Some(failure) = failure {
                    summary = format!("{summary}. {failure}");
                }
                this.documents.notice = Some(summary);
                let resolved_ids: Vec<DocumentId> = statuses
                    .iter()
                    .filter(|(_, s)| matches!(s, SaveStatus::Saved | SaveStatus::Clean))
                    .map(|(id, _)| *id)
                    .collect();
                this.recovery_retire(resolved_ids, captured, resolved, cx);
                this.documents_changed(cx);
                this.document_end(cx);
            });
        })
        .detach();
    }

    /// "Recarregar do disco": rereads the session's file; a dirty draft is discarded only
    /// after the native confirmation (Cancel by default). The editor's history restarts when
    /// the text changes; every view keeps its selection and scroll where they still fit.
    pub(crate) fn document_reload(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.documents.current_id() else {
            return;
        };
        let Some(evidence) = self.documents.evidence.get(&id).cloned() else {
            return;
        };
        if self.documents_disabled() {
            return;
        }
        let dirty = self.documents.registry.get(id).is_some_and(|d| d.dirty());
        let owner = crate::platform::active_window();
        let (captured, resolved) = self.document_resolving(&[id]);
        self.document_begin(cx);
        cx.spawn(async move |this, cx| {
            if dirty && ask(cx, owner, dialogs::reload()).await != 1 {
                let _ = this.update(cx, |this, cx| this.document_end(cx));
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move { document_fs::reload(&evidence) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((evidence, decoded)) => {
                        this.document_reloaded(id, evidence, decoded, cx);
                        this.recovery_retire(vec![id], captured, resolved, cx);
                        this.documents_changed(cx);
                    }
                    Err(code) => this.document_failed(id, code, cx),
                }
                this.document_end(cx);
            });
        })
        .detach();
    }

    fn document_reloaded(
        &mut self,
        id: DocumentId,
        evidence: Evidence,
        decoded: codec::Decoded,
        cx: &mut Context<Self>,
    ) {
        self.document_take_disk(id, evidence, decoded.text, decoded.bom, cx);
        self.documents.notice = Some(registry::RELOADED.to_owned());
    }

    /// A new confirmed disk state replaces document `id`'s draft (a reload, or a replacement
    /// written over its clean file): a new revision, the evidence, and, when the displayed
    /// text changes, the model's text with its undo history reset (each view keeps its
    /// selection and scroll where they still fit).
    fn document_take_disk(
        &mut self,
        id: DocumentId,
        evidence: Evidence,
        text: String,
        bom: bool,
        cx: &mut Context<Self>,
    ) {
        let decoded = codec::Decoded { text, bom };
        let changed = self
            .documents
            .registry
            .get(id)
            .is_some_and(|d| editor_text(&d.draft) != editor_text(&decoded.text));
        self.documents.evidence.insert(id, evidence);
        self.documents
            .registry
            .reloaded(id, decoded.text.clone(), decoded.bom);
        self.documents.disk_version += 1;
        let views: Vec<Entity<CodeEditor>> = self
            .documents
            .views
            .get(&id)
            .map(|v| v.iter().flatten().cloned().collect())
            .unwrap_or_default();
        if let Some(first) = views.first().cloned() {
            if changed {
                let kept: Vec<((usize, usize), (f32, f32))> = views
                    .iter()
                    .map(|v| {
                        let view = v.read(cx);
                        (view.selection_utf16(), view.scroll_offset())
                    })
                    .collect();
                first.update(cx, |e, cx| e.set_text(&decoded.text, cx));
                for (view, (selection, scroll)) in views.iter().zip(kept) {
                    view.update(cx, |e, cx| {
                        e.set_selection_utf16(selection.0, selection.1, cx);
                        e.set_scroll_offset(scroll, cx);
                    });
                }
                self.documents.budget.release(&id.0.to_string());
                self.documents.limited.remove(&id);
            }
            let version = first.read(cx).alternative_version();
            let ledger = self.documents.ledgers.entry(id).or_default();
            if changed {
                ledger.clear();
            }
            ledger.record(version, &decoded.text);
        }
    }

    // ---- the filtered replacement's tabs ---------------------------------------------------

    /// `searchBinding(path, witness)`: while any document has an uncertain outcome (an
    /// unconfirmed save, rename or replacement, whose file may now lie at another path) every
    /// file is left out; an open tab on the file must be clean (no pending draft) and its saved
    /// evidence must be the scanned file, and binds the preview to its id and revision. The
    /// app profile's exclusion is checked off the UI thread ([`crate::replace_fs`]). `Err`
    /// leaves the file out.
    #[allow(clippy::result_unit_err)]
    pub(crate) fn document_replace_binding(
        &self,
        path: &str,
        witness: &crate::search_fs::Witness,
    ) -> Result<Option<replace::Binding>, ()> {
        if self.documents.registry.any_uncertain() {
            return Err(());
        }
        let lower = path.to_lowercase();
        let Some((id, evidence)) = self
            .documents
            .evidence
            .iter()
            .find(|(_, e)| e.path.to_lowercase() == lower)
        else {
            return Ok(None);
        };
        let document = self.documents.registry.get(*id).ok_or(())?;
        replace_binding(document, evidence, witness).map(Some)
    }

    /// The bound tab is still open, at its revision, clean and without an uncertain outcome
    /// (`replacementMarks().clean`).
    pub(crate) fn document_replace_clean(&self, binding: replace::Binding) -> bool {
        self.documents
            .registry
            .get(DocumentId(binding.document))
            .is_some_and(|d| replace_clean(d, binding))
    }

    /// An open document holds the file at `path` (`hasFileAt`).
    pub(crate) fn document_holds(&self, path: &str) -> bool {
        let lower = path.to_lowercase();
        self.documents
            .evidence
            .values()
            .any(|e| e.path.to_lowercase() == lower)
    }

    /// The bound clean tab adopts a confirmed replacement (`applyReplacement`): the new
    /// evidence and revision, and its text with the undo history reset when it changed.
    /// `false` when the tab moved meanwhile (the outcome is then uncertain).
    pub(crate) fn document_replace_adopt(
        &mut self,
        binding: replace::Binding,
        path: &str,
        applied: crate::replace_fs::Applied,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = DocumentId(binding.document);
        let held = self
            .documents
            .evidence
            .get(&id)
            .is_some_and(|e| e.path.to_lowercase() == path.to_lowercase());
        if !held || !self.document_replace_clean(binding) {
            return false;
        }
        if applied.wrote {
            self.document_take_disk(id, applied.evidence, applied.text, applied.bom, cx);
            self.document_sync_editing(cx);
            self.documents_changed(cx);
        }
        true
    }

    /// An uncertain replacement of a bound tab's file (`lost()`): the tab keeps its text and
    /// shows the error; a later preview leaves it out until it is reloaded.
    pub(crate) fn document_replace_lost(
        &mut self,
        binding: Option<replace::Binding>,
        cx: &mut Context<Self>,
    ) {
        if let Some(binding) = binding {
            let id = DocumentId(binding.document);
            if self.documents.registry.get(id).is_some() {
                self.documents.registry.set_error(
                    id,
                    DocumentError::Unconfirmed,
                    replace::texts::LOST,
                );
            }
        }
        self.documents.disk_version += 1;
        cx.notify();
    }

    /// Removes a document without asking (it is clean or its draft was resolved). Returns
    /// the registry's new active document.
    fn document_remove(&mut self, id: DocumentId, cx: &mut Context<Self>) -> Option<DocumentId> {
        let active = self.documents.registry.close(id);
        self.documents.evidence.remove(&id);
        self.documents.views.remove(&id);
        self.documents.ledgers.remove(&id);
        self.documents.tab_focus.retain(|(_, tab), _| *tab != id);
        self.documents.limited.remove(&id);
        self.documents
            .ignored
            .retain(|(document, _)| *document != id);
        self.documents.budget.release(&id.0.to_string());
        self.documents.disk_version += 1;
        cx.notify();
        active
    }

    /// The status bar's language (`setLanguage`): the session-only label, never the bytes.
    pub(crate) fn document_set_language(&mut self, label: &str, cx: &mut Context<Self>) {
        let (Some(id), Some(language)) =
            (self.documents.current_id(), DocumentLanguage::parse(label))
        else {
            return;
        };
        if self.documents_disabled() {
            return;
        }
        self.documents.registry.set_language(id, language);
        self.document_sync_editing(cx);
        cx.notify();
    }

    /// Ctrl+S anywhere in the window while a document is active (`useCoreSessions` `save`).
    pub(crate) fn document_shortcut(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        let ctrl = (k.modifiers.control || k.modifiers.platform) && !k.modifiers.alt;
        if !(ctrl && !k.modifiers.shift && k.key == "s") || self.documents.current_id().is_none() {
            return false;
        }
        self.document_save(false, cx);
        true
    }

    /// The window is closing (caption, Alt+F4, Ctrl+W): every dirty draft asks Salvar,
    /// Descartar or Cancelar in opening order; a cancel or a failed save keeps the window
    /// and every draft. Then the resolved drafts' recovery copies are retired, the project is
    /// remembered and the window closes. Returns whether it may close now.
    pub(crate) fn close_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A running document operation, the drafts' decisions or their retirement block the
        // close (busy refuses it).
        if self.documents.busy
            || self.documents.closing
            || self.documents.recovery.close == CloseRetire::Waiting
        {
            return false;
        }
        // The close begins: the search and the Quick Open inventory are revoked and Quick
        // Open closes.
        self.project_jobs_revoke(cx);
        self.explorer_remember_window(window);
        if self.documents.close_resolved || !self.documents.registry.any_dirty() {
            // The copies go first; their end resumes the close.
            if !self.recovery_close_ready(cx) {
                self.document_sync_editing(cx);
                return false;
            }
            let may_close = self.explorer_close_requested(window, cx);
            // Waiting or remembering: the drafts stay locked until the window goes.
            self.document_sync_editing(cx);
            return may_close;
        }
        // The capture and the drafts the close resolves are taken before any decision.
        self.recovery_close_began();
        self.documents.closing = true;
        self.document_begin(cx);
        let owner = crate::platform::active_window();
        let ids = self.documents.registry.ids();
        cx.spawn(async move |this, cx| {
            let mut resolved = true;
            for id in ids {
                let Ok(Some((name, path))) = this.update(cx, |this, _| {
                    let document = this.documents.registry.get(id).filter(|d| d.dirty())?;
                    let path = this.documents.evidence.get(&id).map(|e| e.path.clone());
                    Some((document.label.clone(), path))
                }) else {
                    continue;
                };
                match ask(cx, owner, dialogs::unsaved(&name, path.as_deref())).await {
                    dialogs::SAVE => {
                        if save_document(this.clone(), id, false, cx).await != SaveEnd::Done {
                            resolved = false;
                            break;
                        }
                        // A saved draft's copy goes at once (`afterSave`).
                        let _ = this.update(cx, |this, cx| this.recovery_close_saved(id, cx));
                    }
                    dialogs::DISCARD => {}
                    _ => {
                        resolved = false;
                        break;
                    }
                }
            }
            let _ = this.update(cx, |this, cx| {
                if resolved {
                    this.documents.close_resolved = true;
                    // The copies are retired first; `recovery.close` keeps every draft
                    // locked until the close goes on, then `explorer.closing` does.
                    let ready = this.recovery_close_ready(cx);
                    let may_close = ready && this.explorer_close_resume(cx);
                    this.documents.closing = false;
                    this.document_end(cx);
                    if may_close {
                        this.explorer_close_now(cx);
                    }
                } else {
                    // Cancelar or a failed save: a later close takes a new capture.
                    this.recovery_close_canceled();
                    this.documents.closing = false;
                    this.document_end(cx);
                }
            });
        })
        .detach();
        false
    }

    // ---- rendering -------------------------------------------------------------------------

    /// `FileEditor`'s content (toolbar, group tools, the groups, feedback and the pilot note)
    /// for a container `width` CSS px wide; `locked` is Edit, where the widget is inert. The
    /// caller draws the card or the widget frame around it. The Code card and the
    /// `host:file-editor` widget both render through here.
    pub(crate) fn document_card(
        &mut self,
        width: f32,
        locked: bool,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        self.document_follow_focus(window, cx);
        self.document_sync_editing(cx);
        self.documents.area_width = width;
        let compact = width <= 700.0;
        let disabled = self.documents_disabled() || locked;
        let registry = &self.documents.registry;
        let count = registry.len();
        let active = self.documents.current().cloned();
        let root = self.explorer.session.root().map(|r| r.id.0);
        let scope = active
            .as_ref()
            .and_then(|d| registry.scope(d.id, root))
            .map(|s| s.label());
        let dirty = active.as_ref().is_some_and(|d| d.dirty());
        let can_reload = active.as_ref().is_some_and(|d| !d.untitled);
        let tool = |id: &'static str,
                    label: &'static str,
                    icon_name: &'static str,
                    title: &'static str,
                    off: bool| {
            let b = button(id).disabled(off);
            let b = if compact {
                b.icon(icon_name, 18.0)
                    .padding_x(4.0)
                    .accessible_name(label)
            } else {
                b.label(label)
            };
            b.tooltip(title)
        };
        let view = cx.entity().downgrade();
        let act = move |f: fn(&mut Workbench, &mut Context<Workbench>)| {
            let view = view.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                let _ = view.update(cx, f);
            }
        };
        let title_text = active.as_ref().map_or(
            SharedString::from(geppio_core::apps::code::NO_OPEN_FILE),
            |d| SharedString::from(format!("{}{}", d.name, if dirty { " •" } else { "" })),
        );
        // `<strong>` name (and " •" while dirty) with `<small> · scope</small>`.
        let title = div()
            .flex()
            .items_baseline()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .font_weight(css_weight(700.0))
            .child(
                div()
                    .flex_none()
                    .max_w_full()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(title_text),
            )
            .when_some(scope, |el, scope| {
                el.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(m.px(13.0 * 0.83))
                        .child(format!(" · {scope}")),
                )
            });
        let title = titled(
            div()
                .id("code-editor-title")
                .flex_grow(1.0)
                .flex_shrink(1.0)
                // A basis of 100px less ~12px: GPUI measures the button labels
                // slightly wide, which would wrap the full toolbar at 1280px.
                .when(!compact, |el| el.flex_basis(m.px(88.0)))
                .when(compact, |el| el.flex_basis(m.px(0.0)))
                .min_w_0()
                .child(title),
            "code-editor-title",
            active
                .as_ref()
                .zip(scope)
                .map(|(d, scope)| SharedString::from(format!("{} · {scope}", d.name))),
        );
        let has_document = active.is_some();
        let toolbar = div()
            .flex()
            .flex_none()
            .items_center()
            .border_b(m.border(1.0))
            .border_color(t.border)
            .map(|el| {
                if compact {
                    el.gap(m.px(4.0)).px(m.px(6.0)).py(m.px(4.0))
                } else {
                    el.flex_wrap().gap(m.px(6.0)).p(m.px(10.0))
                }
            })
            .child(title)
            .child(
                tool(
                    "code-editor-new",
                    "Novo documento",
                    "document-plus",
                    if count >= SESSION_COUNT {
                        "Feche uma aba para criar outro documento."
                    } else {
                        "Novo documento"
                    },
                    disabled || count >= SESSION_COUNT,
                )
                .on_click(act(|this, cx| this.document_new(cx))),
            )
            .child(
                tool(
                    "code-editor-open",
                    "Abrir arquivo",
                    "folder-open",
                    "Abrir arquivo",
                    disabled,
                )
                .on_click(act(|this, cx| this.document_open(false, cx))),
            )
            .child(
                tool(
                    "code-editor-save",
                    "Salvar arquivo",
                    "document-arrow-down",
                    "Salvar arquivo",
                    disabled || !has_document,
                )
                .on_click(act(|this, cx| this.document_save(false, cx))),
            )
            .child(
                tool(
                    "code-editor-save-as",
                    "Salvar como",
                    "pencil-square",
                    if has_document {
                        "Salvar como"
                    } else {
                        "Abra ou crie um documento."
                    },
                    disabled || !has_document,
                )
                .on_click(act(|this, cx| this.document_save(true, cx))),
            )
            .child(
                tool(
                    "code-editor-save-all",
                    "Salvar todos",
                    "document-duplicate",
                    if count > 0 {
                        "Salvar documentos em ordem de abertura"
                    } else {
                        "Abra ou crie um documento."
                    },
                    disabled || count == 0,
                )
                .on_click(act(|this, cx| this.document_save_all(cx))),
            )
            .when(has_document, |el| {
                el.child(
                    tool(
                        "code-editor-reload",
                        "Recarregar do disco",
                        "arrow-path",
                        if can_reload {
                            "Recarregar do disco"
                        } else {
                            "O documento ainda não tem destino."
                        },
                        disabled || !can_reload,
                    )
                    .on_click(act(|this, cx| this.document_reload(cx))),
                )
                .child(
                    tool(
                        "code-editor-close",
                        "Fechar arquivo",
                        "x-mark",
                        "Fechar arquivo",
                        disabled,
                    )
                    .on_click(act(|this, cx| {
                        let side = this.documents.groups.active;
                        this.document_close_occurrence(side, None, cx);
                    })),
                )
            });
        let group_tools = self.document_group_tools(width, disabled, m, cx);
        let groups_area = self.document_groups(width, disabled, m, t, cx);
        let feedback = self.document_feedback();
        let show_copy = active.as_ref().is_some_and(|d| d.error.is_some());
        let feedback_row = div()
            .id("code-editor-feedback")
            .accessible_role(gpui::Role::Status)
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(m.px(8.0))
            .py(m.px(8.0))
            .px(m.px(10.0))
            .border_t(m.border(1.0))
            .border_color(t.border)
            .text_size(m.px(12.0))
            .line_height(m.px(16.0))
            .child(div().min_w_0().child(feedback))
            .when(show_copy, |el| {
                el.child(
                    button("code-editor-copy-draft")
                        .label("Copiar rascunho")
                        .text(12.0, 400.0)
                        .disabled(locked)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = this.documents.current() {
                                cx.write_to_clipboard(ClipboardItem::new_string(d.draft.clone()));
                                this.documents.notice = Some(COPIED.to_owned());
                                cx.notify();
                            }
                        })),
                )
            });
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_size(m.px(13.0))
            .line_height(m.px((13.0f32 * 1.33).round()))
            .text_color(t.text)
            .child(toolbar)
            .child(group_tools)
            .child(groups_area)
            .child(feedback_row)
            .child(
                div()
                    .flex_none()
                    .pt(m.px(4.0))
                    .px(m.px(10.0))
                    .pb(m.px(8.0))
                    .text_size(m.px(11.0))
                    .line_height(m.px(11.0 * 1.4))
                    .text_color(t.text_muted)
                    .child(LIMIT_NOTE),
            )
            // Edit: the widget's content is inert.
            .when(locked, |el| {
                el.child(
                    div()
                        .id("code-editor-inert")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude(),
                )
            })
    }

    /// The group tools row (`.file-editor-group-tools`, "Grupos do editor"): "Organizar
    /// abas", the draft recovery control, the split toggle and, with a split, the send
    /// buttons and (when narrow) "Mostrar outro grupo".
    fn document_group_tools(
        &self,
        width: f32,
        disabled: bool,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let tools = GroupTools::new(
            self.documents.groups.split,
            disabled,
            self.documents.current_id().is_some(),
            f64::from(width),
        );
        let tool = |id: &'static str, b: &groups::ToolButton| {
            button(id)
                .plain()
                .label(b.label)
                .text(12.0, 400.0)
                .disabled(!b.enabled)
                .when_some(b.title, |el, title| el.tooltip(title))
        };
        let organize_open = self.menu == Some(Menu::OrganizeTabs);
        div()
            .id("code-editor-groups")
            .accessible(gpui::Role::Group, groups::GROUP_TOOLS)
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(6.0))
            .px(m.px(6.0))
            .py(m.px(2.0))
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(anchor_probe(&self.documents.organize_anchor))
                    .child(
                        button("code-editor-tabs")
                            .plain()
                            .label(groups::ORGANIZE_TABS)
                            .text(12.0, 400.0)
                            .expanded(organize_open)
                            .disabled(disabled)
                            .focus(&self.documents.organize_trigger)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.menu == Some(Menu::OrganizeTabs) {
                                    this.set_menu(None, None, Some(window), cx);
                                } else {
                                    let trigger = this.documents.organize_trigger.clone();
                                    this.set_menu(
                                        Some(Menu::OrganizeTabs),
                                        Some(trigger),
                                        None,
                                        cx,
                                    );
                                }
                            })),
                    ),
            )
            .child(self.recovery_control(cx))
            .child(
                tool("code-editor-split", &tools.toggle)
                    .on_click(cx.listener(|this, _, _, cx| this.document_toggle_split(cx))),
            )
            .when_some(tools.open_in_other, |el, b| {
                el.child(
                    tool("code-editor-open-other", &b)
                        .on_click(cx.listener(|this, _, _, cx| this.document_send(false, cx))),
                )
            })
            .when_some(tools.move_to_other, |el, b| {
                el.child(
                    tool("code-editor-move-other", &b)
                        .on_click(cx.listener(|this, _, _, cx| this.document_send(true, cx))),
                )
            })
            .when_some(tools.show_other, |el, b| {
                el.child(tool("code-editor-show-other", &b).on_click(cx.listener(
                    |this, _, _, cx| {
                        let side = this.documents.groups.active.opposite();
                        this.document_focus_group(side, None, cx);
                    },
                )))
            })
    }

    /// "Organizar abas" (`TabActions`): six items for the focused group's selected tab, with
    /// their disabled reasons, or the wait title while busy. A choice closes the menu first.
    pub(crate) fn document_organize_menu(&self, m: Metrics, cx: &mut Context<Self>) -> AnyElement {
        let items = groups::tab_actions(&self.documents.groups, self.documents_disabled());
        let id = |action: TabAction| -> SharedString {
            match action {
                TabAction::MoveLeft => "organize-move-left",
                TabAction::MoveRight => "organize-move-right",
                TabAction::TogglePin => "organize-pin",
                TabAction::CloseOthers => "organize-close-others",
                TabAction::CloseGroup => "organize-close-group",
                TabAction::CloseAll => "organize-close-all",
            }
            .into()
        };
        let focusable: Vec<SharedString> = items
            .iter()
            .filter(|item| item.enabled)
            .map(|item| id(item.action))
            .collect();
        let view = cx.entity().downgrade();
        let close = move |window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.set_menu(None, None, Some(window), cx));
        };
        popover("organize-tabs", &self.documents.organize_anchor)
            .width(260.0)
            .padding(9.0, 11.0)
            .menu(focusable)
            .on_dismiss(close.clone())
            .on_escape(close)
            .child(
                div()
                    .id("organize-tabs-menu")
                    .accessible(gpui::Role::Menu, groups::ORGANIZE_TABS)
                    .flex()
                    .flex_col()
                    // `.file-editor-group-tools button { font-size: 12px }` also reaches the
                    // popover's items (it renders inside the tools row).
                    .text_size(m.px(12.0))
                    .children(items.into_iter().map(|item| {
                        let action = item.action;
                        let key = id(action);
                        titled(
                            div().id(SharedString::from(format!("{key}-title"))).child(
                                menu_item(key.clone(), item.label)
                                    .disabled(!item.enabled)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.set_menu(None, None, Some(window), cx);
                                        this.document_tab_action(action, cx);
                                    })),
                            ),
                            format!("{key}-title"),
                            Some(SharedString::from(item.title)),
                        )
                    })),
            )
            .into_any_element()
    }

    /// `.file-editor-groups`: one group, both with the 8 px divider between them, or (a
    /// split narrower than 468 px) only the focused one.
    fn document_groups(
        &mut self,
        width: f32,
        disabled: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let split = self.documents.groups.split;
        let narrow = f64::from(width) < groups::NARROW;
        let active = self.documents.groups.active;
        let geometry = SplitGeometry::new(f64::from(width), self.documents.groups.ratio);
        let area = div()
            .id("code-editor-groups-area")
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .child(anchor_probe(&self.documents.area));
        if !split {
            return area.child(self.document_group(Side::Left, disabled, m, t, cx).flex_1());
        }
        if narrow {
            return area.child(self.document_group(active, disabled, m, t, cx).flex_1());
        }
        // A half-pixel divider edge rounds up here, where GPUI would snap it down.
        let first = geometry.first as f32;
        let left = self
            .document_group(Side::Left, disabled, m, t, cx)
            .flex_none()
            .w(m.px(first) + m.half_pixel_nudge(first));
        let right = self
            .document_group(Side::Right, disabled, m, t, cx)
            .flex_1();
        let accent = t.accent;
        let divider = div()
            .automation_id("code-editor-divider")
            .accessible(gpui::Role::Splitter, groups::DIVIDER)
            .aria_orientation(gpui::Orientation::Vertical)
            .aria_min_numeric_value(geometry.value_min)
            .aria_max_numeric_value(geometry.value_max)
            .aria_numeric_value(geometry.value_now)
            .track_focus(&self.documents.divider_focus.clone().tab_stop(true))
            .flex_none()
            .w(m.px(groups::DIVIDER_WIDTH as f32))
            .h_full()
            .bg(if self.documents.divider_drag {
                accent
            } else {
                t.border
            })
            .hover(move |s| s.bg(accent))
            .focus_visible(move |s| s.bg(accent))
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.documents.divider_drag = true;
                    window.focus(&this.documents.divider_focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if this.document_divider_key(e.keystroke.key.as_str(), cx) {
                    cx.stop_propagation();
                }
            }));
        area.child(left).child(divider).child(right)
    }

    /// One group (`GroupPane`): its tab strip and its editor, or the empty states.
    fn document_group(
        &mut self,
        side: Side,
        disabled: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let split = self.documents.groups.split;
        let group = self.documents.groups.group(side).clone();
        let tabs = (!group.tabs.is_empty()).then(|| self.document_tabs(side, disabled, m, t, cx));
        let body = match group
            .selected
            .and_then(|id| self.documents.view(id, side).cloned())
        {
            // The editor's own layers paint over an inset focus outline, so none is
            // drawn here.
            Some(editor) => div()
                .id(match side {
                    Side::Left => "file-editor-document-panel",
                    Side::Right => "file-editor-second-panel",
                })
                .accessible_role(gpui::Role::TabPanel)
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                // A press inside the other group's editor focuses that group first.
                .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                    if this.documents.groups.active != side {
                        this.document_focus_group(side, None, cx);
                    }
                }))
                .child(editor)
                .into_any_element(),
            None if split => self.document_empty_group(side, disabled, m, cx),
            None => empty_state(m).into_any_element(),
        };
        div()
            .id(match side {
                Side::Left => "code-editor-group-left",
                Side::Right => "code-editor-group-right",
            })
            .accessible(gpui::Role::Region, side.label())
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .children(tabs)
            .child(body)
    }

    /// An empty group of a split: "Este grupo está vazio." and its two actions.
    fn document_empty_group(
        &self,
        side: Side,
        disabled: bool,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (open, create) = groups::empty_group_buttons(disabled, self.documents.registry.len());
        let suffix = match side {
            Side::Left => "left",
            Side::Right => "right",
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .child(
                div()
                    .max_w(m.px(520.0))
                    .p(m.px(24.0))
                    .child(div().my(m.px(10.0)).child(groups::EMPTY_GROUP))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .child(
                                button(SharedString::from(format!(
                                    "code-editor-open-here-{suffix}"
                                )))
                                .plain()
                                .label(groups::OPEN_HERE)
                                .disabled(!open)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.document_into_group(side, false, cx),
                                )),
                            )
                            .child(
                                button(SharedString::from(format!(
                                    "code-editor-create-here-{suffix}"
                                )))
                                .plain()
                                .label(groups::CREATE_HERE)
                                .disabled(!create)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.document_into_group(side, true, cx),
                                )),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// The feedback line: an operation, a notice, the error, else the document's state.
    fn document_feedback(&self) -> String {
        let active = self.documents.current();
        status::feedback_label(
            self.documents.busy,
            self.documents.notice.as_deref(),
            active.and_then(|d| d.error.as_deref()),
            false,
            active.map(|d| FeedbackDocument {
                untitled: d.untitled,
                bom: d.bom,
                dirty: d.dirty(),
            }),
        )
    }

    /// A group's tab strip (`role="tablist"`, "Arquivos abertos", or "Arquivos do grupo
    /// 1/2" with a split): name, pin mark, dirty mark, close button; the selected tab is
    /// underlined with the accent. Arrow keys, Home and End select; Delete closes;
    /// Alt+Shift+←/→ and dragging reorder; a middle click closes.
    fn document_tabs(
        &mut self,
        side: Side,
        disabled: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let group = self.documents.groups.group(side).clone();
        let split = self.documents.groups.split;
        let prefix = match side {
            Side::Left => "",
            Side::Right => "right-",
        };
        let mut tabs = Vec::with_capacity(group.tabs.len());
        for (index, id) in group.tabs.iter().copied().enumerate() {
            let Some(d) = self.documents.registry.get(id) else {
                continue;
            };
            let selected = group.selected == Some(id);
            let pinned = self.documents.groups.is_pinned(&id);
            let focus = self
                .documents
                .tab_focus
                .entry((side, id))
                .or_insert_with(|| cx.focus_handle())
                .clone();
            let name = SharedString::from(d.name.clone());
            let tab_id = format!("document-tab-{prefix}{}", id.0);
            let tab =
                div()
                    .automation_id(SharedString::from(tab_id.clone()))
                    .accessible(gpui::Role::Tab, name.clone())
                    .accessible_selected(selected)
                    .aria_keyshortcuts(groups::REORDER_SHORTCUTS)
                    .when(pinned, |el| el.aria_description(groups::PINNED_TAB))
                    .when(!disabled, |el| el.track_focus(&focus.tab_stop(selected)))
                    .flex()
                    .items_center()
                    .gap(m.px(6.0))
                    .min_w_0()
                    .max_w(m.px(190.0))
                    .py(m.px(5.0))
                    .px(m.px(8.0))
                    .text_size(m.px(12.0))
                    .line_height(m.px(16.0))
                    .when(disabled, |el| el.text_color(t.text_muted))
                    .when(!disabled, |el| {
                        el.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.document_tab_click(side, id, cx)
                            }))
                            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                                if this.document_tab_key(side, index, e, window, cx) {
                                    cx.stop_propagation();
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |this, _, _, cx| {
                                    this.document_close_occurrence(side, Some(id), cx)
                                }),
                            )
                            .on_drag(
                                TabDrag {
                                    id,
                                    name: name.clone(),
                                },
                                |drag: &TabDrag, _, _, cx| {
                                    cx.new(|_| TabDragView {
                                        name: drag.name.clone(),
                                    })
                                },
                            )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(name.clone()),
                    )
                    .when(pinned, |el| {
                        el.child(div().flex_none().child(groups::PIN_GLYPH))
                    })
                    .when(d.dirty(), |el| {
                        el.child(
                            div()
                                .id(SharedString::from(format!("{tab_id}-dirty")))
                                .accessible_name(UNSAVED_MARK)
                                .flex_none()
                                .text_size(m.px(9.0))
                                .child("●"),
                        )
                    });
            let tab = titled(tab, tab_id.clone(), Some(d.title().into()));
            let close =
                geppui::icon_button(
                    SharedString::from(format!("document-tab-close-{prefix}{}", id.0)),
                    "x-mark",
                )
                .label(groups::close_tab_label(&d.name))
                .size(22.0, 14.0)
                .color(t.text)
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.document_close_occurrence(side, Some(id), cx)
                }));
            tabs.push(
                div()
                    .automation_id(SharedString::from(format!("{tab_id}-box")))
                    .flex()
                    .flex_none()
                    .items_center()
                    .max_w(m.px(220.0))
                    // `border-right: 1px` and `border-bottom: 2px` (transparent, the accent when
                    // selected) are drawn as children: GPUI paints an element's own border
                    // over its children and has one border colour.
                    .relative()
                    .pr(m.border(1.0))
                    .pb(m.px(2.0))
                    .when(selected, |el| el.bg(t.border))
                    .when(!disabled, |el| {
                        // A tab of the other group is not in this one: nothing moves.
                        el.on_drop(cx.listener(move |this, drag: &TabDrag, _, cx| {
                            this.document_reorder(side, drag.id, index, cx);
                        }))
                    })
                    .child(tab)
                    .child(close)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(m.border(1.0))
                            .bg(t.border),
                    )
                    // The underline covers the right border's corner.
                    .when(selected, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(m.px(2.0))
                                .bg(t.accent),
                        )
                    })
                    .into_any_element(),
            );
        }
        div()
            .id(match side {
                Side::Left => "code-editor-tabs-strip",
                Side::Right => "code-editor-tabs-strip-right",
            })
            .accessible(gpui::Role::TabList, side.tablist_label(split))
            .flex()
            .flex_none()
            .min_h(m.px(30.0))
            .max_w_full()
            .overflow_x_scroll()
            .border_b(m.border(1.0))
            .border_color(t.border)
            .children(tabs)
            .into_any_element()
    }

    /// A tab's keys (`tabKey`): ←/→/Home/End select, Delete closes, Alt+Shift+←/→ reorders;
    /// then the group's selected tab takes the focus. Returns whether it was handled.
    fn document_tab_key(
        &mut self,
        side: Side,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        if self.documents_disabled() || !matches!(key, "left" | "right" | "home" | "end" | "delete")
        {
            return false;
        }
        let tabs = self.documents.groups.group(side).tabs.clone();
        let Some(&id) = tabs.get(index) else {
            return true;
        };
        let modifiers = &event.keystroke.modifiers;
        if modifiers.alt && modifiers.shift && matches!(key, "left" | "right") {
            if let Some(to) = if key == "left" {
                index.checked_sub(1)
            } else {
                Some(index + 1)
            } {
                self.document_reorder(side, id, to, cx);
            }
            return true;
        }
        if key == "delete" {
            self.document_close_occurrence(side, Some(id), cx);
        } else {
            let len = tabs.len();
            let next = match key {
                "home" => 0,
                "end" => len - 1,
                "left" => (index + len - 1) % len,
                _ => (index + 1) % len,
            };
            self.document_focus_group(side, Some(Some(tabs[next])), cx);
        }
        if let Some(selected) = self.documents.groups.group(side).selected
            && let Some(handle) = self.documents.tab_focus.get(&(side, selected))
        {
            window.focus(handle, cx);
        }
        true
    }

    /// The status bar's document items when one is active:
    /// "Ln, Col", the encoding, the actual line endings and the language select.
    pub(crate) fn document_status_items(
        &self,
        m: Metrics,
        t: Theme,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Option<Vec<AnyElement>> {
        let document = self.documents.current()?;
        let position = self
            .documents
            .active_editor()
            .map(|e| e.read(cx).cursor_position())
            .map_or((1, 1), |p| (p.line, p.column));
        let cursor = status::cursor_label(status::CursorPosition {
            line: position.0,
            column: position.1,
        });
        let options: Vec<(SharedString, SharedString)> = DOCUMENT_LANGUAGES
            .iter()
            .map(|l| (l.label().into(), l.label().into()))
            .collect();
        let language: SharedString = document.language().label().into();
        let view = cx.entity().downgrade();
        let item = |id: &'static str, text: String, title: &'static str| {
            titled(
                div().id(id).child(text),
                id,
                Some(SharedString::from(title)),
            )
            .into_any_element()
        };
        Some(vec![
            item("status-cursor", cursor, status::CURSOR_TITLE),
            item(
                "status-encoding",
                status::encoding_label(document.bom).to_owned(),
                status::ENCODING_TITLE,
            ),
            item(
                "status-eol",
                document_eol(&document.draft).label().to_owned(),
                status::EOL_TITLE,
            ),
            titled(
                div().id("status-language-box").mt(m.px(-4.0)).child(
                    geppui::select("status-language", options, language)
                        .label(status::LANGUAGE_LABEL)
                        .metrics(23.0, 11.0, 15.0)
                        .boxed(0.0, t.region, t.region, 3.0)
                        .on_change(move |value, _, cx| {
                            let value = value.to_string();
                            let _ = view.update(cx, |this, cx| {
                                if !locked {
                                    this.document_set_language(&value, cx)
                                }
                            });
                        }),
                ),
                "status-language-box",
                Some(status::LANGUAGE_TITLE.into()),
            )
            .into_any_element(),
        ])
    }

    /// The status bar's document state (`status-document`): its label, its key and its
    /// tooltip (the error, else `nome · estado`).
    pub(crate) fn document_status(&self) -> (DocumentState, String) {
        let active = self.documents.current();
        let state = DocumentState::of(
            self.documents.busy,
            active.and_then(|d| d.code.filter(|_| d.error.is_some())),
            active.is_some(),
            active.is_some_and(|d| d.dirty()),
        );
        let title = active.and_then(|d| d.error.clone()).unwrap_or_else(|| {
            format!(
                "{} · {}",
                active.map_or(status::NO_FILE, |d| d.name.as_str()),
                state.label()
            )
        });
        (state, title)
    }

    /// The trace's view of the documents (names only, never paths): the tabs in opening
    /// order, the session's document, the groups, the find widget of the active view, the
    /// feedback and the status bar.
    pub(crate) fn trace_documents(&self, cx: &gpui::App) -> serde_json::Value {
        let documents = &self.documents;
        let registry = &documents.registry;
        let root = self.explorer.session.root().map(|r| r.id.0);
        let active = documents.current();
        let (state, _) = self.document_status();
        let editor = documents.active_editor().map(|e| e.read(cx));
        let cursor = editor.as_ref().map(|e| e.cursor_position());
        let g = &documents.groups;
        let name =
            |id: &Option<DocumentId>| id.and_then(|id| registry.get(id)).map(|d| d.name.clone());
        serde_json::json!({
            "tabs": registry.documents().iter().map(|d| serde_json::json!([
                d.name,
                d.dirty(),
                registry.scope(d.id, root).map(|s| s.key()),
            ])).collect::<Vec<_>>(),
            "active": active.map(|d| d.name.as_str()),
            "busy": documents.busy,
            "feedback": self.document_feedback(),
            "groups": {
                "split": g.split,
                "active": g.active.index(),
                "sides": [documents.names(&g.sides[0].tabs), documents.names(&g.sides[1].tabs)],
                "selected": [name(&g.sides[0].selected), name(&g.sides[1].selected)],
                "pinned": documents.names(g.pinned()),
                "ratio": g.ratio,
                "readOnly": Side::BOTH.map(|side| g
                    .group(side)
                    .selected
                    .and_then(|id| documents.view(id, side))
                    .map(|e| e.read(cx).read_only())),
            },
            "find": editor.as_ref().map(|e| if e.is_find_open() { "open" } else { "closed" }),
            // Whether the active view can undo (a replacement or reload resets the history).
            "undo": editor.as_ref().map(|e| e.can_undo()),
            "redo": editor.as_ref().map(|e| e.can_redo()),
            // The active draft's length in UTF-16 units (never its text).
            "textLength": active.map(|d| d.draft.encode_utf16().count()),
            "errors": registry.documents().iter().filter_map(|d| d.error.as_ref().map(|e| format!("{} — {e}", d.name))).collect::<Vec<_>>(),
            // The primary selection as UTF-16 offsets in the model (anchor, head).
            "selection": editor.as_ref().map(|e| {
                let (anchor, head) = e.selection_utf16();
                [anchor, head]
            }),
            "editor": editor.as_ref().map(|e| serde_json::json!({
                "selections": e.selections().len(),
                "folded": e.folded_lines(),
                "readOnly": e.read_only(),
                "readOnlyMessage": e.is_read_only_message_shown(),
                "findInputs": e.find_inputs(),
            })),
            // The focused view's scroll offset (left, top) in CSS px, whole pixels.
            "scroll": editor.as_ref().map(|e| {
                let (left, top) = e.scroll_offset();
                [left.round(), top.round()]
            }),
            "status": {
                "state": state.label(),
                "cursor": cursor.map(|p| status::cursor_label(status::CursorPosition { line: p.line, column: p.column })),
                "encoding": active.map(|d| status::encoding_label(d.bom)),
                "eol": active.map(|d| document_eol(&d.draft).label()),
                "language": active.map(|d| d.language().label()),
            },
        })
    }
}

/// `searchBinding`'s decision for the open tab `document` whose saved evidence is `held`:
/// it binds by id and revision only while clean (no pending draft, no uncertain outcome) and
/// while its saved evidence is the scanned file (`witness`).
#[allow(clippy::result_unit_err)]
pub(crate) fn replace_binding(
    document: &registry::Document,
    held: &Evidence,
    witness: &crate::search_fs::Witness,
) -> Result<replace::Binding, ()> {
    let binding = replace::Binding {
        document: document.id.0,
        revision: document.revision,
    };
    if !replace_clean(document, binding) || !crate::replace_fs::matches_witness(held, witness) {
        return Err(());
    }
    Ok(binding)
}

/// A bound tab is still at its revision, clean and without an uncertain outcome.
fn replace_clean(document: &registry::Document, binding: replace::Binding) -> bool {
    document.id.0 == binding.document
        && document.revision == binding.revision
        && !document.dirty()
        && !document.uncertain
}

/// Whether an open tab at an opened file's path may take that file (`select`'s reuse): never
/// by path alone. A search match (`witness`) needs the tab's saved evidence to be the scanned
/// file (same object, stamp, size and digest), otherwise the result is stale; Quick Open
/// (`reuse: 'file-identity'`) needs the same object through the same chain.
fn reuse_tab(
    held: &Evidence,
    opened: &Evidence,
    witness: Option<&crate::search_fs::Witness>,
) -> Result<(), String> {
    let same_object = document_fs::same_file(held.stamp.identity, opened.stamp.identity);
    match witness {
        Some(w) => {
            let scanned = same_object
                && held.stamp == w.stamp
                && held.size == w.size
                && geppio_core::digest::sha256(&held.bytes) == w.digest;
            if scanned {
                Ok(())
            } else {
                Err(geppio_core::search::texts::STALE_RESULT.to_owned())
            }
        }
        None if same_object && held.chain == opened.chain => Ok(()),
        None => Err(DocumentError::Stale.message().to_owned()),
    }
}

/// The byte range of `line:column` and `length` UTF-16 units in an LF model (the range from `line:column` to `column + length`, within the line's maximum column).
fn model_range(
    model: &str,
    line: usize,
    column: usize,
    length: usize,
) -> Option<std::ops::Range<usize>> {
    if line == 0 || column == 0 || length == 0 {
        return None;
    }
    let start = if line == 1 {
        0
    } else {
        model.match_indices('\n').nth(line - 2)?.0 + 1
    };
    let text = &model[start..];
    let text = &text[..text.find('\n').unwrap_or(text.len())];
    if column + length > text.encode_utf16().count() + 1 {
        return None;
    }
    let from = geppio_core::search::text::utf16_to_byte(text, column - 1);
    let to = geppio_core::search::text::utf16_to_byte(text, column - 1 + length);
    Some(start + from..start + to)
}

/// `.file-editor-empty` without a document.
fn empty_state(m: Metrics) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(
            div()
                .max_w(m.px(520.0))
                .p(m.px(24.0))
                .child(
                    div()
                        .id("code-editor-heading")
                        .accessible_role(gpui::Role::Heading)
                        .aria_level(2)
                        .text_size(m.px(20.0))
                        .line_height(m.px((20.0f32 * 1.33).round()))
                        .mb(m.px(12.0))
                        .child(groups::FIRST_DOCUMENT),
                )
                .child(div().mb(m.px(10.0)).child(groups::FIRST_DOCUMENT_HINT)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppui::editor::TextEdit;

    /// An evidence for `bytes` on object `index`, changed at `change`.
    fn evidence(index: u64, change: u64, bytes: &[u8]) -> Evidence {
        Evidence {
            path: r"C:\p\a.txt".to_owned(),
            chain: format!("1:{index}:5/1:2:3"),
            stamp: crate::platform::Stamp {
                identity: crate::platform::Identity {
                    volume_serial: 1,
                    file_index: index,
                    creation_time: 5,
                    links: 1,
                },
                attributes: 0x20,
                change_time: change,
            },
            size: bytes.len() as u64,
            bytes: bytes.to_vec(),
            fingerprint: crate::platform::sha256_hex(bytes),
        }
    }

    #[test]
    fn the_fingerprint_never_decides_evidence_equality() {
        let held = evidence(7, 100, b"valor");
        let refused = Evidence {
            fingerprint: None,
            ..held.clone()
        };
        assert_eq!(held, refused);
        assert_ne!(held, evidence(7, 100, b"outro"));
    }

    #[test]
    fn an_open_tab_takes_a_found_file_only_when_it_is_the_same() {
        let held = evidence(7, 100, b"valor");
        let witness = |e: &Evidence| crate::search_fs::Witness {
            stamp: e.stamp,
            size: e.size,
            digest: geppio_core::digest::sha256(&e.bytes),
        };
        // A search match: the tab's saved evidence is the scanned file.
        assert_eq!(reuse_tab(&held, &held, Some(&witness(&held))), Ok(()));
        // The file changed on disk since the tab read it, or another object took the path.
        let changed = evidence(7, 101, b"VALOR");
        assert_eq!(
            reuse_tab(&held, &changed, Some(&witness(&changed))),
            Err(geppio_core::search::texts::STALE_RESULT.to_owned())
        );
        let other = evidence(8, 100, b"valor");
        assert_eq!(
            reuse_tab(&held, &other, Some(&witness(&other))),
            Err(geppio_core::search::texts::STALE_RESULT.to_owned())
        );
        // Quick Open: the same object through the same chain, whatever its content now.
        assert_eq!(reuse_tab(&held, &changed, None), Ok(()));
        assert_eq!(
            reuse_tab(&held, &other, None),
            Err(DocumentError::Stale.message().to_owned())
        );
    }

    /// The filtered replacement's tab rules: a clean tab whose saved file is the scanned one
    /// binds by id and revision; a pending draft, an uncertain outcome or another saved file
    /// leaves the file out; once the tab adopted a write (a new revision), the old binding is
    /// stale; and replacing the model's text resets its undo history.
    #[test]
    fn replacement_binds_clean_tabs_excludes_drafts_and_resets_undo() {
        use crate::search_fs::Witness;
        let held = evidence(7, 1, b"import { valor }\n");
        let witness = Witness {
            stamp: held.stamp,
            size: held.size,
            digest: geppio_core::digest::sha256(&held.bytes),
        };
        let mut registry = Registry::new();
        let id = registry.open(
            "main.ts".into(),
            "src/main.ts".into(),
            None,
            "import { valor }\n".into(),
            false,
        );
        let binding = replace_binding(registry.get(id).unwrap(), &held, &witness).unwrap();
        assert_eq!(binding.document, id.0);
        assert!(replace_clean(registry.get(id).unwrap(), binding));
        // A pending draft is excluded ("Excluído. …"), and so is a tab whose saved file is
        // not the scanned one.
        assert!(registry.propose(id, "import { valor }x\n"));
        assert!(replace_binding(registry.get(id).unwrap(), &held, &witness).is_err());
        assert!(!replace_clean(registry.get(id).unwrap(), binding));
        assert!(registry.propose(id, "import { valor }\n"));
        assert!(replace_binding(registry.get(id).unwrap(), &held, &witness).is_ok());
        let other = evidence(7, 2, b"import { valor }\n");
        assert!(replace_binding(registry.get(id).unwrap(), &other, &witness).is_err());
        // An uncertain outcome keeps the tab out until a confirmed reload resolves it: a later
        // error (a conflict, a failed reload) or a cleared error does not.
        registry.set_error(id, DocumentError::Unconfirmed, replace::texts::LOST);
        assert!(replace_binding(registry.get(id).unwrap(), &held, &witness).is_err());
        registry.set_error(id, DocumentError::Conflict, "conflito");
        registry.set_error(id, DocumentError::Unavailable, "indisponível");
        registry.clear_error(id);
        assert!(replace_binding(registry.get(id).unwrap(), &held, &witness).is_err());
        assert!(registry.any_uncertain());
        registry.reloaded(id, "import { valor }\n".into(), false);
        assert!(!registry.any_uncertain());
        let binding = replace_binding(registry.get(id).unwrap(), &held, &witness).unwrap();
        // The adopted write: a new revision, the new text as draft and disk. The preview's
        // binding is now stale.
        registry.reloaded(id, "import { quantia }\n".into(), false);
        let document = registry.get(id).unwrap();
        assert!(!document.dirty());
        assert_eq!(document.draft, "import { quantia }\n");
        assert!(!replace_clean(document, binding));
        // The host replaces the model's text (`set_text`): the undo history resets.
        let mut model = geppui::editor::EditorState::new("import { valor }\n");
        model.set_selection(9, 14);
        model.type_text("x");
        assert!(model.can_undo());
        model.set_text("import { quantia }\n");
        assert!(!model.can_undo() && !model.can_redo());
    }

    #[test]
    fn match_ranges_follow_editor_columns() {
        let model = "import { valor }

export function main() {
  return valor * 2
}
";
        assert_eq!(model_range(model, 4, 10, 5), Some(52..57));
        assert_eq!(&model[52..57], "valor");
        assert_eq!(model_range(model, 1, 10, 5), Some(9..14));
        // Past the line's end, a missing line or empty values select nothing.
        assert_eq!(model_range(model, 1, 14, 5), None);
        assert_eq!(model_range(model, 9, 1, 1), None);
        assert_eq!(model_range(model, 1, 0, 1), None);
        // UTF-16 columns.
        assert_eq!(model_range("😀é valor", 1, 5, 5), Some(7..12));
    }

    #[test]
    fn picked_paths_are_plain_drive_paths() {
        assert_eq!(
            picked_path(std::path::Path::new(r"\\?\C:\a\b.txt")),
            Some(r"C:\a\b.txt".to_owned())
        );
        assert_eq!(picked_path(std::path::Path::new(r"\\server\share\a")), None);
    }

    fn edit(start: usize, end: usize, text: &str, removed_utf16: usize) -> TextEdit {
        TextEdit {
            range: start..end,
            text: text.to_owned(),
            removed_utf16,
        }
    }

    fn change(kind: ChangeKind, version: u64, edits: Vec<TextEdit>) -> EditorChange {
        EditorChange {
            kind,
            edits,
            version,
            alternative_version: version,
        }
    }

    /// The draft equals the editor's model mapped to the document's endings.
    fn assert_follows(candidate: &Candidate, model: &str) {
        assert_eq!(editor_text(&candidate.text), model);
    }

    #[test]
    fn multi_cursor_typing_keeps_every_ending() {
        let disk = "a\r\nb\r\nc";
        let mut ledger = EndingsLedger::new(1, disk);
        // Three carets at the line ends type "x": one change, edits in descending order.
        let typed = change(
            ChangeKind::Edit,
            2,
            vec![edit(5, 5, "x", 0), edit(3, 3, "x", 0), edit(1, 1, "x", 0)],
        );
        let model = "ax\nbx\ncx";
        let next = draft_candidate(&ledger, disk, disk, &typed, model).unwrap();
        assert_eq!(next.text, "ax\r\nbx\r\ncx");
        assert!(!next.known);
        assert_follows(&next, model);
        ledger.record(2, &next.text);
        // Their undo is one change with as many edits, back to a known version.
        let undo = change(
            ChangeKind::Undo,
            1,
            vec![edit(7, 8, "", 1), edit(4, 5, "", 1), edit(1, 2, "", 1)],
        );
        let back = draft_candidate(&ledger, &next.text, disk, &undo, "a\nb\nc").unwrap();
        assert_eq!(back.text, disk);
        assert!(back.known);
        // Redo returns to the typed version's exact endings.
        let redo = change(
            ChangeKind::Redo,
            2,
            vec![edit(5, 5, "x", 0), edit(3, 3, "x", 0), edit(1, 1, "x", 0)],
        );
        let again = draft_candidate(&ledger, &back.text, disk, &redo, model).unwrap();
        assert_eq!(again.text, "ax\r\nbx\r\ncx");
        assert!(again.known);
    }

    #[test]
    fn replace_all_inserts_breaks_with_the_drafts_first_ending() {
        let disk = "ab\r\ncd\nab";
        let ledger = EndingsLedger::new(1, disk);
        // "ab" → "x\ny" everywhere: model offsets 6..8 and 0..2, descending.
        let replaced = change(
            ChangeKind::Edit,
            2,
            vec![edit(6, 8, "x\ny", 2), edit(0, 2, "x\ny", 2)],
        );
        let model = "x\ny\ncd\nx\ny";
        let next = draft_candidate(&ledger, disk, disk, &replaced, model).unwrap();
        assert_eq!(next.text, "x\r\ny\r\ncd\nx\r\ny");
        assert_follows(&next, model);
    }

    #[test]
    fn simultaneous_edits_read_the_text_before_the_change() {
        // The higher edit removes the draft's only CRLF; the lower one inserts a break. As in
        // `applyDocumentChanges`, the inserted break takes the first ending of the text
        // before the change (CRLF), not of the text the first edit left.
        let disk = "ab\r\ncd\nef";
        let ledger = EndingsLedger::new(1, disk);
        let both = change(
            ChangeKind::Edit,
            2,
            vec![edit(2, 3, "", 1), edit(0, 0, "\n", 0)],
        );
        let model = "\nabcd\nef";
        let next = draft_candidate(&ledger, disk, disk, &both, model).unwrap();
        assert_eq!(next.text, "\r\nabcd\nef");
        assert_follows(&next, model);
        // Overlapping edits are refused (the model would not be the draft's).
        let overlapping = change(
            ChangeKind::Edit,
            3,
            vec![edit(1, 3, "", 2), edit(0, 2, "", 2)],
        );
        assert!(draft_candidate(&ledger, disk, disk, &overlapping, "x").is_err());
    }
}
