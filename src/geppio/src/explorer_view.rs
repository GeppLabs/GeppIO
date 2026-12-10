//! The Explorer and its folder and project flows:
//! one navigation session shared by
//! GeppIO Code's Explorer activity and the `host:file-explorer` widget.
//!
//! - Every operation that may touch the disk (opening a folder, expanding a folder that has
//!   no listing yet, refreshing, closing the folder, a write, and every remembered-project
//!   operation) runs off the UI thread through [`explorer_fs::run`]. The grant and the
//!   remembered project travel with the operation, so exactly one is in flight; while it
//!   runs the Explorer is busy and ignores other requests. A
//!   finished operation is applied only when its ticket is still current.
//! - Collapsing and expanding an already listed folder touch memory only and apply at once.
//! - Writes come from the name form ("Criar arquivo", "Criar pasta", "Renomear arquivo").
//! - The tree is drawn and driven by [`crate::explorer_tree`]: a file row's press, Enter or
//!   Space opens the file in the editor through the grant ([`Op::OpenFile`],
//!   [`crate::document_view`]).
//! - The remembered project is read once at startup (status only), written when a folder
//!   opens or closes, while documents change (coalesced, [`crate::workspace_view`]) and when
//!   the window closes, and restored only after the native consent.
use std::path::PathBuf;

use geppio_core::explorer::tree;
use geppio_core::explorer::write::{self, Mutation};
use geppio_core::explorer::{DirectoryStore, ExplorerError, ExplorerSession, NodeId, NodeKind};
use geppio_core::git;
use geppio_core::workspace::{self, Project, WorkspaceStatus};
use geppui::{
    Accessible, DialogButtonKind, Metrics, TextField, Theme, button, css_weight, dialog,
    dialog_button, icon_button, titled,
};
use gpui::{
    AnyElement, AnyWindowHandle, AppContext, Context, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, ScrollHandle, SharedString, Styled, Window, div,
    prelude::FluentBuilder, px,
};

use crate::explorer_fs::{self, Held, MemoryBridge, Offer, Op, Outcome};
use crate::explorer_tree::ExplorerTree;
use crate::git_view::DiskChange;
use crate::i18n::{Msg, TextArg};
pub(crate) use crate::workspace_view::RememberState;
use crate::{document_text::DialogOwner, panels::Menu, workbench::Workbench, workspace_fs::Memory};

/// The longest a window close waits for an operation or the project save.
const CLOSE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// The name form: what it writes, where, and the focus to give back
/// when it closes (a modal dialog returns focus to the control that opened it).
pub struct NameForm {
    pub operation: Mutation,
    pub root: NodeId,
    pub node: NodeId,
    /// The folder that lists the node (a rename's folder).
    pub parent: Option<NodeId>,
    /// The node's name (a rename starts from it and may not only change its case).
    pub original: String,
    /// The root-relative path the location line shows (the root's label for the root).
    pub path: TextArg,
    /// The write is running: the form stays, inert, until it ends.
    pub submitting: bool,
    return_focus: Option<FocusHandle>,
}

/// The window close while a project is open: it waits for the operation in flight, then for
/// the project to be remembered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Closing {
    #[default]
    Open,
    /// Asked while another operation held the grant.
    Waiting,
    /// Remembering the project.
    Saving,
    /// The "Sessão local" warning is showing; the window closes when it is answered.
    Warning,
    /// The window may close.
    Done,
}

/// What to do when an operation ends, beyond applying it.
#[derive(Clone, Copy, Debug)]
enum After {
    Nothing,
    /// From the project popover: a new root closes it and shows the Explorer in GeppIO Code
    /// (`WorkspaceControls` `done`).
    Done,
    /// The restore check passed: ask for consent, owned by this window.
    Consent(DialogOwner),
    /// The restoration read the remembered files: ask about the changed ones.
    Restoring,
    /// The restoration committed: the files open.
    Restored,
    /// The write ended: close the name form.
    Form,
    /// The project was remembered for the window close.
    Close,
    /// A file was read for the editor.
    Open,
}

