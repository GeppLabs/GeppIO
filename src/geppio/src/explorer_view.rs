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
//! - A file row's click or Enter opens the file in the editor through the grant
//!   ([`Op::OpenFile`], [`crate::document_view`]).
//! - The remembered project is read once at startup (status only), written when a folder
//!   opens or closes, while documents change (coalesced, [`crate::workspace_view`]) and when
//!   the window closes, and restored only after the native consent.
use std::path::PathBuf;

use geppio_core::explorer::tree::{self, Key, KeyEffect, Row};
use geppio_core::explorer::write::{self, Mutation};
use geppio_core::explorer::{DirectoryStore, ExplorerError, ExplorerSession, NodeId, NodeKind};
use geppio_core::git;
use geppio_core::workspace::{self, Project, WorkspaceStatus};
use geppui::{
    DialogButtonKind, Metrics, TextField, Theme, button, css_weight, dialog, dialog_button, icon,
    icon_button, titled,
};
use gpui::{
    AnyElement, AnyWindowHandle, AppContext, ClickEvent, Context, Entity, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, PathPromptOptions,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, point,
    prelude::FluentBuilder, px,
};

use crate::explorer_fs::{self, Held, MemoryBridge, Offer, Op, Outcome};
use crate::git_view::DiskChange;
use crate::panels::Menu;
use crate::workbench::Workbench;
use crate::workspace_fs::Memory;
pub(crate) use crate::workspace_view::RememberState;