/// The Explorer's session state for this window.
pub struct ExplorerUi {
    /// The shared navigation state (root, listings, expansion, errors); it changes through
    /// [`ExplorerUi::update`] alone, so the tree always follows it.
    session: ExplorerSession,
    /// The navigation grant and the remembered project; away while an operation holds them.
    held: Option<Held>,
    /// An operation (or the folder picker, or the restore consent) is running.
    pub busy: bool,
    /// The current operation's ticket: a result with another ticket is dropped.
    ticket: u64,
    /// Whether the open root holds a `.git` entry (`None` without a root or before a look).
    pub has_git: Option<bool>,
    /// The tree, its focus and scroll, shared by the activity and the widget (one shows at a
    /// time); the session's rows as the tree reads them.
    pub tree: ExplorerTree,
    pub git_scroll: ScrollHandle,
    /// Where "Atualizar" sits after the Git message, measured on the last frame: its x and
    /// its line when it fits after the message's last line (inline flow), `None` otherwise.
    pub git_inline: std::rc::Rc<std::cell::Cell<Option<(f32, usize)>>>,
    /// Folders a project may not contain (the app profile).
    protected: Vec<PathBuf>,
    /// The project popover's status (`WorkspaceStatus`); `None` until the first read.
    pub workspace: Option<WorkspaceStatus>,
    /// The open name form.
    pub form: Option<NameForm>,
    /// Its name field ("Nome do arquivo", "Nome da pasta", "Novo nome").
    pub form_field: Entity<TextField>,
    /// The window close's progress, and the window it closes.
    pub closing: Closing,
    window: Option<AnyWindowHandle>,
    /// A close deadline is armed.
    deadline: bool,
    /// The restore consent (or a changed file's question) is showing.
    pub(crate) consent_open: bool,
    /// A restoration runs, from its check to its commit: the documents stay locked.
    pub restoring: bool,
    /// The window that owns the restoration's dialogs.
    pub(crate) restore_owner: DialogOwner,
    /// The coalesced remember while documents change.
    pub(crate) remember: RememberState,
    /// The window close's retirement of the draft copies could not be confirmed: the
    /// "Sessão local" warning shows before the window goes.
    pub(crate) profile_warning: bool,
    /// The standalone document the next project close leaves out of the memory (`exclude`).
    exclude: Option<geppio_core::document::registry::DocumentId>,
    /// Advances when an Explorer operation starts: a coalesced remember captured before it
    /// is dropped instead of overwriting the operation's record.
    pub(crate) epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl ExplorerUi {
    pub fn new(
        protected: Vec<PathBuf>,
        (profile, writer): crate::writes::Folder,
        cx: &mut Context<Workbench>,
    ) -> Self {
        let form_field = cx.new(|cx| TextField::new("explorer-form-name", cx).font(13.0, 18.0));
        cx.subscribe(&form_field, |this, _, event, cx| match event {
            geppui::TextFieldEvent::Submitted => this.explorer_form_submit(cx),
            geppui::TextFieldEvent::Changed => cx.notify(),
        })
        .detach();
        Self {
            session: ExplorerSession::new(),
            held: Some(Held {
                store: DirectoryStore::new(),
                memory: std::sync::Arc::new(std::sync::Mutex::new(Memory::new(profile, writer))),
            }),
            busy: false,
            ticket: 0,
            has_git: None,
            tree: ExplorerTree::new(),
            git_scroll: ScrollHandle::new(),
            git_inline: std::rc::Rc::default(),
            protected,
            workspace: None,
            form: None,
            form_field,
            closing: Closing::Open,
            window: None,
            deadline: false,
            consent_open: false,
            restoring: false,
            restore_owner: None,
            remember: RememberState::default(),
            profile_warning: false,
            exclude: None,
            epoch: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    /// The shared navigation state.
    pub(crate) fn session(&self) -> &ExplorerSession {
        &self.session
    }

    /// The one way the session changes: `f` changes it, then the tree follows, showing
    /// `touched` (a folder the tree just folded or unfolded) as the session holds it. A focus
    /// `f` set (a new root, a write) takes the tree's cursor and is spent.
    pub(crate) fn update<R>(
        &mut self,
        touched: Option<NodeId>,
        f: impl FnOnce(&mut ExplorerSession) -> R,
    ) -> R {
        let out = f(&mut self.session);
        let focus = self.session.focus();
        self.session.set_focus(None);
        self.tree.sync(&self.session, focus, touched);
        out
    }

    /// The navigation grant and the memory, while no operation holds them.
    pub(crate) fn held(&self) -> Option<&Held> {
        self.held.as_ref()
    }

    /// The open folder's name (never a path).
    /// The selected root's native folder, while no operation holds the grant.
    pub fn root_folder(&self) -> Option<String> {
        self.held
            .as_ref()
            .and_then(|held| held.store.descriptor())
            .map(|(path, _)| path.to_owned())
    }

    /// The selected root's native folder and frozen identity chain, while no operation
    /// holds the grant (the Git operations revalidate both).
    pub fn root_descriptor(&self) -> Option<(String, String)> {
        self.held
            .as_ref()
            .and_then(|held| held.store.descriptor())
            .map(|(path, chain)| (path.to_owned(), chain.to_owned()))
    }

    pub fn root_name(&self) -> Option<SharedString> {
        let tr = crate::i18n::current();
        self.session.root().map(|root| tr.arg(&root.label()))
    }

    /// What the terminal's start, search, Quick Open and the reports revalidate
    /// (`startupDirectory`): `None` while an operation holds the grant; otherwise the open
    /// root, if any, as its id and a copy of the grant that carries the root only, with the
    /// grant's generation, to revalidate the folder off the UI thread.
    pub fn terminal_grant(&self) -> Option<Option<(NodeId, geppio_core::explorer::RootGrant)>> {
        let held = self.held.as_ref()?;
        Some(
            self.session
                .root()
                .map(|root| (root.id, held.store.root_grant())),
        )
    }
}

impl Workbench {
    /// Whether the Explorer is disabled: busy (one flag with the documents' operations), or Edit
    /// (`session.locked`); also while the window is closing.
    pub(crate) fn explorer_disabled(&self) -> bool {
        self.explorer.busy
            || self.documents.busy
            || self.editing()
            || self.explorer.closing != Closing::Open
            // "Preparar"/"Despreparar" holds the disk while the index is written.
            || self.git.index_writing()
    }

    /// The name the project chip shows: the open folder, else the layout name.
    pub(crate) fn shown_project_name(&self) -> SharedString {
        self.explorer
            .root_name()
            .unwrap_or_else(|| self.project_name())
    }

    /// The startup read of the remembered project: status only, no automatic open. It does
    /// not show the Explorer busy.
    pub(crate) fn explorer_load(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.explorer.window = Some(window.window_handle());
        self.explorer_start(Op::Load, After::Nothing, cx);
        // The remembered documents' periodic check starts with the window.
        self.workspace_schedule_remember(cx);
    }

    /// "Abrir pasta" in the Explorer (`session.select`).
    pub(crate) fn open_project_folder(&mut self, cx: &mut Context<Self>) {
        self.select_project_folder(false, cx);
    }

    /// The folder picker, then the inspection off the UI thread. From the project popover
    /// ("Abrir projeto", "Trocar projeto"), a new root closes the popover and shows the
    /// Explorer in GeppIO Code (`WorkspaceControls.open` → `done`). Cancel keeps the folder.
    pub(crate) fn select_project_folder(&mut self, from_popover: bool, cx: &mut Context<Self>) {
        if self.explorer_disabled() || self.explorer.held.is_none() {
            return;
        }
        self.explorer.busy = true;
        let picked = crate::automation::pick_folder(self.automation.project.clone(), cx);
        cx.spawn(async move |this, cx| {
            let pick = picked.await;
            let _ = this.update(cx, |this, cx| match pick {
                // The picker is modal for the window only: Edit may have started meanwhile,
                // or the window may be closing; the pick is dropped (nothing opens or is
                // remembered) and a pending close goes on.
                Some(_) if this.editing() || this.explorer.closing != Closing::Open => {
                    this.explorer.busy = false;
                    this.explorer_resume_close(cx);
                    cx.notify();
                }
                Some(path) => {
                    // A path the Explorer cannot express as text is refused like its names.
                    let path = path
                        .to_str()
                        .map(str::to_owned)
                        .ok_or(ExplorerError::Unsupported);
                    let after = if from_popover {
                        After::Done
                    } else {
                        After::Nothing
                    };
                    this.explorer_start(Op::Select(path), after, cx);
                }
                None => {
                    this.explorer.busy = false;
                    if let Some(mut held) = this.explorer.held.take() {
                        // A canceled picker only clears the message.
                        let bridge = &mut MemoryBridge(&mut held.store);
                        this.explorer.update(None, |s| s.select(bridge));
                        this.explorer.held = Some(held);
                    }
                    this.explorer_resume_close(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Hands the grant, the memory and a copy of the session to a background operation.
    fn explorer_start(&mut self, op: Op, after: After, cx: &mut Context<Self>) {
        let Some(held) = self.explorer.held.take() else {
            // Only a running operation holds the grant; never stay busy without one.
            self.explorer.busy = false;
            cx.notify();
            return;
        };
        let session = self.explorer.session.clone();
        self.explorer_run(op, after, session, held, cx);
    }

    /// [`Self::explorer_start`] with an explicit session and grant (a restoration's commit
    /// runs on the session its reads left, which the Explorer does not show yet).
    fn explorer_run(
        &mut self,
        op: Op,
        after: After,
        session: geppio_core::explorer::ExplorerSession,
        held: Held,
        cx: &mut Context<Self>,
    ) {
        self.explorer
            .epoch
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // The startup read is silent; every other operation shows the Explorer busy.
        if !matches!(op, Op::Load) {
            self.explorer.busy = true;
        }
        self.explorer.ticket += 1;
        let ticket = self.explorer.ticket;
        let before = self.explorer.session.root().map(|root| root.id);
        // What the operation may change on disk for the Git status (`diskVersion`).
        let disk = match op {
            Op::Refresh => Some(DiskChange::Saved),
            Op::Mutate { .. } => Some(DiskChange::Written),
            _ => None,
        };
        let protected = self.explorer.protected.clone();
        // The window's documents as they are now: what the project remembers (a standalone
        // file the project closes for is left out, `workspace.close(…, standalone)`).
        let mut open = self.workspace_open_tabs(cx);
        if let Some(index) = self
            .explorer
            .exclude
            .take()
            .and_then(|id| self.documents.registry.index_of(id))
            && let Some(tab) = open.tabs.get_mut(index)
        {
            *tab = None;
        }
        let task = cx
            .background_executor()
            .spawn(async move { explorer_fs::run(op, session, held, &protected, &open) });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                this.explorer_finish(ticket, outcome, (after, disk), before, cx)
            });
        })
        .detach();
        cx.notify();
    }

    /// Applies a finished operation if it is still current. Only the operations that set
    /// the focus (a new root, a write) move the tree's cursor; the others keep it.
    fn explorer_finish(
        &mut self,
        ticket: u64,
        outcome: Outcome,
        (after, disk): (After, Option<DiskChange>),
        before: Option<NodeId>,
        cx: &mut Context<Self>,
    ) {
        let Outcome {
            session: next,
            mut held,
            status,
            persisted,
            restoring,
            restored,
            git,
            offer,
            opened,
            renamed,
        } = outcome;
        // A confirmed rename of an open document's file happened on disk: the document
        // follows it even when this operation was superseded.
        if let Some((from, result)) = renamed {
            self.document_renamed(&from, result, cx);
        }
        if matches!(after, After::Open) && (ticket != self.explorer.ticket || opened.is_none()) {
            // The document side waited for this open: it ends without a document.
            self.documents.busy = false;
            self.document_sync_editing(cx);
        }
        if ticket != self.explorer.ticket {
            // A superseded operation: its grant comes back revoked with an empty session, so
            // the Explorer is never left busy without a grant nor shows a root it lost.
            if self.explorer.held.is_none() {
                held.store.revoke();
                self.explorer.workspace = Some(status);
                self.explorer.held = Some(held);
                self.explorer
                    .update(None, |s| s.replace_with(ExplorerSession::new()));
                self.explorer.has_git = None;
                self.explorer.busy = false;
                self.explorer.form = None;
            }
            if matches!(
                after,
                After::Consent(_) | After::Restoring | After::Restored
            ) {
                self.workspace_restore_ended(cx);
            }
            self.git_sync(None, cx);
            self.search_sync(false, cx);
            self.quick_open_sync(false, cx);
            self.tools_sync(cx);
            cx.notify();
            return;
        }
        // The restoration read the remembered files: the Explorer stays busy and does not
        // show the new root while the changed files are decided.
        if matches!(after, After::Restoring)
            && let Some(restoring) = restoring
        {
            self.explorer.workspace = Some(status);
            self.workspace_decide(next, held, restoring, cx);
            return;
        }
        let root = next.root().map(|root| root.id);
        let changed = root.is_some() && root != before;
        // A write that was not refused changed the tree (`mutationVersion`).
        let mutated = matches!(disk, Some(DiskChange::Written))
            && next.disk_version() != self.explorer.session.disk_version();
        // The tree follows; a new root starts a new tree, scrolled to the top.
        self.explorer.update(None, |s| s.replace_with(next));
        self.explorer.workspace = Some(status);
        self.explorer.held = Some(held);
        self.explorer.busy = false;
        if root.is_none() {
            self.explorer.has_git = None;
        } else if let Some(git) = git {
            self.explorer.has_git = Some(git);
        }
        // The form belongs to the root it was opened for.
        if self
            .explorer
            .form
            .as_ref()
            .is_some_and(|f| Some(f.root) != root)
        {
            self.explorer.form = None;
        }
        if changed && matches!(after, After::Done | After::Restored) {
            if self.menu == Some(Menu::Project) {
                self.set_menu(None, None, None, cx);
            }
            self.browse_project(cx);
        }
        match after {
            After::Consent(owner) => match offer {
                Some(offer) => self.explorer_consent(offer, owner, cx),
                None => self.workspace_restore_ended(cx),
            },
            // The reads were refused (the root changed): nothing opens.
            After::Restoring => self.workspace_restore_ended(cx),
            After::Restored => {
                if let Some(restored) = restored {
                    self.workspace_adopt(restored, cx);
                }
                self.workspace_restore_ended(cx);
            }
            After::Form => {
                self.explorer_form_end(cx);
                // `mutate`: a created file opens in the editor, unless the editor is busy.
                if let Some((node, result)) = opened {
                    if self.documents_disabled() {
                        self.explorer.update(None, |s| s.open_failed(None));
                    } else if !self.document_explorer_opened(node, result, cx) {
                        let reason = self.documents.notice.clone();
                        let reason = reason.unwrap_or_else(|| Msg::ExplorerCheckTree.into());
                        self.explorer.update(None, |s| s.open_failed(Some(reason)));
                    }
                }
            }
            After::Close => {
                if self.explorer_close_finish(persisted.unwrap_or(false), cx) {
                    self.explorer_close_window(cx);
                }
            }
            After::Open => {
                if let Some((node, result)) = opened {
                    self.document_explorer_opened(node, result, cx);
                }
            }
            After::Nothing | After::Done => {}
        }
        self.explorer_resume_close(cx);
        // A finished write unlocks the editors.
        self.document_sync_editing(cx);
        // A new root, a refresh or a write: the Git status follows.
        self.git_sync(disk, cx);
        // A new root or a write revokes the search results and closes Quick Open.
        self.search_sync(mutated, cx);
        self.quick_open_sync(mutated, cx);
        // A new or restored root reads its reports once; a read that waited goes ahead.
        self.tools_sync(cx);
        cx.notify();
    }

    /// A folder row's toggle (`session.toggle`): collapsing and expanding a listed folder
    /// apply at once; a folder without a listing is listed in the background; nothing while
    /// the Explorer is busy. The tree then shows `id` as the session holds it.
    pub(crate) fn explorer_toggle(&mut self, id: NodeId, kind: NodeKind, cx: &mut Context<Self>) {
        let session = &self.explorer.session;
        let memory = session.is_expanded(id) || !session.needs_listing(id);
        let held = self.explorer.held.take();
        match held {
            Some(mut held) if !self.explorer_disabled() && memory => {
                let (ui, bridge) = (&mut self.explorer, &mut MemoryBridge(&mut held.store));
                ui.update(Some(id), |s| s.toggle(id, kind, bridge));
                ui.held = Some(held);
            }
            held => {
                self.explorer.held = held;
                if !self.explorer_disabled() && kind == NodeKind::Directory {
                    self.explorer_start(Op::Toggle(id, kind), After::Nothing, cx);
                }
                self.explorer.update(Some(id), |_| ());
            }
        }
        cx.notify();
    }

    /// "Atualizar árvore" and "Tentar novamente" (`session.refresh`).
    pub(crate) fn explorer_refresh(&mut self, cx: &mut Context<Self>) {
        if self.explorer_disabled() || self.explorer.session.root().is_none() {
            return;
        }
        self.explorer_start(Op::Refresh, After::Nothing, cx);
    }

    /// "Fechar pasta" and "Fechar projeto" (`session.release` → `WorkspaceOwner.close`): the
    /// project is remembered, then the grant drops; the popover's status line shows
    /// "Projeto fechado…".
    pub(crate) fn release_project(&mut self, cx: &mut Context<Self>) {
        self.release_project_excluding(None, cx);
    }

    /// [`Self::release_project`] for "Abrir arquivo avulso": the standalone document
    /// `exclude` is not remembered with the project.
    pub(crate) fn release_project_excluding(
        &mut self,
        exclude: Option<geppio_core::document::registry::DocumentId>,
        cx: &mut Context<Self>,
    ) {
        if self.explorer_disabled() || self.explorer.session.root().is_none() {
            return;
        }
        self.explorer.exclude = exclude;
        // Releasing revokes the grant: the running Git query stops at once (`guard()`).
        self.git.cancel();
        self.explorer_start(Op::Release, After::Nothing, cx);
    }

    /// "Lembrar projeto e abas salvas" (`configure`).
    pub(crate) fn workspace_configure(&mut self, remember: bool, cx: &mut Context<Self>) {
        if self.explorer_disabled() || self.explorer.workspace.is_none() {
            return;
        }
        self.explorer_start(Op::Configure(remember), After::Nothing, cx);
    }

    /// "Esquecer recuperação local" (`forget`).
    pub(crate) fn workspace_forget(&mut self, cx: &mut Context<Self>) {
        if self.explorer_disabled() {
            return;
        }
        self.explorer_start(Op::Forget, After::Nothing, cx);
    }

    /// "Restaurar projeto anterior" (`restore`): the remembered root is checked before the
    /// consent; the consent is owned by this window, captured now while it is active. The
    /// documents stay locked until the restoration ends.
    pub(crate) fn workspace_restore(&mut self, cx: &mut Context<Self>) {
        if self.explorer_disabled()
            || self.documents_disabled()
            || self.explorer.session.root().is_some()
        {
            return;
        }
        let owner = geppio_platform::active_window();
        self.explorer.restoring = true;
        self.explorer.restore_owner = owner;
        self.document_sync_editing(cx);
        self.explorer_start(Op::RestoreCheck, After::Consent(owner), cx);
    }

    /// The native consent ("Restaurar projeto", Cancel by default) on a thread of its own;
    /// the Explorer stays busy until it answers. "Restaurar" checks and selects the folder
    /// again; anything else changes nothing.
    fn explorer_consent(&mut self, offer: Offer, owner: DialogOwner, cx: &mut Context<Self>) {
        self.explorer.busy = true;
        self.explorer.consent_open = true;
        let Offer {
            name,
            path,
            unsaved,
            project,
        } = offer;
        // The dialog's texts in the current language, rendered before its thread starts.
        let tr = crate::i18n::tr(cx);
        let title = tr.t(workspace::RESTORE_TITLE);
        let question = tr.text(&workspace::restore_question(&name));
        let detail = tr.text(&workspace::restore_detail(&path, unsaved));
        let yes = tr.t(workspace::RESTORE_CONFIRM);
        let no = tr.t(workspace::RESTORE_CANCEL);
        let (sender, receiver) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("geppio-restore-consent".into())
            .spawn(move || {
                let answer = geppio_platform::confirm(owner, &title, &question, &detail, &yes, &no);
                let _ = sender.send(answer);
            });
        if spawned.is_err() {
            self.explorer.busy = false;
            self.explorer.consent_open = false;
            self.workspace_restore_ended(cx);
            return;
        }
        let answer = cx
            .background_executor()
            .spawn(async move { receiver.recv().unwrap_or(false) });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| this.explorer_consented(answer, project, cx));
        })
        .detach();
    }

    fn explorer_consented(&mut self, answer: bool, project: Project, cx: &mut Context<Self>) {
        self.explorer.consent_open = false;
        if answer && self.explorer.closing == Closing::Open && !self.editing() {
            self.explorer_start(Op::RestoreCommit(project), After::Restoring, cx);
        } else {
            self.explorer.busy = false;
            self.workspace_restore_ended(cx);
            self.explorer_resume_close(cx);
        }
        cx.notify();
    }

    /// A restoration after the changed files' decisions: commit (`Some`) on the session its
    /// reads left, or cancel (`None`: "Cancelar restauração", an expired restoration), which
    /// revokes the new grant and keeps the remembered history.
    pub(crate) fn explorer_restore_decided(
        &mut self,
        session: geppio_core::explorer::ExplorerSession,
        mut held: Held,
        kept: Option<explorer_fs::Restoring>,
        cx: &mut Context<Self>,
    ) {
        self.explorer.consent_open = false;
        match kept {
            Some(kept) if self.explorer.closing == Closing::Open && !self.editing() => {
                self.explorer_run(
                    Op::RestoreFinish(Box::new(kept)),
                    After::Restored,
                    session,
                    held,
                    cx,
                );
            }
            _ => {
                let ui = &mut self.explorer;
                ui.update(None, |s| explorer_fs::cancel_restoration(&mut held, s));
                self.explorer.held = Some(held);
                self.explorer.busy = false;
                self.workspace_restore_ended(cx);
                self.explorer_resume_close(cx);
            }
        }
        cx.notify();
    }

    /// Opens the file `id` in the editor through the grant (`session.open`).
    pub(crate) fn explorer_open_file(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if self.explorer.held.is_none() {
            // No grant to read through: the document side stops waiting.
            self.documents.busy = false;
            self.document_sync_editing(cx);
            cx.notify();
            return;
        }
        self.explorer_start(Op::OpenFile(id), After::Open, cx);
    }

    // ---- writes ---------------------------------------------------------------------------

    /// `prompt`: opens the name form for the row `id` (the focused row when `None`). A
    /// rename needs a file (and an idle Explorer), a creation a folder.
    pub(crate) fn explorer_prompt(
        &mut self,
        operation: Mutation,
        id: Option<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disabled = self.explorer_disabled();
        let session = &self.explorer.session;
        let Some(root) = session.root().cloned() else {
            return;
        };
        let id = id.or_else(|| self.explorer.tree.focused(session));
        let Some(node) = id.and_then(|id| session.node(id)) else {
            return;
        };
        let allowed = if operation.renames() {
            write::rename_reason(disabled, Some(node.kind)).is_none()
        } else {
            !disabled && node.kind == NodeKind::Directory
        };
        if !allowed || self.explorer.form.is_some() {
            return;
        }
        let form = NameForm {
            operation,
            root: root.id,
            node: node.id,
            parent: session.parent(node.id),
            original: node.name.clone(),
            path: match session.path(node.id) {
                Some(path) if !path.is_empty() => path.into(),
                _ => root.label(),
            },
            submitting: false,
            return_focus: window.focused(cx),
        };
        let initial = if operation.renames() {
            form.original.clone()
        } else {
            String::new()
        };
        self.explorer
            .form_field
            .update(cx, |field, cx| field.set_text(&initial, cx));
        self.explorer.form = Some(form);
        self.pending_text_focus = Some(self.explorer.form_field.clone());
        cx.notify();
    }

    /// Whether the form's name may be submitted (`validName`).
    fn explorer_form_valid(&self, cx: &gpui::App) -> bool {
        self.explorer.form.as_ref().is_some_and(|form| {
            let name = self.explorer.form_field.read(cx).text();
            write::form_valid(form.operation, &form.original, name)
        })
    }

    /// Submit (button or Enter): a valid name runs the write; the form stays, inert, until
    /// the write ends.
    pub(crate) fn explorer_form_submit(&mut self, cx: &mut Context<Self>) {
        // Without the grant at hand (the startup read) nothing starts: never leave the form
        // stuck in its running state.
        if !self.explorer_form_valid(cx) || self.explorer_disabled() || self.explorer.held.is_none()
        {
            return;
        }
        let name = self.explorer.form_field.read(cx).text().to_owned();
        let bound = self.document_bound_paths();
        let Some(form) = self.explorer.form.as_mut() else {
            return;
        };
        if form.submitting {
            return;
        }
        form.submitting = true;
        let op = Op::Mutate {
            operation: form.operation,
            node: form.node,
            parent: form.parent,
            name,
            bound,
        };
        // The editors stay read-only until the write ends.
        self.document_sync_editing(cx);
        self.explorer_start(op, After::Form, cx);
    }

    /// Cancel, the close button, Escape or a press outside: the form closes unless a write
    /// is running.
    pub(crate) fn explorer_form_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.explorer.form.as_ref().is_some_and(|f| f.submitting) {
            return;
        }
        if let Some(form) = self.explorer.form.take()
            && let Some(focus) = form.return_focus
        {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// The write ended: the form closes and gives the focus back.
    fn explorer_form_end(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.explorer.form.take() else {
            return;
        };
        if let (Some(focus), Some(window)) = (form.return_focus, self.explorer.window) {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
            });
        }
    }

    // ---- window close ---------------------------------------------------------------------

    /// The window is closing (caption button, Alt+F4, Ctrl+W). With a project open and the
    /// preference on, the project is remembered first (off the UI thread) and the window
    /// closes when that ends, whatever the outcome. The documents' decisions run before this
    /// ([`Workbench::close_requested`]).
    /// Returns whether the window may close now.
    pub(crate) fn explorer_close_requested(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.explorer.window = Some(window.window_handle());
        self.explorer_close_flow(cx)
    }

    /// The window a close was asked for (the documents' decisions run first).
    pub(crate) fn explorer_remember_window(&mut self, window: &Window) {
        self.explorer.window = Some(window.window_handle());
    }

    /// The close goes on after the documents' decisions; whether the window may close now.
    pub(crate) fn explorer_close_resume(&mut self, cx: &mut Context<Self>) -> bool {
        self.explorer_close_flow(cx)
    }

    /// Closes the window the close was asked for.
    pub(crate) fn explorer_close_now(&mut self, cx: &mut Context<Self>) {
        self.explorer_close_window(cx);
    }

    fn explorer_close_flow(&mut self, cx: &mut Context<Self>) -> bool {
        match self.explorer.closing {
            Closing::Done => return true,
            Closing::Saving | Closing::Warning => return false,
            Closing::Open | Closing::Waiting => {}
        }
        // A started index write finishes before the window goes (bounded): a cut-off
        // `apply` could leave `index.lock` in the user's repository.
        if self.git.index_writing() {
            self.explorer.closing = Closing::Waiting;
            self.explorer_close_deadline(cx);
            return false;
        }
        // The operation in flight holds the grant: ask again when it ends.
        if self.explorer.held.is_none() || self.explorer.busy {
            self.explorer.closing = Closing::Waiting;
            self.explorer_close_deadline(cx);
            return false;
        }
        if !self.close_save_needed() {
            return self.explorer_close_finish(true, cx);
        }
        self.explorer.closing = Closing::Saving;
        self.explorer.form = None;
        self.explorer_start(Op::Persist, After::Close, cx);
        self.explorer_close_deadline(cx);
        false
    }

    /// A close never waits forever: after [`CLOSE_DEADLINE`] the window closes even if the
    /// operation or the save has not ended (the memory is then simply not updated), unless
    /// the restore consent is still open (its answer resumes the close).
    fn explorer_close_deadline(&mut self, cx: &mut Context<Self>) {
        if self.explorer.deadline {
            return;
        }
        self.explorer.deadline = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CLOSE_DEADLINE).await;
            let _ = this.update(cx, |this, cx| {
                this.explorer.deadline = false;
                let pending = matches!(this.explorer.closing, Closing::Waiting | Closing::Saving);
                if !pending {
                    return;
                }
                if this.explorer.consent_open {
                    // The answer resumes the close; keep a deadline armed for afterwards.
                    this.explorer_close_deadline(cx);
                    return;
                }
                // An index write in flight gets its own bound before the window goes.
                if this.git.index_writing() && !this.git.write_wait_over() {
                    this.explorer_close_deadline(cx);
                    return;
                }
                // The save did not end in time (or never started while it was needed): the
                // memory was not updated, so the "Sessão local" warning shows like a failed
                // save, together with an unconfirmed copy retirement.
                let remembered =
                    deadline_remembered(this.explorer.closing, this.close_save_needed());
                if this.explorer_close_finish(remembered, cx) {
                    this.explorer_close_window(cx);
                }
            });
        })
        .detach();
    }

    /// The project save of the window close ended (`remembered`), or there was none. A save that was not confirmed (including missing files that no
    /// longer fit in the eight remembered ones), a memory in error or copies whose
    /// retirement was not confirmed show the "Sessão local" warning first; the window goes
    /// when it is answered. Whether the window may close now.
    fn explorer_close_finish(&mut self, remembered: bool, cx: &mut Context<Self>) -> bool {
        // A late save after the deadline (or a second finish) never shows a second warning.
        match self.explorer.closing {
            Closing::Done => return true,
            Closing::Warning => return false,
            Closing::Open | Closing::Waiting | Closing::Saving => {}
        }
        let error = self
            .explorer
            .workspace
            .as_ref()
            .is_some_and(|status| status.error.is_some());
        if !close_warns(remembered, error, self.explorer.profile_warning) {
            self.explorer.closing = Closing::Done;
            return true;
        }
        self.explorer.closing = Closing::Warning;
        let owner = geppio_platform::active_window();
        cx.spawn(async move |this, cx| {
            let dialog = geppio_core::document::recovery::controls::profile_dialog();
            crate::document_view::ask(cx, owner, dialog).await;
            let _ = this.update(cx, |this, cx| {
                this.explorer.closing = Closing::Done;
                this.explorer_close_window(cx);
            });
        })
        .detach();
        false
    }

    /// Whether the window close saves the project: one is open and remembering is on.
    fn close_save_needed(&self) -> bool {
        self.explorer.session.root().is_some()
            && self
                .explorer
                .workspace
                .as_ref()
                .is_some_and(|status| status.remember)
    }

    /// A close asked while an operation (or a Git index write) ran goes on once it ended.
    pub(crate) fn explorer_resume_close(&mut self, cx: &mut Context<Self>) {
        if self.explorer.closing == Closing::Waiting
            && !self.explorer.busy
            && self.explorer.held.is_some()
            && self.explorer_close_flow(cx)
        {
            self.explorer_close_window(cx);
        }
    }

    fn explorer_close_window(&mut self, cx: &mut Context<Self>) {
        // The window's Git work ends with it, and so do
        // its search and Quick Open scans.
        self.git.cancel();
        self.project_jobs_revoke(cx);
        if let Some(window) = self.explorer.window {
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    // ---- rendering -------------------------------------------------------------------------

    /// The Explorer in a box `width × height` CSS px. `interactive` is false
    /// for a second copy painted in the same frame (it takes neither focus nor input);
    /// `locked` is Edit, where the widget's content is inert.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn explorer_panel(
        &self,
        width: f32,
        height: f32,
        interactive: bool,
        locked: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = &self.explorer.session;
        let tr = crate::i18n::tr(cx);
        // `disabled = state.busy || editor.busy || session.locked`: a pending document
        // operation (closing a dirty tab, a save) disables the whole Explorer too.
        let disabled = self.explorer_disabled() || locked;
        let live = interactive && !locked;
        // The tree's cursor, else its first row: the node alone, never every row.
        let focused = self.explorer.tree.focused(session);
        let root = session.root().cloned();
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(2.0))
            .min_h(m.px(32.0))
            .px(m.px(6.0))
            .py(m.px(2.0))
            .border_b(m.border(1.0))
            .border_color(t.border)
            .child({
                let title = root.as_ref().map(|root| tr.arg(&root.label()));
                let empty = tr.t(Msg::ExplorerNoFolder);
                let name = title.clone().unwrap_or(empty);
                titled(
                    div()
                        .id("explorer-root-name")
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_weight(css_weight(700.0))
                        .child(name),
                    "explorer-root-name",
                    title,
                )
            })
            .child(
                icon_button("explorer-pick", "folder-open")
                    .label(tr.t(Msg::ExplorerOpenFolder))
                    .size(26.0, 20.0)
                    .color(t.text)
                    .disabled(disabled || !live)
                    .on_click(cx.listener(|this, _, _, cx| this.open_project_folder(cx))),
            )
            .when(root.is_some(), |el| {
                el.child(
                    icon_button("explorer-refresh", "arrow-path")
                        .label(tr.t(Msg::ExplorerRefreshTree))
                        .size(26.0, 20.0)
                        .color(t.text)
                        .disabled(disabled || !live)
                        .on_click(cx.listener(|this, _, _, cx| this.explorer_refresh(cx))),
                )
                .child(
                    icon_button("explorer-release", "x-mark")
                        .label(tr.t(Msg::ExplorerCloseFolder))
                        .size(26.0, 20.0)
                        .color(t.text)
                        .disabled(disabled || !live)
                        .on_click(cx.listener(|this, _, _, cx| this.release_project(cx))),
                )
            });
        let mut panel = div()
            .id("explorer")
            .accessible(gpui::Role::Region, tr.t(Msg::WidgetsFileExplorer))
            .w(m.px(width))
            .h(m.px(height))
            .flex()
            .flex_col()
            .overflow_hidden()
            // No fill of its own: every container (the widget frame, the Code card) paints the
            // surface with rounded corners, and GPUI clips children to a square, so a fill here
            // showed square bottom corners behind the frame's.
            .text_size(m.px(12.0))
            .line_height(m.px(16.0))
            .text_color(t.text)
            .child(header);
        if let Some(root) = root.as_ref() {
            let selected = focused.and_then(|id| session.node(id));
            let selected_name = selected.map(|node| tr.arg(&node.label()));
            let selected_title = selected.map(|node| match session.path(node.id) {
                Some(path) if !path.is_empty() => path.into(),
                _ => tr.arg(&root.label()),
            });
            // `.explorer-write-actions`: the selected (focused) row's writes.
            let selected_kind = selected.map(|node| node.kind);
            let creates = !disabled && live && selected_kind == Some(NodeKind::Directory);
            let rename_reason = write::rename_reason(disabled || !live, selected_kind);
            let rename_tip = rename_reason.unwrap_or(Msg::ExplorerRenameFileShortcut);
            let create =
                |id: &'static str, glyph: &'static str, label: Msg, operation: Mutation| {
                    div().w(m.px(25.0)).flex().justify_center().child(
                        icon_button(id, glyph)
                            .label(tr.t(label))
                            .size(24.0, 20.0)
                            .color(t.text)
                            .disabled(!creates)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.explorer_prompt(operation, None, window, cx)
                            })),
                    )
                };
            panel = panel.child(
                div()
                    .id("explorer-write-actions")
                    .accessible(gpui::Role::Group, tr.t(Msg::ExplorerSelectedActions))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(m.px(2.0))
                    .px(m.px(6.0))
                    .border_b(m.border(1.0))
                    .border_color(t.border)
                    .child(titled(
                        div()
                            .id("explorer-selected")
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(t.text_muted)
                            .children(selected_name),
                        "explorer-selected",
                        selected_title,
                    ))
                    .child(create(
                        "explorer-new-file",
                        "document-plus",
                        Msg::ExplorerNewFile,
                        Mutation::CreateFile,
                    ))
                    .child(create(
                        "explorer-new-folder",
                        "folder-plus",
                        Msg::ExplorerNewFolder,
                        Mutation::CreateDirectory,
                    ))
                    .child(
                        button("explorer-rename")
                            .plain()
                            .label(tr.t(Msg::ExplorerRename))
                            .accessible_name(tr.t(Msg::ExplorerRenameFile))
                            .tooltip(tr.t(rename_tip))
                            .text(12.0, 400.0)
                            .disabled(rename_reason.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.explorer_prompt(Mutation::RenameFile, None, window, cx)
                            })),
                    ),
            );
            // `.explorer-git-status`: the session's state for this root and "Atualizar".
            let git = &self.git;
            let status = git.status_of(Some(root.id));
            let line = git::labels::explorer_line(git.busy, git.error.as_ref(), status);
            let title = git::labels::explorer_title(git.error.as_ref());
            let max = (height * 0.2).min(64.0);
            let refresh = button("explorer-git-refresh")
                .plain()
                .label(tr.t(Msg::CommonRefresh))
                .accessible_name(tr.t(Msg::ExplorerGitRefreshName))
                .text(11.0, 400.0)
                .foreground(t.text_muted)
                .disabled(git.busy || disabled || !live)
                .on_click(cx.listener(|this, _, _, cx| this.git_refresh(cx)));
            let (inline, own_line) = match self.explorer.git_inline.get() {
                Some((x, row)) => (Some((x, row, refresh)), None),
                None => (None, Some(refresh)),
            };
            let line = tr.text(&line);
            panel = panel.child(titled(
                div()
                    .id("explorer-git-status")
                    .accessible_role(gpui::Role::Status)
                    .flex_none()
                    .max_h(m.px(max))
                    .border_b(m.border(1.0))
                    .border_color(t.border)
                    .text_size(m.px(11.0))
                    .line_height(m.px(15.0))
                    .text_color(t.text_muted)
                    .child(
                        geppui::scroll_area("explorer-git-scroll", &self.explorer.git_scroll)
                            .thin()
                            .arrows(true)
                            .locked(!interactive)
                            .child(
                                div()
                                    .pl(m.px(8.0))
                                    // One device pixel of the right padding absorbs the
                                    // sub-pixel advance GPUI's shaping adds, so a line
                                    // that just fits at 125 % still fits.
                                    .pr(m.px(8.0) - m.device_px(1.0))
                                    .py(m.px(3.0))
                                    // The message and "Atualizar" flow like inline text: the
                                    // button follows the message's last line while it fits
                                    // there (measured on the last frame), else it starts the
                                    // next line.
                                    .child(
                                        div()
                                            .relative()
                                            .child(git_inline_probe(
                                                line.clone(),
                                                tr.t(Msg::CommonRefresh),
                                                self.explorer.git_inline.clone(),
                                                m,
                                            ))
                                            .child(line)
                                            .when_some(inline, |el, (x, row, refresh)| {
                                                el.child(
                                                    div()
                                                        .absolute()
                                                        .left(px(x))
                                                        .top(m.px(15.0) * row as f32)
                                                        .child(refresh),
                                                )
                                            }),
                                    )
                                    .when_some(own_line, |el, refresh| {
                                        el.child(div().flex().ml(m.px(6.0)).child(refresh))
                                    }),
                            ),
                    ),
                "explorer-git-status",
                Some(tr.text(&title)),
            ));
        } else {
            panel = panel.child(
                div()
                    .flex_none()
                    .px(m.px(10.0))
                    .py(m.px(6.0))
                    .text_color(t.text_muted)
                    .child(div().child(tr.t(Msg::ExplorerNoFolderHint)))
                    .child(
                        div().flex().mt(m.px(6.0)).child(
                            button("explorer-open")
                                .label(tr.t(Msg::ExplorerOpenFolder))
                                .text(12.0, 400.0)
                                .foreground(t.text_muted)
                                .disabled(disabled || !live)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.open_project_folder(cx)),
                                ),
                        ),
                    ),
            );
        }
        // The tree builds the rows on screen only (`crate::explorer_tree`); none without a
        // folder.
        let tree = root
            .as_ref()
            .map(|_| self.explorer_tree(interactive, live, disabled, cx));
        panel = panel.child(div().flex_1().min_h_0().children(tree));
        let feedback: Option<SharedString> = if self.explorer.busy {
            Some(tr.t(Msg::ExplorerLoading))
        } else {
            session.error().map(|error| tr.text(error))
        };
        // `.explorer-feedback` (`max-height: min(20%, 4rem)`), then the last write's notice
        // (`data-explorer-write-feedback`) in the same style.
        let line = |id: &'static str, text: SharedString| {
            div()
                .id(id)
                .accessible_role(gpui::Role::Status)
                .flex_none()
                .max_h(m.px((height * 0.2).min(64.0)))
                .overflow_hidden()
                .px(m.px(8.0))
                .py(m.px(2.0))
                .text_size(m.px(11.0))
                .line_height(m.px(15.0))
                .child(text)
        };
        let notice = session.mutation_notice().map(|text| tr.text(text));
        panel
            .when_some(feedback, |el, text| {
                el.child(line("explorer-feedback", text))
            })
            .when_some(notice, |el, text| {
                el.child(line("explorer-write-feedback", text))
            })
            .into_any_element()
    }

    /// The trace's view of the Explorer: names, levels and kinds only, never a path.
    pub(crate) fn trace_explorer(&self) -> serde_json::Value {
        let session = &self.explorer.session;
        let tr = crate::i18n::current();
        let rows = tree::rows(session);
        // The tree's cursor, else its first row.
        let tree = &self.explorer.tree;
        let focus = tree.focused(session).and_then(|id| session.node(id));
        let focus = focus.map(|node| tr.arg(&node.label()));
        serde_json::json!({
            "rows": rows
                .iter()
                .map(|row| serde_json::json!([
                    tr.arg(&row.node.label()),
                    row.level,
                    row.node.kind.as_str(),
                    session.is_expanded(row.node.id),
                ]))
                .collect::<Vec<_>>(),
            "focus": focus,
            "error": session.error().map(|error| tr.text(error)),
            "notice": session.mutation_notice().map(|notice| tr.text(notice)),
            "busy": self.explorer.busy,
            "git": self.explorer.has_git,
        })
    }

    /// The trace's view of the remembered project: the preference, the remembered folder's
    /// name (never its path), the metadata error and the notice.
    pub(crate) fn trace_workspace(&self) -> serde_json::Value {
        let tr = crate::i18n::current();
        self.explorer
            .workspace
            .as_ref()
            .map_or(serde_json::Value::Null, |status| {
                serde_json::json!({
                    "remember": status.remember,
                    "recovery": status.recovery.as_ref().map(|r| crate::i18n::current().arg(&r.name)),
                    // The remembered tabs and drafts the popover counts (never a name).
                    "tabs": status.recovery.as_ref().map(|r| r.tabs),
                    "unsaved": status.recovery.as_ref().map(|r| r.unsaved),
                    "error": status.error.is_some(),
                    "notice": status.notice.as_ref().map(|notice| tr.text(notice)),
                    "restoring": self.explorer.restoring,
                })
            })
    }

    /// The trace's view of the name form: the operation and the field's text.
    pub(crate) fn trace_form(&self, cx: &gpui::App) -> serde_json::Value {
        self.explorer
            .form
            .as_ref()
            .map_or(serde_json::Value::Null, |form| {
                serde_json::json!({
                    "operation": form.operation.as_str(),
                    "name": self.explorer.form_field.read(cx).text(),
                    "submitting": form.submitting,
                })
            })
    }

    /// The name form (`Dialog` with `.explorer-name-form`): the title, the location, the
    /// labelled field with its initial focus, the validation line, Cancelar and the submit.
    pub(crate) fn explorer_form_dialog(
        &self,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.explorer.form.as_ref()?;
        if self.explorer.session.root().map(|root| root.id) != Some(form.root) {
            return None;
        }
        let operation = form.operation;
        let tr = crate::i18n::tr(cx);
        let field = self.explorer.form_field.read(cx);
        let name = field.text().to_owned();
        let focused = field.is_focused(window);
        let message = write::form_message(operation, &form.original, &name);
        let valid = write::form_valid(operation, &form.original, &name);
        let submitting = form.submitting;
        let location = tr.f(operation.location(), &[&tr.arg(&form.path)]);
        let view = cx.entity().downgrade();
        let dismiss = move |window: &mut Window, cx: &mut gpui::App| {
            let _ = view.update(cx, |this, cx| this.explorer_form_close(window, cx));
        };
        let ring = t.ring;
        // `.explorer-name-form`: a grid with `gap: .7rem`; the label is a grid with
        // `gap: .3rem`. Its text, the label and the field are regular weight.
        let body = div()
            .id("explorer-name-form")
            .flex()
            .flex_col()
            .gap(m.px(11.2))
            .text_size(m.px(13.0))
            .line_height(m.px(18.0))
            .font_weight(css_weight(400.0))
            .child(div().whitespace_normal().child(location))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(4.8))
                    .child(tr.t(operation.field()))
                    .child(
                        // A borderless input: the focus ring is a 2px outline,
                        // 2px outside the field.
                        div()
                            .relative()
                            .h(m.px(18.0))
                            .when(focused, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .top(m.px(-4.0))
                                        .left(m.px(-4.0))
                                        .right(m.px(-4.0))
                                        .bottom(m.px(-4.0))
                                        .border(m.px(2.0))
                                        .border_color(ring),
                                )
                            })
                            .child(self.explorer.form_field.clone()),
                    ),
            )
            .when_some(message, |el, message| {
                el.child(
                    div()
                        .id("explorer-name-status")
                        .accessible_role(gpui::Role::Status)
                        .whitespace_normal()
                        .child(tr.t(message)),
                )
            });
        // The footer is the form's last grid item: its 22px margin adds to the 11.2px gap.
        let footer = div()
            .mt(m.px(22.0 + 11.2))
            .flex()
            .justify_end()
            .items_center()
            .gap(m.px(9.0))
            .child(
                dialog_button(
                    "explorer-name-cancel",
                    tr.t(Msg::CommonCancel),
                    DialogButtonKind::Secondary,
                )
                .disabled(submitting)
                .on_click(cx.listener(|this, _, window, cx| this.explorer_form_close(window, cx))),
            )
            .child(
                dialog_button(
                    "explorer-name-submit",
                    tr.t(operation.submit()),
                    DialogButtonKind::Primary,
                )
                .disabled(self.explorer_disabled() || !valid)
                .on_click(cx.listener(|this, _, _, cx| this.explorer_form_submit(cx))),
            );
        let focus = gpui::Focusable::focus_handle(self.explorer.form_field.read(cx), cx);
        Some(
            dialog("explorer-name-dialog", tr.t(operation.title()))
                .initial_focus(&focus)
                .on_dismiss(dismiss)
                .child(body)
                .child(footer)
                .into_any_element(),
        )
    }
}

/// The close warning: the project was not remembered, or the recovery memory or the copies are in error.
fn close_warns(remembered: bool, memory_error: bool, profile_warning: bool) -> bool {
    !remembered || memory_error || profile_warning
}

/// At the close deadline: a save that was running, or one that was needed but never started
/// (the close waited for another operation), did not update the memory.
fn deadline_remembered(closing: Closing, save_needed: bool) -> bool {
    closing == Closing::Waiting && !save_needed
}

/// Measures where "Atualizar" goes after the Git message (`.explorer-git-status` is inline
/// text with an inline button, `margin-left: 6px`): the message is wrapped at the block's
/// width as its text element wraps it, and the button follows the last line when it fits
/// there. A change is stored for the next frame, which is requested.
fn git_inline_probe(
    line: SharedString,
    button: SharedString,
    cell: std::rc::Rc<std::cell::Cell<Option<(f32, usize)>>>,
    m: Metrics,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, cx| {
            let font = geppui::fonts(cx).ui.font(gpui::FontWeight::NORMAL);
            let run = |len| gpui::TextRun {
                len,
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let size = m.px(11.0);
            let width = bounds.size.width;
            let text = window.text_system();
            let button = f32::from(
                text.shape_line(button.clone(), size, &[run(button.len())], None)
                    .width,
            );
            let placed = text
                .shape_text(line.clone(), size, &[run(line.len())], Some(width), None)
                .ok()
                .and_then(|lines| {
                    let rows: usize = lines.iter().map(|l| l.wrap_boundaries.len() + 1).sum();
                    let last = lines.last()?;
                    let layout = &last.unwrapped_layout;
                    let start = last.wrap_boundaries.last().map_or(0.0, |b| {
                        f32::from(layout.runs[b.run_ix].glyphs[b.glyph_ix].position.x)
                    });
                    let end = f32::from(layout.width) - start;
                    let x = end + f32::from(m.px(6.0));
                    (x + button <= f32::from(width) + 0.01).then_some((x, rows - 1))
                });
            if cell.get() != placed {
                cell.set(placed);
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_close_deadline_still_warns() {
        // The deadline during the save, or while a needed save waited: the warning shows.
        assert!(!deadline_remembered(Closing::Saving, true));
        assert!(!deadline_remembered(Closing::Waiting, true));
        assert!(close_warns(
            deadline_remembered(Closing::Saving, true),
            false,
            false
        ));
        // Nothing to save and nothing unconfirmed: the window simply goes.
        assert!(deadline_remembered(Closing::Waiting, false));
        assert!(!close_warns(true, false, false));
        // Copies whose retirement was not confirmed warn even without a save.
        assert!(close_warns(
            deadline_remembered(Closing::Waiting, false),
            false,
            true
        ));
        assert!(close_warns(true, true, false));
    }
}