/// `.explorer-row` height.
const ROW: f32 = 24.0;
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
    /// The root-relative path shown ("Pasta de destino: …", "Arquivo: …").
    pub path: String,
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
    Consent(Option<isize>),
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
    /// The shared navigation state (root, listings, expansion, errors, focus, scroll).
    pub session: ExplorerSession,
    /// The navigation grant and the remembered project; away while an operation holds them.
    held: Option<Held>,
    /// An operation (or the folder picker, or the restore consent) is running.
    pub busy: bool,
    /// The current operation's ticket: a result with another ticket is dropped.
    ticket: u64,
    /// Whether the open root holds a `.git` entry (`None` without a root or before a look).
    pub has_git: Option<bool>,
    /// The roving tab stop of the tree: it sits on the focused row.
    pub tree_focus: FocusHandle,
    /// Whether the tree held the keyboard focus when this frame began.
    pub tree_focused: bool,
    /// The tree viewport, shared by the activity and the widget (one shows at a time).
    pub scroll: ScrollHandle,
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
    pub(crate) restore_owner: Option<isize>,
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
        profile: Option<PathBuf>,
        cx: &mut Context<Workbench>,
    ) -> Self {
        let form_field = cx.new(|cx| TextField::new(cx).font(13.0, 18.0));
        cx.subscribe(&form_field, |this, _, event, cx| match event {
            geppui::TextFieldEvent::Submitted => this.explorer_form_submit(cx),
            geppui::TextFieldEvent::Changed => cx.notify(),
        })
        .detach();
        Self {
            session: ExplorerSession::new(),
            held: Some(Held {
                store: DirectoryStore::new(),
                memory: std::sync::Arc::new(std::sync::Mutex::new(Memory::new(profile))),
            }),
            busy: false,
            ticket: 0,
            has_git: None,
            tree_focus: cx.focus_handle().tab_stop(true),
            tree_focused: false,
            scroll: ScrollHandle::new(),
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

    pub fn root_name(&self) -> Option<&str> {
        self.session.root().map(|root| root.name.as_str())
    }

    /// What the terminal's start revalidates (`startupDirectory`): `None` while an operation
    /// holds the grant; otherwise the open root, if any, as its id, the grant's generation and
    /// a copy of the grant to revalidate the folder off the UI thread.
    pub fn terminal_grant(&self) -> Option<Option<(NodeId, u64, DirectoryStore)>> {
        let held = self.held.as_ref()?;
        Some(
            self.session
                .root()
                .map(|root| (root.id, held.store.generation(), held.store.clone())),
        )
    }
}

/// The folders a chosen project must not contain: the profile in use, the application's
/// default data folder and the folders of other programs it never writes
/// ([`crate::options::FOREIGN_FOLDERS`]). An empty list (no profile and no `APPDATA`) makes
/// the Explorer refuse every project.
pub fn protected_folders(profile: Option<&PathBuf>) -> Vec<PathBuf> {
    let app_data = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|base| base.is_absolute());
    let mut out: Vec<PathBuf> = profile.cloned().into_iter().collect();
    let owner = crate::options::default_profile(app_data.as_deref());
    let foreign = app_data.iter().flat_map(|base| {
        crate::options::FOREIGN_FOLDERS
            .iter()
            .map(move |name| base.join(name))
    });
    for dir in owner.into_iter().chain(foreign) {
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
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
            .map_or_else(|| self.project_name(), |name| name.to_owned().into())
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
        // The OS dialog keeps its own title.
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Abrir pasta".into()),
        });
        cx.spawn(async move |this, cx| {
            let pick = match picked.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => paths.into_iter().next(),
                _ => None,
            };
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
                    if let Some(held) = this.explorer.held.as_mut() {
                        // A canceled picker only clears the message.
                        this.explorer
                            .session
                            .select(&mut MemoryBridge(&mut held.store));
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
        // Operations that set the root or the focus themselves; the others keep what the
        // user moved meanwhile.
        let keep_focus = !matches!(
            op,
            Op::Select(_) | Op::RestoreFinish(_) | Op::Release | Op::Mutate { .. }
        );
        let keep_scroll = !matches!(op, Op::Select(_) | Op::RestoreFinish(_) | Op::Release);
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
                this.explorer_finish(
                    ticket,
                    outcome,
                    (keep_focus, keep_scroll),
                    (after, disk),
                    before,
                    cx,
                )
            });
        })
        .detach();
        cx.notify();
    }

    /// Applies a finished operation if it is still current. Expanding, refreshing and the
    /// project settings keep the focus and scroll the user moved meanwhile.
    fn explorer_finish(
        &mut self,
        ticket: u64,
        outcome: Outcome,
        (keep_focus, keep_scroll): (bool, bool),
        (after, disk): (After, Option<DiskChange>),
        before: Option<NodeId>,
        cx: &mut Context<Self>,
    ) {
        let Outcome {
            session: mut next,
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
                self.explorer.session = ExplorerSession::new();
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
        if keep_focus {
            next.set_focus(self.explorer.session.focus());
        }
        if keep_scroll {
            next.set_scroll(self.explorer.session.scroll());
        }
        let root = next.root().map(|root| root.id);
        let changed = root.is_some() && root != before;
        // A write that was not refused changed the tree (`mutationVersion`).
        let mutated = matches!(disk, Some(DiskChange::Written))
            && next.disk_version() != self.explorer.session.disk_version();
        self.explorer.session = next;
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
        if root != before {
            self.explorer.scroll.set_offset(point(px(0.0), px(0.0)));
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
                        self.explorer.session.open_failed(None);
                    } else if !self.document_explorer_opened(node, result, cx) {
                        let reason = self.documents.notice.clone();
                        self.explorer
                            .session
                            .open_failed(Some(reason.as_deref().unwrap_or("Confira a árvore.")));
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
    /// apply at once; a folder without a listing is listed in the background.
    pub(crate) fn explorer_toggle(&mut self, id: NodeId, kind: NodeKind, cx: &mut Context<Self>) {
        if self.explorer_disabled() || kind != NodeKind::Directory {
            return;
        }
        let session = &mut self.explorer.session;
        if session.is_expanded(id) || !session.needs_listing(id) {
            if let Some(held) = self.explorer.held.as_mut() {
                session.toggle(id, kind, &mut MemoryBridge(&mut held.store));
            }
            cx.notify();
            return;
        }
        self.explorer_start(Op::Toggle(id, kind), After::Nothing, cx);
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
        let owner = crate::platform::active_window();
        self.explorer.restoring = true;
        self.explorer.restore_owner = owner;
        self.document_sync_editing(cx);
        self.explorer_start(Op::RestoreCheck, After::Consent(owner), cx);
    }

    /// The native consent ("Restaurar projeto", Cancel by default) on a thread of its own;
    /// the Explorer stays busy until it answers. "Restaurar" checks and selects the folder
    /// again; anything else changes nothing.
    fn explorer_consent(&mut self, offer: Offer, owner: Option<isize>, cx: &mut Context<Self>) {
        self.explorer.busy = true;
        self.explorer.consent_open = true;
        let Offer {
            name,
            path,
            unsaved,
            project,
        } = offer;
        let (sender, receiver) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("geppio-restore-consent".into())
            .spawn(move || {
                let answer = crate::platform::confirm(
                    owner,
                    workspace::RESTORE_TITLE,
                    &workspace::restore_question(&name),
                    &workspace::restore_detail(&path, unsaved),
                    workspace::RESTORE_CONFIRM,
                    workspace::RESTORE_CANCEL,
                );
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
                self.explorer.session = explorer_fs::restore_canceled(&mut held);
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

    /// A click on a row: focus it, then toggle a folder or open a file in the editor.
    fn explorer_click(
        &mut self,
        id: NodeId,
        kind: NodeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.explorer.session.set_focus(Some(id));
        window.focus(&self.explorer.tree_focus, cx);
        if kind == NodeKind::Directory {
            self.explorer_toggle(id, kind, cx);
        } else if kind == NodeKind::File {
            self.document_open_node(id, cx);
        }
        cx.notify();
    }

    /// The tree keyboard on the focused row (`tree::key`); F2 asks to rename it.
    fn explorer_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = match e.keystroke.key.as_str() {
            "up" => Key::Up,
            "down" => Key::Down,
            "home" => Key::Home,
            "end" => Key::End,
            "left" => Key::Left,
            "right" => Key::Right,
            "enter" => Key::Enter,
            "space" => Key::Space,
            "f2" => {
                cx.stop_propagation();
                let session = &self.explorer.session;
                let rows = tree::rows(session);
                let focused = tree::focused(&rows, session.focus());
                drop(rows);
                if let Some(id) = focused {
                    self.explorer_prompt(Mutation::RenameFile, Some(id), window, cx);
                }
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        let session = &self.explorer.session;
        let rows = tree::rows(session);
        let Some(index) = tree::focused_index(&rows, session.focus()) else {
            return;
        };
        let effect = tree::key(session, &rows, index, key);
        let kind = |id: NodeId| {
            rows.iter()
                .find(|row| row.node.id == id)
                .map(|row| row.node.kind)
        };
        let target = match effect {
            KeyEffect::Toggle(id) => kind(id).map(|k| (id, k)),
            _ => None,
        };
        let reveal = match effect {
            KeyEffect::Focus(id) => rows.iter().position(|row| row.node.id == id),
            _ => None,
        };
        drop(rows);
        match effect {
            KeyEffect::Focus(id) => {
                self.explorer.session.set_focus(Some(id));
                if let Some(index) = reveal {
                    self.explorer_reveal(index);
                }
            }
            KeyEffect::Toggle(_) => {
                if let Some((id, kind)) = target {
                    self.explorer_toggle(id, kind, cx);
                }
            }
            KeyEffect::Open(id) => self.document_open_node(id, cx),
            KeyEffect::None => {}
        }
        cx.notify();
    }

    /// Keeps the row at `index` inside the tree viewport (a focused
    /// row is scrolled into view).
    fn explorer_reveal(&mut self, index: usize) {
        let m = self.metrics;
        let handle = &self.explorer.scroll;
        let viewport = m.css(handle.bounds().size.height);
        if viewport <= 0.0 {
            return;
        }
        let offset = -m.css(handle.offset().y);
        let top = index as f32 * ROW;
        let next = if top < offset {
            top
        } else if top + ROW > offset + viewport {
            top + ROW - viewport
        } else {
            return;
        };
        handle.set_offset(point(px(0.0), -m.px(next.max(0.0))));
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
        let rows = tree::rows(session);
        let id = id.or_else(|| tree::focused(&rows, session.focus()));
        let Some(row) = rows.iter().find(|row| Some(row.node.id) == id) else {
            return;
        };
        let allowed = if operation.renames() {
            write::rename_reason(disabled, Some(row.node.kind)).is_none()
        } else {
            !disabled && row.node.kind == NodeKind::Directory
        };
        if !allowed || self.explorer.form.is_some() {
            return;
        }
        let form = NameForm {
            operation,
            root: root.id,
            node: row.node.id,
            parent: row.parent,
            original: row.node.name.clone(),
            path: if row.path.is_empty() {
                root.name.clone()
            } else {
                row.path.clone()
            },
            submitting: false,
            return_focus: window.focused(cx),
        };
        drop(rows);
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
        let owner = crate::platform::active_window();
        cx.spawn(async move |this, cx| {
            use geppio_core::document::recovery::controls;
            let dialog = geppio_core::document::dialogs::MessageBox {
                title: controls::PROFILE_TITLE,
                message: controls::PROFILE_MESSAGE.to_owned(),
                detail: controls::PROFILE_DETAIL.to_owned(),
                buttons: &["OK"],
                default: 0,
                cancel: 0,
                warning: true,
            };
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
        // `disabled = state.busy || editor.busy || session.locked`: a pending document
        // operation (closing a dirty tab, a save) disables the whole Explorer too.
        let disabled = self.explorer_disabled() || locked;
        let live = interactive && !locked;
        let rows = tree::rows(session);
        let focused = tree::focused(&rows, session.focus());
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
                let name = root.as_ref().map_or_else(
                    || SharedString::from("Nenhuma pasta aberta"),
                    |root| root.name.clone().into(),
                );
                let title = root
                    .as_ref()
                    .map(|root| SharedString::from(root.name.clone()));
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
                    .label("Abrir pasta")
                    .size(26.0, 20.0)
                    .color(t.text)
                    .disabled(disabled || !live)
                    .on_click(cx.listener(|this, _, _, cx| this.open_project_folder(cx))),
            )
            .when(root.is_some(), |el| {
                el.child(
                    icon_button("explorer-refresh", "arrow-path")
                        .label("Atualizar árvore")
                        .size(26.0, 20.0)
                        .color(t.text)
                        .disabled(disabled || !live)
                        .on_click(cx.listener(|this, _, _, cx| this.explorer_refresh(cx))),
                )
                .child(
                    icon_button("explorer-release", "x-mark")
                        .label("Fechar pasta")
                        .size(26.0, 20.0)
                        .color(t.text)
                        .disabled(disabled || !live)
                        .on_click(cx.listener(|this, _, _, cx| this.release_project(cx))),
                )
            });
        let mut panel = div()
            .id("explorer")
            .role(gpui::Role::Region)
            .aria_label("Explorador de arquivos")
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
            let selected = rows.iter().find(|row| Some(row.node.id) == focused);
            let selected_name = selected.map(|row| SharedString::from(row.node.name.clone()));
            let selected_title = selected.map(|row| {
                SharedString::from(if row.path.is_empty() {
                    root.name.clone()
                } else {
                    row.path.clone()
                })
            });
            // `.explorer-write-actions`: the selected (focused) row's writes.
            let selected_kind = selected.map(|row| row.node.kind);
            let creates = !disabled && live && selected_kind == Some(NodeKind::Directory);
            let rename_reason = write::rename_reason(disabled || !live, selected_kind);
            let create = |id: &'static str,
                          glyph: &'static str,
                          label: &'static str,
                          operation: Mutation| {
                div().w(m.px(25.0)).flex().justify_center().child(
                    icon_button(id, glyph)
                        .label(label)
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
                    .role(gpui::Role::Group)
                    .aria_label("Ações do item selecionado")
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
                        "Novo arquivo",
                        Mutation::CreateFile,
                    ))
                    .child(create(
                        "explorer-new-folder",
                        "folder-plus",
                        "Nova pasta",
                        Mutation::CreateDirectory,
                    ))
                    .child(
                        button("explorer-rename")
                            .plain()
                            .label("Renomear")
                            .accessible_name("Renomear arquivo")
                            .tooltip(rename_reason.unwrap_or("Renomear arquivo (F2)"))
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
            let line = git::labels::explorer_line(git.busy, git.error.as_deref(), status);
            let title = git::labels::explorer_title(git.error.as_deref());
            let max = (height * 0.2).min(64.0);
            let refresh = button("explorer-git-refresh")
                .plain()
                .label("Atualizar")
                .accessible_name("Atualizar Git no Explorador")
                .text(11.0, 400.0)
                .foreground(t.text_muted)
                .disabled(git.busy || disabled || !live)
                .on_click(cx.listener(|this, _, _, cx| this.git_refresh(cx)));
            let (inline, own_line) = match self.explorer.git_inline.get() {
                Some((x, row)) => (Some((x, row, refresh)), None),
                None => (None, Some(refresh)),
            };
            let line = SharedString::from(line);
            panel = panel.child(titled(
                div()
                    .id("explorer-git-status")
                    .role(gpui::Role::Status)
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
                Some(SharedString::from(title)),
            ));
        } else {
            panel = panel.child(
                div()
                    .flex_none()
                    .px(m.px(10.0))
                    .py(m.px(6.0))
                    .text_color(t.text_muted)
                    .child(div().child("Escolha uma pasta local para navegar pelos arquivos."))
                    .child(
                        div().flex().mt(m.px(6.0)).child(
                            button("explorer-open")
                                .label("Abrir pasta")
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
        // The Git badges of this root's snapshot (`gitDecorations`).
        let decorations =
            git::labels::decorations(self.git.status_of(root.as_ref().map(|root| root.id)));
        let tree = root.as_ref().map(|_| {
            let mut items: Vec<AnyElement> = Vec::new();
            for row in &rows {
                let focus = Some(row.node.id) == focused;
                let decoration = match row.node.kind {
                    NodeKind::Directory => decorations.folders.get(&row.path),
                    NodeKind::File => decorations.files.get(&row.path),
                    NodeKind::Blocked => None,
                };
                items.push(
                    self.explorer_row(row, focus, decoration, width, live, disabled, m, t, cx),
                );
                let id = row.node.id;
                if row.node.kind == NodeKind::Directory && session.is_expanded(id) {
                    if let Some(error) = session.error_of(id) {
                        items.push(self.explorer_inline_error(
                            id,
                            error,
                            disabled || !live,
                            m,
                            t,
                            cx,
                        ));
                    } else if session.children(id).is_some_and(<[_]>::is_empty) {
                        items.push(
                            div()
                                .px(m.px(10.0))
                                .py(m.px(6.0))
                                .text_color(t.text_muted)
                                .child("Pasta vazia")
                                .into_any_element(),
                        );
                    }
                }
            }
            div()
                .id("explorer-tree")
                .role(gpui::Role::Tree)
                .aria_label("Arquivos da pasta")
                .flex()
                .flex_col()
                .children(items)
        });
        panel = panel.child(
            div().flex_1().min_h_0().child(
                geppui::scroll_area(
                    if interactive {
                        "explorer-scroll"
                    } else {
                        "explorer-scroll-copy"
                    },
                    &self.explorer.scroll,
                )
                .thin()
                .locked(!interactive)
                .children(tree),
            ),
        );
        let feedback: Option<SharedString> = if self.explorer.busy {
            Some("Carregando…".into())
        } else {
            session.error().map(|e| SharedString::from(e.to_owned()))
        };
        // `.explorer-feedback` (`max-height: min(20%, 4rem)`), then the last write's notice
        // (`data-explorer-write-feedback`) in the same style.
        let line = |id: &'static str, text: SharedString| {
            div()
                .id(id)
                .role(gpui::Role::Status)
                .flex_none()
                .max_h(m.px((height * 0.2).min(64.0)))
                .overflow_hidden()
                .px(m.px(8.0))
                .py(m.px(2.0))
                .text_size(m.px(11.0))
                .line_height(m.px(15.0))
                .child(text)
        };
        let notice = session
            .mutation_notice()
            .map(|text| SharedString::from(text.to_owned()));
        panel
            .when_some(feedback, |el, text| {
                el.child(line("explorer-feedback", text))
            })
            .when_some(notice, |el, text| {
                el.child(line("explorer-write-feedback", text))
            })
            .into_any_element()
    }

    /// One `.explorer-row` (`treeitem`).
    #[allow(clippy::too_many_arguments)]
    fn explorer_row(
        &self,
        row: &Row<'_>,
        focused: bool,
        decoration: Option<&git::labels::Decoration>,
        width: f32,
        live: bool,
        disabled: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = &self.explorer.session;
        let node = row.node;
        let (id, kind) = (node.id, node.kind);
        let folder = kind == NodeKind::Directory;
        let expanded = folder && session.is_expanded(id);
        let selected = session.active() == Some(id);
        let blocked = kind == NodeKind::Blocked;
        let indent = tree::indent(row.level, f64::from(width)) as f32;
        let accent = t.accent;
        let key = SharedString::from(format!("explorer-node-{}", id.0));
        let title = match decoration {
            _ if blocked => format!("{} — item não suportado", node.name),
            Some(d) => format!("{} — {}", node.name, d.description),
            None => node.name.clone(),
        };
        let chevron = if folder {
            icon("chevron-right", m)
                .size(12.0)
                .color(t.text)
                .rotate_half_turns(if expanded { 0.5 } else { 0.0 })
                .into_any_element()
        } else {
            div().size(m.px(12.0)).into_any_element()
        };
        let group = SharedString::from(format!("explorer-row-{}", id.0));
        let element = div()
            .id(key.clone())
            .group(group.clone())
            .role(gpui::Role::TreeItem)
            .aria_label(SharedString::from(node.name.clone()))
            .when_some(decoration, |el, d| {
                el.aria_description(SharedString::from(d.description.clone()))
            })
            .aria_level(row.level)
            .aria_position_in_set(row.position)
            .aria_size_of_set(row.count)
            .when(folder, |el| el.aria_expanded(expanded))
            .aria_selected(selected)
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(4.0))
            .w_full()
            .min_w_0()
            .h(m.px(ROW))
            // A transparent 1px edge carries the inset focus outline; the padding gives it back.
            .border(m.border(1.0))
            .border_color(gpui::transparent_black())
            .pl(m.px((indent - 1.0).max(0.0)))
            .pr(m.px(5.0))
            .cursor_pointer()
            .when(selected, |el| {
                el.bg(t.surface.blend(t.accent.opacity(0.18)))
            })
            .hover(move |s| s.bg(t.border))
            .when(blocked || disabled, |el| el.opacity(0.6))
            .when(live && focused, |el| {
                el.track_focus(&self.explorer.tree_focus)
                    .focus_visible(move |s| s.border_color(accent))
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                        this.explorer_key(e, window, cx)
                    }))
            })
            .when(live, |el| {
                el.on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                    // Enter and Space act in the key handler.
                    if !e.is_keyboard() {
                        this.explorer_click(id, kind, window, cx);
                    }
                }))
            })
            .child(chevron)
            .child(
                icon(if folder { "folder" } else { "document" }, m)
                    .size(15.0)
                    .color(t.text),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(node.name.clone())),
            )
            // The trailing `.explorer-git-badge` and `.explorer-row-rename` (a file row's
            // pencil, shown on hover or focus; hidden, it takes no room, as `display: none`).
            .child({
                let badge = decoration.map(|d| {
                    let badge_id = SharedString::from(format!("explorer-badge-{}", id.0));
                    titled(
                        div()
                            .id(badge_id.clone())
                            .aria_label(SharedString::from(d.description.clone()))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .min_w(m.px(14.0))
                            .px(m.px(3.0))
                            .rounded(m.px(3.0))
                            .border(m.border(1.0))
                            .border_color(t.border)
                            .text_size(m.px(11.0))
                            .line_height(m.px(15.0))
                            .font_weight(css_weight(600.0))
                            .text_color(t.accent)
                            .child(SharedString::from(d.badge.clone())),
                        badge_id,
                        Some(SharedString::from(d.description.clone())),
                    )
                });
                let gap = if badge.is_some() { 4.0 } else { 0.0 };
                div()
                    .ml_auto()
                    .flex_none()
                    .flex()
                    .items_center()
                    .children(badge)
                    .when(kind == NodeKind::File, |el| {
                        let reason = write::rename_reason(disabled || !live, Some(kind));
                        let pencil = SharedString::from(format!("explorer-rename-{}", id.0));
                        let label = SharedString::from(format!("Renomear {}", node.name));
                        let tip = reason.map_or_else(|| label.clone(), SharedString::from);
                        let shown = focused && live && self.explorer.tree_focused;
                        el.child(
                            div()
                                .flex_none()
                                .overflow_hidden()
                                .when(shown, |el| el.ml(m.px(gap)))
                                .when(!shown, |el| el.w(m.px(0.0)).opacity(0.0))
                                .group_hover(group.clone(), move |s| {
                                    s.w_auto().ml(m.px(gap)).opacity(1.0)
                                })
                                .child(titled(
                                    div()
                                        .id(pencil.clone())
                                        .role(gpui::Role::Button)
                                        .aria_label(label)
                                        .flex()
                                        .items_center()
                                        .px(m.px(3.0))
                                        .py(m.px(1.0))
                                        .rounded(m.px(4.0))
                                        .when(reason.is_some(), |el| el.opacity(0.5))
                                        .when(reason.is_none() && live, |el| {
                                            el.cursor_pointer()
                                                .hover(move |s| s.bg(t.control_hover))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation()
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _: &ClickEvent, window, cx| {
                                                        cx.stop_propagation();
                                                        this.explorer.session.set_focus(Some(id));
                                                        window.focus(&this.explorer.tree_focus, cx);
                                                        this.explorer_prompt(
                                                            Mutation::RenameFile,
                                                            Some(id),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                        })
                                        .child(icon("pencil-square", m).size(14.0).color(t.text)),
                                    pencil,
                                    Some(tip),
                                )),
                        )
                    })
            });
        titled(element, key, Some(title.into())).into_any_element()
    }

    /// `.explorer-inline-error`: a folder's refused listing and "Tentar novamente".
    fn explorer_inline_error(
        &self,
        id: NodeId,
        error: ExplorerError,
        disabled: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(SharedString::from(format!("explorer-error-{}", id.0)))
            .role(gpui::Role::Alert)
            .flex()
            .flex_wrap()
            .items_end()
            .gap(m.px(4.0))
            .px(m.px(10.0))
            .py(m.px(6.0))
            .text_color(t.text_muted)
            .child(div().child(error.message()))
            .child(
                button(SharedString::from(format!("explorer-retry-{}", id.0)))
                    .plain()
                    .label("Tentar novamente")
                    .text(12.0, 400.0)
                    .foreground(t.text_muted)
                    .disabled(disabled)
                    .on_click(cx.listener(|this, _, _, cx| this.explorer_refresh(cx))),
            )
            .into_any_element()
    }

    /// The trace's view of the Explorer: names, levels and kinds only, never a path.
    pub(crate) fn trace_explorer(&self) -> serde_json::Value {
        let session = &self.explorer.session;
        let rows = tree::rows(session);
        let focus = tree::focused(&rows, session.focus())
            .and_then(|id| rows.iter().find(|row| row.node.id == id))
            .map(|row| row.node.name.clone());
        serde_json::json!({
            "rows": rows
                .iter()
                .map(|row| serde_json::json!([
                    row.node.name,
                    row.level,
                    row.node.kind.as_str(),
                    session.is_expanded(row.node.id),
                ]))
                .collect::<Vec<_>>(),
            "focus": focus,
            "error": session.error(),
            "notice": session.mutation_notice(),
            "busy": self.explorer.busy,
            "git": self.explorer.has_git,
        })
    }

    /// The trace's view of the remembered project: the preference, the remembered folder's
    /// name (never its path), the metadata error and the notice.
    pub(crate) fn trace_workspace(&self) -> serde_json::Value {
        self.explorer
            .workspace
            .as_ref()
            .map_or(serde_json::Value::Null, |status| {
                serde_json::json!({
                    "remember": status.remember,
                    "recovery": status.recovery.as_ref().map(|r| r.name.as_str()),
                    // The remembered tabs and drafts the popover counts (never a name).
                    "tabs": status.recovery.as_ref().map(|r| r.tabs),
                    "unsaved": status.recovery.as_ref().map(|r| r.unsaved),
                    "error": status.error.is_some(),
                    "notice": status.notice,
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
        let field = self.explorer.form_field.read(cx);
        let name = field.text().to_owned();
        let focused = field.is_focused(window);
        let message = write::form_message(operation, &form.original, &name);
        let valid = write::form_valid(operation, &form.original, &name);
        let submitting = form.submitting;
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
            .child(div().whitespace_normal().child(format!(
                "{}{}",
                operation.location(),
                form.path
            )))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(m.px(4.8))
                    .child(operation.field())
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
                        .role(gpui::Role::Status)
                        .whitespace_normal()
                        .child(message),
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
                    "Cancelar",
                    DialogButtonKind::Secondary,
                )
                .disabled(submitting)
                .on_click(cx.listener(|this, _, window, cx| this.explorer_form_close(window, cx))),
            )
            .child(
                dialog_button(
                    "explorer-name-submit",
                    operation.submit(),
                    DialogButtonKind::Primary,
                )
                .disabled(self.explorer_disabled() || !valid)
                .on_click(cx.listener(|this, _, _, cx| this.explorer_form_submit(cx))),
            );
        let focus = gpui::Focusable::focus_handle(self.explorer.form_field.read(cx), cx);
        Some(
            // The dialog passes its title and close label through the translator.
            dialog("explorer-name-dialog", crate::i18n::t(operation.title()))
                .close_label(crate::i18n::t("Fechar"))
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
    cell: std::rc::Rc<std::cell::Cell<Option<(f32, usize)>>>,
    m: Metrics,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, _| {
            let run = |len| gpui::TextRun {
                len,
                font: gpui::Font {
                    family: geppui::UI_FONT.into(),
                    features: gpui::FontFeatures::default(),
                    fallbacks: None,
                    weight: gpui::FontWeight::NORMAL,
                    style: gpui::FontStyle::Normal,
                },
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let size = m.px(11.0);
            let width = bounds.size.width;
            let text = window.text_system();
            let button = f32::from(
                text.shape_line("Atualizar".into(), size, &[run(9)], None)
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
