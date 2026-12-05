//! "Alterações Git": one
//! memory-only session per window, shown by GeppIO Code's Git activity, the
//! `host:git-changes` widget and the floating window, plus the comparison dialog, the
//! Explorer's Git line and badges and the context bar chips.
//!
//! - Every Git operation runs off the UI thread through [`git_fs::run`] with the store, the
//!   root's path and frozen chain, and a cancellation flag that flips when the root changes.
//!   One runs at a time; a result is applied only while its root and generation are current.
//! - Queries run when a project opens, on "Atualizar", after a confirmed index action, and
//!   after the disk changed through the app (an Explorer refresh or write, a document save);
//!   they wait for the Explorer, the documents and Edit. There is no watcher or polling.
//! - An index action whose outcome is uncertain holds every automatic query until the next
//!   explicit refresh.
//! - The floating window keeps its position only while open (it is kept in the
//!   shell, not in `workbench.json`).
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use geppio_core::apps::code::GitMode;
use geppio_core::explorer::NodeId;
use geppio_core::git::diff::{self, DiffLine, SideBySide};
use geppio_core::git::history::{Detail, Page};
use geppio_core::git::labels::{self, Layer};
use geppio_core::git::limits::{
    HISTORY_COMMITS, HISTORY_FILES, HISTORY_PAGE, HISTORY_PAGE_BYTES, HISTORY_RETAINED_BYTES, TEXT,
};
use geppio_core::git::{self, GitComparison, GitError, GitFailure, GitStatus};
use geppui::{
    Accessible, AutomationId, Metrics, Theme, ThemeName, button, css_weight, dialog, icon, titled,
};
use gpui::{
    AnyElement, Context, Div, FocusHandle, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px, uniform_list,
};

use crate::git_fs::{self, GitStore, Reply, Request, Root};
use crate::{i18n::Msg, workbench::Workbench};

/// Where a Git panel is shown; each keeps its own list scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// GeppIO Code's Git activity (with "Abrir Git em janela").
    Activity,
    /// The `host:git-changes` widget (a frame, a peek copy or maximized).
    Widget,
    /// The floating window.
    Window,
}

impl Surface {
    fn key(self) -> &'static str {
        match self {
            Surface::Activity => "code",
            Surface::Widget => "widget",
            Surface::Window => "window",
        }
    }
    fn index(self) -> usize {
        self as usize
    }
}

/// What changed on disk through the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskChange {
    /// An Explorer refresh, a listing failure or a document save: status only.
    Saved,
    /// An Explorer write: status and history.
    Written,
}

/// The comparison dialog's content.
pub struct Shown {
    pub comparison: GitComparison,
    pub diff: Rc<SideBySide>,
    /// The same comparison as one inline editor (under the width breakpoint).
    pub inline: Rc<Vec<diff::InlineLine>>,
    /// The widest line, in columns after tab expansion (the horizontal scroll's extent).
    pub widest: usize,
}

impl Shown {
    pub fn new(comparison: GitComparison, diff: SideBySide) -> Self {
        let columns = |line: &DiffLine| expand_tabs(&line.text, 0).1;
        let widest = diff
            .rows
            .iter()
            .flat_map(|row| row.left.iter().chain(row.right.iter()))
            .map(columns)
            .max()
            .unwrap_or(0);
        Self {
            inline: Rc::new(diff::inline(&diff)),
            diff: Rc::new(diff),
            comparison,
            widest,
        }
    }
}

/// Consolas' advance at the comparison's 14px (1126/2048 em), CSS px.
const DIFF_ADVANCE: f32 = 14.0 * 1126.0 / 2048.0;
/// Columns of scroll allowed beyond the last column.
const DIFF_BEYOND: usize = 4;
/// The horizontal scrollbar's height.
const DIFF_HSCROLL: f32 = 12.0;

/// The session (`GitSession`) and its host-side store.
pub struct GitUi {
    store: Option<GitStore>,
    pub root: Option<NodeId>,
    pub status: Option<GitStatus>,
    pub comparison: Option<Shown>,
    pub busy: bool,
    pub interactive: bool,
    pub error: Option<String>,
    pub code: Option<GitError>,
    pub mode: GitMode,
    pub history: Option<Page>,
    pub commit: Option<Detail>,
    pub history_error: Option<String>,
    generation: u64,
    pending: bool,
    requires_refresh: bool,
    history_generation: u64,
    pending_history: bool,
    reading_history: bool,
    running: bool,
    /// "Preparar" or "Despreparar" is running (`indexWriting`), and since when.
    writing: bool,
    writing_since: Option<Instant>,
    cancel: Arc<AtomicBool>,
    /// The comparison's opener and whether it was inside the floating window.
    trigger: Option<(SharedString, bool)>,
    scrolls: [ScrollHandle; 3],
    /// The comparison's rows (a fresh handle per comparison).
    diff_scroll: gpui::UniformListScrollHandle,
    /// The comparison's horizontal scroll (CSS px, both editors in sync), whether
    /// the pointer is over it, and a slider drag (the side, the pointer's x and the offset when
    /// it began).
    diff_left: f32,
    diff_hover: bool,
    diff_drag: Option<(usize, f32, f32)>,
}

impl Drop for GitUi {
    /// A closing window stops the running read. A started index write ignores this: it has
    /// its own bound and its job survives the app (`git_fs::WRITE_BOUND`).
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Default for GitUi {
    fn default() -> Self {
        Self::new()
    }
}

impl GitUi {
    pub fn new() -> Self {
        git_fs::note_start();
        Self {
            store: Some(GitStore::new()),
            root: None,
            status: None,
            comparison: None,
            busy: false,
            interactive: false,
            error: None,
            code: None,
            mode: GitMode::Changes,
            history: None,
            commit: None,
            history_error: None,
            generation: 0,
            pending: false,
            requires_refresh: false,
            history_generation: 0,
            pending_history: false,
            reading_history: false,
            running: false,
            writing: false,
            writing_since: None,
            cancel: Arc::new(AtomicBool::new(false)),
            trigger: None,
            scrolls: Default::default(),
            diff_scroll: gpui::UniformListScrollHandle::new(),
            diff_left: 0.0,
            diff_hover: false,
            diff_drag: None,
        }
    }

    /// An index action is running: the Explorer and the documents wait (`indexWriting`).
    pub fn index_writing(&self) -> bool {
        self.running && self.writing
    }

    /// A closing window has waited for the index action as long as it may: the operation's
    /// deadline plus the write's own bound and a margin.
    pub fn write_wait_over(&self) -> bool {
        let bound = Duration::from_millis(geppio_core::git::limits::TIMEOUT_MS)
            + git_fs::WRITE_BOUND
            + Duration::from_secs(5);
        self.writing_since
            .is_none_or(|since| since.elapsed() > bound)
    }

    /// Stops the running operation (the window is closing or the grant goes): its result
    /// is dropped and a pending index write that has not started never starts.
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.cancel = Arc::new(AtomicBool::new(false));
    }

    /// The status of `root` (a snapshot always belongs to the session's root).
    pub fn status_of(&self, root: Option<NodeId>) -> Option<&GitStatus> {
        self.status
            .as_ref()
            .filter(|_| root.is_some() && self.root == root)
    }

    fn clear_history(&mut self) {
        self.history = None;
        self.commit = None;
        self.history_error = None;
    }
}

/// The diff colours: removed and inserted line and character backgrounds, painted over
/// the editor background.
struct DiffColors {
    background: Hsla,
    text: Hsla,
    number: Hsla,
    active_number: Hsla,
    current_line: Hsla,
    removed_line: Hsla,
    removed_text: Hsla,
    inserted_line: Hsla,
    inserted_text: Hsla,
    indicator: Hsla,
    edge: Hsla,
    shadow: Hsla,
    /// The border around an escaped invisible character.
    escape: Hsla,
}

fn rgb(value: u32) -> Hsla {
    gpui::rgb(value).into()
}

impl DiffColors {
    fn of(name: ThemeName) -> Self {
        let base = geppui::editor::EditorColors::standard(name);
        match name {
            ThemeName::Dark => Self {
                background: base.background,
                text: base.text,
                number: base.line_number,
                active_number: base.active_line_number,
                current_line: rgb(0x282828),
                removed_line: rgb(0x4b1818),
                removed_text: rgb(0x6f1313),
                inserted_line: rgb(0x373d29),
                inserted_text: rgb(0x4b5a2a),
                indicator: rgb(0x838383),
                edge: rgb(0x2d2d2d),
                shadow: rgb(0x0d0d0d),
                escape: rgb(0xcca700),
            },
            ThemeName::Light => Self {
                background: base.background,
                text: base.text,
                number: base.line_number,
                active_number: base.active_line_number,
                current_line: rgb(0xeeeeee),
                removed_line: rgb(0xffcccb),
                removed_text: rgb(0xffa3a2),
                inserted_line: rgb(0xebf1dc),
                inserted_text: rgb(0xd7e8b0),
                indicator: rgb(0x939392),
                edge: rgb(0xececeb),
                shadow: rgb(0xebebeb),
                escape: rgb(0xcea33d),
            },
        }
    }
}

/// Expands tabs to 4-column stops from `column`; returns the text and the column
/// after it.
fn expand_tabs(text: &str, column: usize) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut col = column;
    for c in text.chars() {
        if c == '\t' {
            let next = (col / 4 + 1) * 4;
            out.extend(std::iter::repeat_n(' ', next - col));
            col = next;
        } else {
            out.push(c);
            col += 1;
        }
    }
    (out, col)
}

/// A focusable plain button (`.ui-button`) with custom content: a button role, the
/// registered focus of `id` (so focus can return to it) and the focus ring.
fn plain_control(
    id: SharedString,
    disabled: bool,
    t: Theme,
    cx: &mut Context<Workbench>,
) -> gpui::Stateful<Div> {
    let ring = t.ring;
    let focus: FocusHandle = geppui::button::registered_focus(&id, cx);
    div()
        .automation_id(id)
        .accessible_role(gpui::Role::Button)
        .when(!disabled, |el| el.track_focus(&focus).cursor_pointer())
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(px(0.0), px(0.0), ring).spread_radius(px(2.0)),
            ])
        })
        .when(disabled, |el| el.opacity(0.5))
}

impl Workbench {
    // ---- session ---------------------------------------------------------------------------

    /// The Explorer's root changed, or the disk changed through the app (`sync`).
    pub(crate) fn git_sync(&mut self, disk: Option<DiskChange>, cx: &mut Context<Self>) {
        let root = self.explorer.session.root().map(|root| root.id);
        let git = &mut self.git;
        if root != git.root {
            // The previous root's work stops and its results are dropped.
            git.cancel();
            if let Some(store) = git.store.as_mut() {
                store.revoke();
            }
            git.history_generation += 1;
            git.pending_history = false;
            git.clear_history();
            git.requires_refresh = false;
            git.generation += 1;
            git.pending = root.is_some();
            git.root = root;
            git.status = None;
            git.comparison = None;
            git.busy = git.running;
            git.error = None;
            git.code = None;
            if git.mode == GitMode::History && root.is_some() {
                git.pending_history = true;
            }
        } else if let (Some(change), Some(_)) = (disk, root) {
            if change == DiskChange::Written {
                git.history_generation += 1;
                git.pending_history = git.mode == GitMode::History;
                git.clear_history();
                if git.mode == GitMode::History {
                    git.comparison = None;
                }
            }
            git.generation += 1;
            git.pending = true;
            git.status = None;
            if git.mode == GitMode::Changes {
                git.comparison = None;
            }
            git.busy = git.running;
            if !git.requires_refresh {
                git.error = None;
                git.code = None;
            }
        }
        self.git_drain(cx);
        cx.notify();
    }

    /// Whether a deferred query could start now (checked every frame).
    pub(crate) fn git_wants_drain(&self) -> bool {
        let git = &self.git;
        git.root.is_some()
            && !git.running
            && git.comparison.is_none()
            && ((git.pending && !git.requires_refresh)
                || (git.pending_history && git.mode == GitMode::History))
            && self.git_free()
    }

    /// Nothing else holds the disk: no Explorer or document operation, no Edit.
    fn git_free(&self) -> bool {
        !self.explorer.busy
            && !self.documents.busy
            && !self.editing()
            && self.explorer.root_descriptor().is_some()
    }

    /// `drain`: the next deferred history page or status query.
    pub(crate) fn git_drain(&mut self, cx: &mut Context<Self>) {
        if self.git.running || self.git.comparison.is_some() || !self.git_free() {
            return;
        }
        if self.git.root.is_some() && self.git.pending_history && self.git.mode == GitMode::History
        {
            self.git.pending_history = false;
            self.git_history_read(Request::History, cx);
            return;
        }
        if !self.git.pending || self.git.requires_refresh {
            return;
        }
        self.git.pending = false;
        self.git_query(None, cx);
    }

    /// "Atualizar Git" and the Explorer's "Atualizar" (`refresh`).
    pub(crate) fn git_refresh(&mut self, cx: &mut Context<Self>) {
        if self.git.root.is_none() || self.editing() {
            return;
        }
        let git = &mut self.git;
        git.requires_refresh = false;
        git.generation += 1;
        git.pending = true;
        git.status = None;
        git.comparison = None;
        git.error = None;
        git.code = None;
        self.git_drain(cx);
        cx.notify();
    }

    /// "Atualizar histórico" (`refreshHistory`).
    fn git_refresh_history(&mut self, cx: &mut Context<Self>) {
        let git = &self.git;
        if git.root.is_none() || git.mode != GitMode::History || self.editing() || git.busy {
            return;
        }
        let git = &mut self.git;
        git.history_generation += 1;
        git.pending_history = true;
        git.clear_history();
        self.git_drain(cx);
        cx.notify();
    }

    /// "Alterações" / "Histórico" (`setMode`).
    fn git_set_mode(&mut self, mode: GitMode, cx: &mut Context<Self>) {
        let git = &self.git;
        if git.mode == mode || self.editing() || git.interactive || git.comparison.is_some() {
            return;
        }
        let git = &mut self.git;
        git.mode = mode;
        if mode == GitMode::History
            && git.history.is_none()
            && git.history_error.is_none()
            && !git.reading_history
        {
            git.pending_history = true;
        } else if mode == GitMode::Changes {
            git.pending_history = false;
        }
        self.git_drain(cx);
        cx.notify();
    }

    /// A changed file's row (`compare`): HEAD → disk, or a historical file.
    fn git_compare(
        &mut self,
        id: u64,
        trigger: SharedString,
        from_window: bool,
        cx: &mut Context<Self>,
    ) {
        self.git.trigger = Some((trigger, from_window));
        if self.git.mode == GitMode::Changes {
            self.git_query(Some((id, None)), cx);
            return;
        }
        let (Some(history), Some(commit)) = (&self.git.history, &self.git.commit) else {
            return;
        };
        if !commit.files.iter().any(|f| f.id == id) {
            return;
        }
        let request = Request::HistoryCompare {
            snapshot: history.snapshot,
            commit: commit.id,
            file: id,
        };
        self.git_history_read(request, cx);
    }

    /// "Preparar" / "Despreparar" (`mutate`).
    fn git_mutate(&mut self, stage: bool, id: u64, cx: &mut Context<Self>) {
        if self.git.mode == GitMode::Changes {
            self.git_query(Some((id, Some(stage))), cx);
        }
    }

    /// "Carregar mais commits" (`moreHistory`).
    fn git_more_history(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &self.git.history else {
            return;
        };
        let Some(cursor) = history.cursor else {
            return;
        };
        let request = Request::HistoryPage {
            snapshot: history.snapshot,
            cursor,
        };
        self.git_history_read(request, cx);
    }

    /// A history entry (`selectCommit`).
    fn git_select_commit(&mut self, id: u64, cx: &mut Context<Self>) {
        let git = &self.git;
        let Some(history) = &git.history else {
            return;
        };
        if !history.commits.iter().any(|c| c.id == id)
            || git.busy
            || self.editing()
            || git.mode != GitMode::History
        {
            return;
        }
        let snapshot = history.snapshot;
        self.git.commit = None;
        self.git_history_read(
            Request::HistoryCommit {
                snapshot,
                commit: id,
            },
            cx,
        );
    }

    /// The root an operation works on: the Explorer's root path and frozen chain.
    fn git_root(&self) -> Option<Root> {
        let id = self.git.root?;
        let (path, chain) = self.explorer.root_descriptor()?;
        (self.explorer.session.root().map(|r| r.id) == Some(id)).then_some(Root { id, path, chain })
    }

    /// `query`: the status, a comparison (`id`) or an index action (`id`, stage?).
    fn git_query(&mut self, target: Option<(u64, Option<bool>)>, cx: &mut Context<Self>) {
        if self.git.running || self.editing() || self.git.requires_refresh {
            return;
        }
        let Some(root) = self.git_root() else {
            return;
        };
        let Some(mut store) = self.git.store.take() else {
            return;
        };
        let git = &mut self.git;
        let generation = git.generation;
        git.running = true;
        git.writing = matches!(target, Some((_, Some(_))));
        git.writing_since = git.writing.then(Instant::now);
        git.busy = true;
        git.interactive = target.is_some();
        git.error = None;
        git.code = None;
        git.comparison = None;
        if target.is_none() {
            git.status = None;
        }
        let request = match target {
            None => Request::Status,
            Some((id, None)) => Request::Compare(id),
            Some((id, Some(true))) => Request::Stage(id),
            Some((id, Some(false))) => Request::Unstage(id),
        };
        let cancel = git.cancel.clone();
        let task = cx.background_executor().spawn(async move {
            let result = git_fs::run(&mut store, request, &root, &cancel);
            let diff = match &result {
                Ok(Reply::Comparison(c)) => Some(diff::side_by_side(
                    &c.original,
                    &c.modified,
                    Some(Instant::now() + Duration::from_secs(5)),
                )),
                _ => None,
            };
            // A confirmed index action is followed by the fresh status.
            let refreshed = matches!(result, Ok(Reply::Mutated))
                .then(|| git_fs::run(&mut store, Request::Status, &root, &cancel));
            (store, root, result, diff, refreshed)
        });
        cx.spawn(async move |this, cx| {
            let (store, root, result, diff, refreshed) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.git_query_done(
                    store, root, request, generation, result, diff, refreshed, cx,
                )
            });
        })
        .detach();
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn git_query_done(
        &mut self,
        mut store: GitStore,
        root: Root,
        request: Request,
        generation: u64,
        result: Result<Reply, GitFailure>,
        diff: Option<SideBySide>,
        refreshed: Option<Result<Reply, GitFailure>>,
        cx: &mut Context<Self>,
    ) {
        let git = &mut self.git;
        if git.root != Some(root.id) {
            store.revoke();
        }
        git.store = Some(store);
        git.running = false;
        git.writing = false;
        git.writing_since = None;
        git.busy = false;
        git.interactive = false;
        let mutation = matches!(request, Request::Stage(_) | Request::Unstage(_));
        let current = git.root == Some(root.id) && (generation == git.generation || mutation);
        if current {
            match &result {
                Err(failure) => {
                    if failure.kind == GitError::Uncertain {
                        git.requires_refresh = true;
                        git.pending = false;
                    }
                    git.error = Some(failure.message().to_owned());
                    git.code = Some(failure.kind);
                    if matches!(failure.kind, GitError::Stale | GitError::Uncertain) {
                        git.status = None;
                    }
                }
                Ok(reply) if generation == git.generation => match reply {
                    Reply::Status(status) => git.status = Some(status.clone()),
                    Reply::Comparison(comparison) => {
                        git.comparison = diff.map(|diff| Shown::new(comparison.clone(), diff));
                    }
                    _ => git.comparison = None,
                },
                Ok(_) => {}
            }
            if matches!(result, Ok(Reply::Mutated)) {
                git.status = None;
                match refreshed {
                    Some(Ok(Reply::Status(status))) if generation == git.generation => {
                        git.status = Some(status);
                    }
                    Some(Err(failure)) => {
                        git.requires_refresh = true;
                        git.pending = false;
                        git.code = Some(failure.kind);
                        git.error = Some(format!(
                            "Índice atualizado; a nova consulta falhou. Atualize para conferir. {}",
                            failure.message()
                        ));
                    }
                    _ => {}
                }
            }
        }
        if self.git.comparison.is_none() {
            self.git.trigger = None;
        } else {
            self.git.diff_scroll = gpui::UniformListScrollHandle::new();
            self.git.diff_left = 0.0;
            self.git.diff_drag = None;
        }
        // A window close that waited for the index write goes on.
        self.explorer_resume_close(cx);
        self.git_drain(cx);
        cx.notify();
    }

    /// `historyRead`: one history request; a comparison request is interactive.
    fn git_history_read(&mut self, request: Request, cx: &mut Context<Self>) {
        let git = &self.git;
        if git.root.is_none() || git.mode != GitMode::History || git.running || self.editing() {
            return;
        }
        let Some(root) = self.git_root() else {
            return;
        };
        let Some(mut store) = self.git.store.take() else {
            return;
        };
        let git = &mut self.git;
        let generation = git.history_generation;
        git.running = true;
        git.reading_history = true;
        git.busy = true;
        git.interactive = matches!(request, Request::HistoryCompare { .. });
        git.history_error = None;
        let cancel = git.cancel.clone();
        let task = cx.background_executor().spawn(async move {
            let result = git_fs::run(&mut store, request, &root, &cancel);
            let diff = match &result {
                Ok(Reply::Comparison(c)) => Some(diff::side_by_side(
                    &c.original,
                    &c.modified,
                    Some(Instant::now() + Duration::from_secs(5)),
                )),
                _ => None,
            };
            (store, root, result, diff)
        });
        cx.spawn(async move |this, cx| {
            let (store, root, result, diff) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.git_history_done(store, root, request, generation, result, diff, cx)
            });
        })
        .detach();
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn git_history_done(
        &mut self,
        mut store: GitStore,
        root: Root,
        request: Request,
        generation: u64,
        result: Result<Reply, GitFailure>,
        diff: Option<SideBySide>,
        cx: &mut Context<Self>,
    ) {
        let editing = self.editing();
        let git = &mut self.git;
        if git.root != Some(root.id) {
            store.revoke();
        }
        git.store = Some(store);
        git.running = false;
        git.reading_history = false;
        git.busy = false;
        git.interactive = false;
        if generation == git.history_generation && git.root == Some(root.id) && !editing {
            match result {
                Ok(Reply::Page(page)) => {
                    let previous = match request {
                        Request::HistoryPage { .. } => git.history.clone(),
                        _ => None,
                    };
                    accept_page(git, page, previous);
                }
                Ok(Reply::Commit(detail)) => {
                    let history_bytes = git.history.as_ref().map_or(0, Page::bytes);
                    if detail.files.len() > HISTORY_FILES
                        || detail.bytes() + history_bytes > HISTORY_RETAINED_BYTES
                    {
                        git.history_error =
                            Some("O detalhe do commit excede o limite de histórico.".to_owned());
                    } else {
                        git.commit = Some(detail);
                    }
                }
                Ok(Reply::Comparison(comparison)) => {
                    let too_long = |s: &str| s.len() > TEXT || s.encode_utf16().count() > TEXT;
                    let retained = comparison.original.len()
                        + comparison.modified.len()
                        + git.commit.as_ref().map_or(0, Detail::bytes)
                        + git.history.as_ref().map_or(0, Page::bytes);
                    if too_long(&comparison.original)
                        || too_long(&comparison.modified)
                        || retained > HISTORY_RETAINED_BYTES
                    {
                        git.history_error = Some(
                            "A comparação excede o limite de texto ou de retenção do histórico."
                                .to_owned(),
                        );
                    } else if let Some(diff) = diff {
                        git.comparison = Some(Shown::new(comparison, diff));
                        git.diff_scroll = gpui::UniformListScrollHandle::new();
                        git.diff_left = 0.0;
                        git.diff_drag = None;
                    }
                }
                Ok(_) => {}
                Err(failure) => {
                    if failure.kind == GitError::Stale {
                        git.clear_history();
                    }
                    git.history_error = Some(failure.message().to_owned());
                }
            }
        }
        self.git_drain(cx);
        cx.notify();
    }

    /// Closes the comparison (`close`) and gives focus back to its opener, else to the
    /// floating window's close button, else to the fallback control.
    pub(crate) fn git_close_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git.comparison = None;
        let trigger = self.git.trigger.take();
        let handle = match &trigger {
            Some((id, from_window)) => {
                if self.git_trigger_alive(id) {
                    Some(geppui::button::registered_focus(id, cx))
                } else if *from_window && self.floating.is_open(crate::floating::Kind::Git) {
                    Some(geppui::button::registered_focus(
                        &SharedString::from("git-window-close"),
                        cx,
                    ))
                } else {
                    Some(self.floating_fallback(crate::floating::Kind::Git, cx))
                }
            }
            None => None,
        };
        if let Some(handle) = handle {
            window.focus(&handle, cx);
        }
        self.git_drain(cx);
        cx.notify();
    }

    /// Whether the control `id` is still shown and enabled.
    fn git_trigger_alive(&self, id: &str) -> bool {
        let git = &self.git;
        if git.busy || self.editing() {
            return false;
        }
        let token = id.rsplit('-').next().and_then(|t| t.parse::<u64>().ok());
        let Some(token) = token else {
            return false;
        };
        match git.mode {
            GitMode::Changes => git
                .status
                .as_ref()
                .is_some_and(|s| s.changes.iter().any(|c| c.id == token)),
            GitMode::History => git
                .commit
                .as_ref()
                .is_some_and(|c| c.files.iter().any(|f| f.id == token)),
        }
    }

    /// Keys while the comparison is open: Escape closes it; the rest (Ctrl+S included)
    /// stays inside the read-only dialog. Returns whether the key was taken.
    pub(crate) fn git_comparison_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.git.comparison.is_none() {
            return false;
        }
        if event.keystroke.key == "escape" {
            self.git_close_comparison(window, cx);
        }
        true
    }

    // ---- rendering -------------------------------------------------------------------------

    /// One `.git-changes` panel. `interactive` is false for a second copy painted in the same
    /// frame; `locked` is Edit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn git_panel(
        &self,
        surface: Surface,
        interactive: bool,
        locked: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let git = &self.git;
        let locked = locked || self.editing();
        let live = interactive && !locked;
        let history = git.mode == GitMode::History;
        let key = surface.key();
        let id = |name: &str| SharedString::from(format!("git-{key}-{name}"));
        let name = git.status.as_ref().map_or_else(
            || SharedString::from("Git"),
            |s| SharedString::from(s.name.clone()),
        );
        let refresh_disabled = git.root.is_none() || git.busy || locked || !interactive;
        let header = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(m.px(6.0))
            .child(titled(
                div()
                    .id(id("name"))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_weight(css_weight(700.0))
                    .child(name.clone()),
                id("name"),
                git.status.as_ref().map(|_| name.clone()),
            ))
            .child(
                button(id("refresh"))
                    .label(if history {
                        "Atualizar histórico"
                    } else {
                        "Atualizar Git"
                    })
                    .text(12.0, 400.0)
                    .disabled(refresh_disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.git.mode == GitMode::History {
                            this.git_refresh_history(cx);
                        } else {
                            this.git_refresh(cx);
                        }
                    })),
            )
            .when(surface == Surface::Activity, |el| {
                el.child(
                    button("code-git-window")
                        .label(git::OPEN_WINDOW)
                        .text(12.0, 400.0)
                        .disabled(!interactive)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let opener = geppui::button::registered_focus(
                                &SharedString::from("code-git-window"),
                                cx,
                            );
                            this.floating_open(crate::floating::Kind::Git, Some(opener), cx)
                        })),
                )
            });
        let modes_disabled = git.interactive || locked || !interactive;
        let mode_button = |name: &'static str, label: &'static str, mode: GitMode| {
            let pressed = git.mode == mode;
            div()
                .relative()
                .child(
                    button(id(name))
                        .plain()
                        .label(label)
                        .text(12.0, if pressed { 650.0 } else { 400.0 })
                        .pressed(pressed)
                        .disabled(modes_disabled)
                        .on_click(cx.listener(move |this, _, _, cx| this.git_set_mode(mode, cx))),
                )
                .when(pressed, |el| {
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
        };
        let modes = div()
            .id(id("modes"))
            .accessible(gpui::Role::Group, "Conteúdo Git")
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(m.px(4.0))
            .child(mode_button("changes", "Alterações", GitMode::Changes))
            .child(mode_button("history", "Histórico", GitMode::History));
        let note = |text: SharedString| {
            div()
                .flex_none()
                .text_size(m.px(11.0))
                .line_height(m.px(15.0))
                .opacity(0.8)
                .child(text)
        };
        let mut panel = div()
            .id(id("panel"))
            .accessible(gpui::Role::Region, git::TITLE)
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .p(m.px(10.0))
            .gap(m.px(8.0))
            .text_size(m.px(12.0))
            .line_height(m.px(16.0))
            .text_color(t.text)
            .child(header)
            .child(modes);
        if git.root.is_none() {
            panel = panel.child(div().flex_none().child(labels::NO_ROOT));
        }
        if git.busy {
            panel = panel.child(
                div()
                    .id(id("busy"))
                    .accessible_role(gpui::Role::Status)
                    .flex_none()
                    .child(labels::QUERYING),
            );
        }
        if let Some(error) = git
            .error
            .as_ref()
            .filter(|_| !history || git.requires_refresh)
        {
            panel = panel.child(
                div()
                    .id(id("error"))
                    .accessible_role(gpui::Role::Alert)
                    .flex_none()
                    .child(SharedString::from(error.clone())),
            );
        }
        let scroll = &git.scrolls[surface.index()];
        if history && git.root.is_some() {
            panel = panel.child(note(labels::HISTORY_POLICY.into()));
            if let Some(error) = &git.history_error {
                panel = panel.child(
                    div()
                        .id(id("history-error"))
                        .accessible_role(gpui::Role::Alert)
                        .flex_none()
                        .child(SharedString::from(error.clone())),
                );
            }
            if let Some(page) = &git.history {
                if page.detached {
                    panel = panel.child(div().flex_none().child("HEAD destacado."));
                }
                if page.unborn {
                    panel = panel.child(
                        div()
                            .flex_none()
                            .child("O repositório ainda não tem commits."),
                    );
                } else {
                    let list = self.git_history_list(surface, page, live, m, t, cx);
                    panel = panel.child(
                        div().flex_1().min_h_0().child(
                            geppui::scroll_area(id("history-scroll"), scroll)
                                .thin()
                                .locked(!interactive)
                                .child(list),
                        ),
                    );
                }
            }
        }
        if !history && let Some(status) = &git.status {
            panel = panel
                .child(
                    div()
                        .flex_none()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(status.branch.clone())),
                )
                .child(note(labels::CHANGES_POLICY.into()));
            let mut list = div().flex().flex_col();
            if status.changes.is_empty() {
                list = list.child(div().child(labels::CLEAN));
            }
            for (title, layer, members) in labels::groups(&status.changes) {
                if members.is_empty() {
                    continue;
                }
                list = list.child(self.git_group(surface, title, layer, &members, live, m, t, cx));
            }
            panel = panel.child(
                div().flex_1().min_h_0().child(
                    geppui::scroll_area(id("scroll"), scroll)
                        .thin()
                        .locked(!interactive)
                        .child(list),
                ),
            );
        }
        panel.into_any_element()
    }

    /// One `.git-group`: its heading and rows (name, label, action).
    #[allow(clippy::too_many_arguments)]
    fn git_group(
        &self,
        surface: Surface,
        title: &str,
        layer: Layer,
        members: &[&git::GitChange],
        live: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let git = &self.git;
        let key = surface.key();
        let disabled = git.busy || !live;
        let layer_key = match layer {
            Layer::Index => "index",
            Layer::Working => "working",
        };
        let mut group = div().flex().flex_col().child(
            div()
                .id(SharedString::from(format!(
                    "git-{key}-group-{layer_key}-{title}"
                )))
                .mt(m.px(10.0))
                .mb(m.px(4.0))
                .accessible_role(gpui::Role::Heading)
                .child(format!("{title} ({})", members.len())),
        );
        for change in members {
            let file_id = SharedString::from(format!("git-{key}-file-{layer_key}-{}", change.id));
            let action_id =
                SharedString::from(format!("git-{key}-action-{layer_key}-{}", change.id));
            let allowed = match layer {
                Layer::Index => change.unstage,
                Layer::Working => change.stage,
            };
            let label = labels::action_label(layer);
            let tip = change.action_reason.unwrap_or(labels::action_title(layer));
            let (id, trigger) = (change.id, file_id.clone());
            let from_window = surface == Surface::Window;
            let file = plain_control(file_id.clone(), disabled, t, cx)
                .accessible_name(SharedString::from(change.name.clone()))
                .flex()
                .flex_1()
                .min_w_0()
                .gap(m.px(6.0))
                .justify_between()
                .py(m.px(6.0))
                .px(m.px(2.0))
                .when(!disabled, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.git_compare(id, trigger.clone(), from_window, cx)
                    }))
                })
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(change.name.clone())),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(m.px(10.0))
                        .line_height(m.px(13.0))
                        .opacity(0.75)
                        .child(labels::row_label(change, layer)),
                );
            let action_disabled = disabled || !allowed;
            let stage = layer == Layer::Working;
            let action = plain_control(action_id.clone(), action_disabled, t, cx)
                .accessible_name(SharedString::from(format!("{label} {}", change.name)))
                .flex_none()
                .p(m.px(4.0))
                .text_size(m.px(10.0))
                .line_height(m.px(13.0))
                .when(!action_disabled, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| this.git_mutate(stage, id, cx)))
                })
                .child(label);
            group = group.child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(m.px(4.0))
                    .child(titled(
                        file,
                        file_id,
                        Some(SharedString::from(labels::row_title(change))),
                    ))
                    .child(titled(action, action_id, Some(SharedString::from(tip)))),
            );
        }
        group
    }

    /// The history list (`History`): entries, the expanded commit, more and the limit.
    fn git_history_list(
        &self,
        surface: Surface,
        page: &Page,
        live: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let git = &self.git;
        let key = surface.key();
        let disabled = git.busy || !live;
        let from_window = surface == Surface::Window;
        let mut list = div().flex().flex_col();
        for entry in &page.commits {
            let entry_id = SharedString::from(format!("git-{key}-commit-{}", entry.id));
            let id = entry.id;
            let expanded = git.commit.as_ref().filter(|c| c.id == entry.id);
            let subject = if entry.subject.is_empty() {
                "Commit sem assunto".to_owned()
            } else {
                entry.subject.clone()
            };
            let row = plain_control(entry_id, disabled, t, cx)
                .accessible_expanded(expanded.is_some())
                .accessible_name(SharedString::from(format!("{} {subject}", entry.hash)))
                .w_full()
                .flex()
                .flex_col()
                .gap(m.px(2.0))
                .py(m.px(6.0))
                .px(m.px(2.0))
                .when(!disabled, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| this.git_select_commit(id, cx)))
                })
                // `<code>hash</code> subject` in one wrapping line of text.
                .child({
                    let text = format!("{} {subject}", entry.hash);
                    let run = |len: usize, family: &'static str| gpui::TextRun {
                        len,
                        font: gpui::font(family),
                        color: t.text,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let runs = vec![
                        run(entry.hash.len(), "Consolas"),
                        run(text.len() - entry.hash.len(), geppui::UI_FONT),
                    ];
                    div().child(gpui::StyledText::new(text).with_runs(runs))
                })
                .child(
                    div()
                        .text_size(m.px(10.0))
                        .line_height(m.px(13.0))
                        .opacity(0.8)
                        .child(SharedString::from(format!(
                            "{} · {}",
                            entry.author, entry.date
                        ))),
                );
            let mut item = div()
                .flex()
                .flex_col()
                .border_t(m.border(1.0))
                .border_color(t.border)
                .child(row);
            if let Some(detail) = expanded {
                let message = if detail.message.is_empty() {
                    "Commit sem mensagem.".to_owned()
                } else {
                    detail.message.trim_end_matches('\n').to_owned()
                };
                let mut section = div()
                    .id(SharedString::from(format!(
                        "git-{key}-detail-{}",
                        detail.id
                    )))
                    .accessible_role(gpui::Role::Region)
                    .accessible_name(SharedString::from(format!(
                        "Detalhes do commit {}",
                        detail.hash
                    )))
                    .flex()
                    .flex_col()
                    .gap(m.px(5.0))
                    .py(m.px(4.0))
                    .px(m.px(6.0))
                    .border_l(m.px(2.0))
                    .border_color(t.accent)
                    .child(div().whitespace_normal().child(SharedString::from(message)))
                    .child(div().child(detail.basis()));
                if let Some(parents) = detail.parents_line() {
                    section = section.child(div().child(SharedString::from(parents)));
                }
                section = section.child(
                    div()
                        .id(SharedString::from(format!("git-{key}-files-{}", detail.id)))
                        .accessible_role(gpui::Role::Heading)
                        .child(format!("Arquivos alterados ({})", detail.files.len())),
                );
                for file in &detail.files {
                    let file_id = SharedString::from(format!("git-{key}-history-file-{}", file.id));
                    let (fid, trigger) = (file.id, file_id.clone());
                    let status = geppio_core::git::labels::change_label(file.status)
                        .map_or_else(|| file.status.to_string(), str::to_owned);
                    let control = plain_control(file_id.clone(), disabled, t, cx)
                        .accessible_name(SharedString::from(file.name.clone()))
                        .w_full()
                        .flex()
                        .gap(m.px(6.0))
                        .justify_between()
                        .py(m.px(6.0))
                        .px(m.px(2.0))
                        .when(!disabled, |el| {
                            el.on_click(cx.listener(move |this, _, _, cx| {
                                this.git_compare(fid, trigger.clone(), from_window, cx)
                            }))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(file.name.clone())),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(m.px(10.0))
                                .line_height(m.px(13.0))
                                .opacity(0.75)
                                .child(status),
                        );
                    section = section.child(titled(
                        control,
                        file_id,
                        Some(SharedString::from(file.name.clone())),
                    ));
                }
                item = item.child(section);
            }
            list = list.child(item);
        }
        if page.cursor.is_some() {
            list = list.child(
                div().mt(m.px(6.0)).flex().child(
                    button(SharedString::from(format!("git-{key}-more")))
                        .label("Carregar mais commits")
                        .text(12.0, 400.0)
                        .disabled(disabled)
                        .on_click(cx.listener(|this, _, _, cx| this.git_more_history(cx))),
                ),
            );
        }
        if page.limited {
            list = list.child(
                div()
                    .id(SharedString::from(format!("git-{key}-limited")))
                    .accessible_role(gpui::Role::Status)
                    .child("O limite desta consulta foi atingido. Há histórico além dos commits exibidos."),
            );
        }
        list
    }

    /// The comparison dialog ("Comparação Git · {name}").
    pub(crate) fn git_comparison_dialog(
        &self,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shown = self.git.comparison.as_ref()?;
        let colors = DiffColors::of(t.name);
        let view = cx.entity().downgrade();
        let dismiss = move |window: &mut Window, cx: &mut gpui::App| {
            let _ = view.update(cx, |this, cx| this.git_close_comparison(window, cx));
        };
        let title = format!("Comparação Git · {}", shown.comparison.name);
        let rows = shown.diff.clone();
        let inline_rows = shown.inline.clone();
        // The host fills the dialog (1054px at its 1100px): the original editor, the
        // modified editor and a 13px overview column on the right, split 514 + 527 + 13.
        // Under the 900px breakpoint the comparison is one inline editor.
        let line_h = 19.0;
        // `.git-dialog { width: min(1100px, 92vw) }`.
        let dialog_w = 1100f32.min(self.viewport.0 as f32 * 0.92);
        let inner = dialog_w - 46.0;
        let inline = inner < diff::INLINE_BREAKPOINT;
        let left_w = ((inner - 13.0) / 2.0).floor() - 6.0;
        let right_w = inner - 13.0 - left_w;
        // Each editor's text area (x, width), CSS px, and how far it scrolls sideways.
        let areas: Vec<(f32, f32)> = if inline {
            vec![(INLINE_TEXT, inner - 14.0 - INLINE_TEXT)]
        } else {
            vec![
                (67.0, left_w - 1.0 - 67.0),
                (left_w + 61.0, right_w - 1.0 - 61.0),
            ]
        };
        let extent = (shown.widest + DIFF_BEYOND) as f32 * DIFF_ADVANCE;
        let max_left = areas
            .iter()
            .map(|(_, width)| (extent - width).max(0.0))
            .fold(0.0f32, f32::max);
        let offset = self.git.diff_left.clamp(0.0, max_left);
        let offsets: Vec<f32> = areas
            .iter()
            .map(|(_, width)| offset.min((extent - width).max(0.0)))
            .collect();
        let count = if inline {
            inline_rows.len()
        } else {
            rows.rows.len()
        };
        let render = {
            let rows = rows.clone();
            let inline_rows = inline_rows.clone();
            let offsets = offsets.clone();
            move |range: std::ops::Range<usize>, window: &mut Window, cx: &mut gpui::App| {
                let m = geppui::metrics(window, cx);
                let colors = DiffColors::of(geppui::theme(cx).name);
                range
                    .map(|i| {
                        if inline {
                            inline_row(&inline_rows[i], i, inner, offsets[0], &colors, m)
                                .into_any_element()
                        } else {
                            diff_row(
                                &rows.rows[i],
                                i,
                                (left_w, right_w),
                                (offsets[0], offsets[1]),
                                &colors,
                                m,
                            )
                            .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            }
        };
        let list = uniform_list("git-diff-rows", count, render)
            .size_full()
            .track_scroll(&self.git.diff_scroll);
        let host_h = 520.0_f32.min(self.viewport.1 as f32 * 0.65).max(180.0);
        // Horizontal sliders show while the pointer is over the comparison and a line is
        // wider than its editor (12px tall, at least 20px long).
        let sliders: Vec<(f32, f32, f32, f32)> = areas
            .iter()
            .zip(&offsets)
            .filter_map(|(&(x, width), &left)| {
                let (at, length) = geppio_core::terminal::scrollbar::slider(width, extent, left)?;
                Some((x, width, at, length))
            })
            .collect();
        let slider_color: Hsla = if t.name == ThemeName::Dark {
            gpui::rgba(0x79797966).into()
        } else {
            gpui::rgba(0x64646466).into()
        };
        let probe = {
            let view = cx.entity().downgrade();
            let areas = areas.clone();
            gpui::canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let m_scale = f32::from(bounds.size.height) / host_h;
                    let css_x = move |x: gpui::Pixels| f32::from(x - bounds.origin.x) / m_scale;
                    let view_wheel = view.clone();
                    window.on_mouse_event(move |e: &gpui::ScrollEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Capture || !bounds.contains(&e.position) {
                            return;
                        }
                        let delta = e.delta.pixel_delta(px(line_h * m_scale));
                        let dx = if f32::from(delta.x) != 0.0 {
                            -f32::from(delta.x)
                        } else if e.modifiers.shift {
                            -f32::from(delta.y)
                        } else {
                            return;
                        };
                        let _ = view_wheel.update(cx, |this, cx| {
                            this.git.diff_left = (this.git.diff_left.min(max_left) + dx / m_scale)
                                .clamp(0.0, max_left);
                            cx.notify();
                        });
                        cx.stop_propagation();
                    });
                    let view_move = view.clone();
                    let areas_move = areas.clone();
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Bubble {
                            return;
                        }
                        let hovered = bounds.contains(&e.position);
                        let _ = view_move.update(cx, |this, cx| {
                            if let Some((side, start, left)) = this.git.diff_drag {
                                if e.pressed_button != Some(gpui::MouseButton::Left) {
                                    this.git.diff_drag = None;
                                } else if let Some(&(_, width)) = areas_move.get(side) {
                                    let size = geppio_core::terminal::scrollbar::slider(
                                        width, extent, 0.0,
                                    )
                                    .map_or(width, |(_, size)| size);
                                    let ratio = (extent - width) / (width - size).max(1.0);
                                    this.git.diff_left = (left
                                        + (css_x(e.position.x) - start) * ratio)
                                        .clamp(0.0, max_left);
                                }
                                cx.notify();
                            } else if hovered != this.git.diff_hover {
                                this.git.diff_hover = hovered;
                                cx.notify();
                            }
                        });
                    });
                    let view_down = view.clone();
                    let areas_down = areas.clone();
                    window.on_mouse_event(move |e: &gpui::MouseDownEvent, phase, _, cx| {
                        if phase != gpui::DispatchPhase::Capture
                            || e.button != gpui::MouseButton::Left
                            || !bounds.contains(&e.position)
                        {
                            return;
                        }
                        let y = f32::from(e.position.y - bounds.origin.y) / m_scale;
                        if y < host_h - DIFF_HSCROLL {
                            return;
                        }
                        let x = css_x(e.position.x);
                        let Some(side) = areas_down
                            .iter()
                            .position(|&(ax, width)| (ax..ax + width).contains(&x))
                        else {
                            return;
                        };
                        let _ = view_down.update(cx, |this, cx| {
                            this.git.diff_drag = Some((side, x, this.git.diff_left.min(max_left)));
                            cx.notify();
                        });
                        cx.stop_propagation();
                    });
                    let view_up = view.clone();
                    window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Bubble
                            && e.button == gpui::MouseButton::Left
                        {
                            let _ = view_up.update(cx, |this, cx| {
                                if this.git.diff_drag.take().is_some() {
                                    cx.notify();
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let edge = |x: f32| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(m.px(x))
                .w(m.px(1.0))
                .bg(colors.edge)
        };
        let host = div()
            .automation_id("git-diff")
            .accessible(gpui::Role::Group, "Comparação Git somente leitura")
            .relative()
            .w_full()
            .h(m.px(host_h))
            .bg(colors.background)
            .text_color(colors.text)
            .font_family("Consolas")
            .text_size(m.px(14.0))
            .line_height(m.px(line_h))
            .overflow_hidden()
            .child(list)
            // The editors' right edges and the modified editor's left shadow.
            .when(!inline, |el| {
                el.child(edge(left_w - 1.0)).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(m.px(left_w + 7.0))
                        .w(m.px(6.0))
                        .bg(gpui::linear_gradient(
                            90.0,
                            gpui::linear_color_stop(colors.background, 0.0),
                            gpui::linear_color_stop(colors.shadow, 1.0),
                        )),
                )
            })
            .child(edge(inner - 14.0))
            .when(self.git.diff_hover || self.git.diff_drag.is_some(), |el| {
                el.children(sliders.iter().map(|&(x, _, at, length)| {
                    div()
                        .absolute()
                        .left(m.px(x + at))
                        .top(m.px(host_h - DIFF_HSCROLL))
                        .w(m.px(length))
                        .h(m.px(DIFF_HSCROLL))
                        .bg(slider_color)
                }))
            })
            .child(probe);
        Some(
            dialog("git-comparison", title)
                .width(dialog_w)
                .close_label(crate::i18n::t(Msg::CommonClose))
                .on_dismiss(dismiss)
                .child(
                    div()
                        .text_size(m.px(11.0))
                        .line_height(m.px(15.0))
                        .opacity(0.8)
                        .child(format!(
                            "{} {}",
                            shown.comparison.basis,
                            labels::COMPARISON_NOTE
                        )),
                )
                .child(host)
                .into_any_element(),
        )
    }

    /// The status bar's Git item for an open project: the branch icon, the branch and its muted state, with the
    /// same sources and texts.
    pub(crate) fn git_status_item(&self, m: Metrics, t: Theme) -> Option<AnyElement> {
        let root = self.explorer.session.root().map(|r| r.id)?;
        let status = self.git.status_of(Some(root));
        let [(branch, branch_title), (state, _)] =
            labels::context_chips(self.git.busy, self.git.error.as_deref(), status);
        Some(
            titled(
                div()
                    .id("status-git")
                    .flex()
                    .items_center()
                    .gap(m.px(5.0))
                    .mr(m.px(14.0))
                    .whitespace_nowrap()
                    .child(icon("git", m).size(12.0).color(t.status_foreground))
                    .child(SharedString::from(branch))
                    .child(div().opacity(0.75).child(SharedString::from(state))),
                "status-git",
                Some(SharedString::from(branch_title)),
            )
            .into_any_element(),
        )
    }

    /// The trace's view of Git: names and counts only, never a path.
    pub(crate) fn trace_git(&self) -> serde_json::Value {
        let git = &self.git;
        let status = git.status.as_ref();
        let count = |f: &dyn Fn(&git::GitChange) -> bool| {
            status.map_or(0, |s| s.changes.iter().filter(|c| f(c)).count())
        };
        let window = self.floating.get(crate::floating::Kind::Git);
        let bounds = self.floating_bounds_of(crate::floating::Kind::Git);
        serde_json::json!({
            "repo": status.is_some(),
            "branch": status.map(|s| s.branch.clone()),
            "staged": count(&|c| !c.conflict && !c.untracked && c.index != ' '),
            "unstaged": count(&|c| !c.conflict && !c.untracked && c.working != ' '),
            "untracked": count(&|c| c.untracked),
            "changes": status.map(|s| s.changes.iter().map(|c| format!("{}{} {}", c.index, c.working, c.name)).collect::<Vec<_>>()),
            "mode": match git.mode { GitMode::Changes => "changes", GitMode::History => "history" },
            "busy": git.busy,
            "error": git.code.map(GitError::code),
            "comparison": git.comparison.as_ref().map(|c| c.comparison.name.clone()),
            // The comparison's view: inline under the width breakpoint, and its sideways scroll.
            "comparisonInline": git.comparison.as_ref().map(|_| {
                1100f32.min(self.viewport.0 as f32 * 0.92) - 46.0 < diff::INLINE_BREAKPOINT
            }),
            "comparisonLeft": git.comparison.as_ref().map(|_| git.diff_left.round()),
            "history": git.history.as_ref().map(|h| h.commits.iter().map(|c| c.hash.clone()).collect::<Vec<_>>()),
            "commit": git.commit.as_ref().map(|c| c.hash.clone()),
            "window": window.map(|w| serde_json::json!({
                "bounds": bounds.map(|(x, y, w, h)| [x, y, w, h]),
                "moving": w.move_origin.is_some(),
                "dragging": w.drag.is_some(),
            })),
        })
    }
}

/// `accept_page` of the session: appends a page and checks its budgets.
fn accept_page(git: &mut GitUi, page: Page, previous: Option<Page>) {
    if previous
        .as_ref()
        .is_some_and(|p| p.snapshot != page.snapshot)
    {
        git.clear_history();
        git.history_error =
            Some("O histórico mudou. Atualize para consultar o HEAD atual.".to_owned());
        return;
    }
    if page.commits.len() > HISTORY_PAGE || page.bytes() > HISTORY_PAGE_BYTES {
        git.history_error = Some("A página excede o limite de histórico.".to_owned());
        return;
    }
    let mut commits = previous
        .as_ref()
        .map(|p| p.commits.clone())
        .unwrap_or_default();
    commits.extend(page.commits.iter().cloned());
    let mut ids: Vec<u64> = commits.iter().map(|c| c.id).collect();
    ids.sort_unstable();
    ids.dedup();
    if (!page.unborn && commits.is_empty()) || ids.len() != commits.len() {
        git.clear_history();
        git.history_error =
            Some("A página de commits é inconsistente. Atualize o histórico.".to_owned());
        return;
    }
    let history = Page { commits, ..page };
    if history.commits.len() > HISTORY_COMMITS
        || history.bytes() + git.commit.as_ref().map_or(0, Detail::bytes) > HISTORY_RETAINED_BYTES
    {
        git.history_error = Some("O histórico atingiu o limite de retenção.".to_owned());
        git.history = previous.map(|p| Page {
            cursor: None,
            limited: true,
            ..p
        });
        return;
    }
    git.history = Some(history);
}

/// One aligned diff row: the original side and the modified side, each with its gutter
/// (line number and the −/+ indicator) and the line and character backgrounds.
fn diff_row(
    row: &diff::DiffRow,
    index: usize,
    (left_w, right_w): (f32, f32),
    (left_offset, right_offset): (f32, f32),
    colors: &DiffColors,
    m: Metrics,
) -> Div {
    // Gutter widths of the original and modified editors.
    let side =
        |line: Option<&DiffLine>, gutter: f32, number_end: f32, removed: bool, offset: f32| {
            let (line_bg, text_bg, sign) = if removed {
                (colors.removed_line, colors.removed_text, "−")
            } else {
                (colors.inserted_line, colors.inserted_text, "+")
            };
            let mut cell = div()
                .relative()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden();
            // The first line carries the current-line frame (the caret's line).
            if index == 0 {
                cell = cell.child(
                    div()
                        .absolute()
                        .left(m.px(gutter))
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .border_t(m.px(2.0))
                        .border_b(m.px(2.0))
                        .border_color(colors.current_line),
                );
            }
            let Some(line) = line else {
                return cell;
            };
            let number_color = if index == 0 {
                colors.active_number
            } else {
                colors.number
            };
            let gutter_el = div()
                .relative()
                .flex_none()
                .w(m.px(gutter))
                .h_full()
                .child(
                    div()
                        .absolute()
                        .right(m.px(gutter - number_end))
                        .text_color(number_color)
                        .child(SharedString::from(line.number.to_string())),
                )
                .when(line.changed, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left(m.px(number_end + 2.0))
                            .text_color(colors.indicator)
                            .child(sign),
                    )
                });
            let mut text = div()
                .flex()
                .flex_none()
                .h_full()
                .whitespace_nowrap()
                .ml(m.px(-offset));
            let mut at = 0;
            let mut column = 0;
            let mut spans: Vec<(String, bool)> = Vec::new();
            for range in &line.highlights {
                if range.start > at {
                    spans.push((line.text[at..range.start].to_owned(), false));
                }
                spans.push((line.text[range.clone()].to_owned(), true));
                at = range.end;
            }
            if at < line.text.len() {
                spans.push((line.text[at..].to_owned(), false));
            }
            for (part, highlighted) in spans {
                // Bidi controls, zero-width, format and C1 characters are never painted raw:
                // each is a boxed `U+XXXX` (the text itself is unchanged).
                for piece in diff::pieces(&part) {
                    let el = match piece {
                        diff::Piece::Text(run) => {
                            let (shown, next) = expand_tabs(run, column);
                            column = next;
                            div().child(SharedString::from(shown))
                        }
                        diff::Piece::Escape(c) => {
                            column += 1;
                            div().flex().items_center().h_full().child(
                                div()
                                    .px(m.px(2.0))
                                    .rounded(m.px(2.0))
                                    .border(m.border(1.0))
                                    .border_color(colors.escape)
                                    .text_size(m.px(10.0))
                                    .line_height(m.px(13.0))
                                    .child(SharedString::from(diff::Piece::label(c))),
                            )
                        }
                    };
                    text = text.child(
                        el.flex_none()
                            .whitespace_nowrap()
                            .when(highlighted, |el| el.bg(text_bg)),
                    );
                }
            }
            cell.child(gutter_el).child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .when(line.changed, |el| el.bg(line_bg))
                    .child(text),
            )
        };
    div()
        .flex()
        .w_full()
        .h(m.px(19.0))
        // The original editor (its last pixel is the edge line), then the modified one.
        .child(
            div()
                .flex()
                .flex_none()
                .w(m.px(left_w))
                .h_full()
                .pr(m.px(1.0))
                .child(side(row.left.as_ref(), 67.0, 57.0, true, left_offset)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .w(m.px(right_w))
                .h_full()
                .pr(m.px(1.0))
                .child(side(row.right.as_ref(), 61.0, 51.0, false, right_offset)),
        )
}

/// The inline editor's text start, CSS px from its left (after the original and modified
/// line numbers and the indicator).
const INLINE_TEXT: f32 = 86.0;

/// One inline line: the original number (ending 38px in), the modified number (ending 76px
/// in), the −/+ indicator, then the text with the line and character backgrounds, scrolled
/// `offset` CSS px sideways.
fn inline_row(
    line: &diff::InlineLine,
    index: usize,
    inner: f32,
    offset: f32,
    colors: &DiffColors,
    m: Metrics,
) -> Div {
    let (text_line, original, modified, kind) = match line {
        diff::InlineLine::Same {
            original,
            modified,
            line,
        } => (line, Some(*original), Some(*modified), None),
        diff::InlineLine::Removed(line) => (line, Some(line.number), None, Some(true)),
        diff::InlineLine::Inserted(line) => (line, None, Some(line.number), Some(false)),
    };
    let number_color = if index == 0 {
        colors.active_number
    } else {
        colors.number
    };
    let number = |value: Option<usize>, end: f32| {
        value.map(|n| {
            div()
                .absolute()
                .right(m.px(INLINE_TEXT - end))
                .text_color(number_color)
                .child(SharedString::from(n.to_string()))
        })
    };
    let (line_bg, text_bg) = match kind {
        Some(true) => (Some(colors.removed_line), colors.removed_text),
        Some(false) => (Some(colors.inserted_line), colors.inserted_text),
        None => (None, colors.inserted_text),
    };
    let gutter = div()
        .relative()
        .flex_none()
        .w(m.px(INLINE_TEXT))
        .h_full()
        .children(number(original, 38.0))
        .children(number(modified, 76.0))
        .when_some(kind, |el, removed| {
            el.child(
                div()
                    .absolute()
                    .left(m.px(78.0))
                    .text_color(colors.indicator)
                    .child(if removed { "−" } else { "+" }),
            )
        });
    let mut text = div()
        .flex()
        .flex_none()
        .h_full()
        .whitespace_nowrap()
        .ml(m.px(-offset));
    let mut at = 0;
    let mut column = 0;
    let mut spans: Vec<(String, bool)> = Vec::new();
    let highlights: &[std::ops::Range<usize>] = if kind.is_some() {
        &text_line.highlights
    } else {
        &[]
    };
    for range in highlights {
        if range.start > at {
            spans.push((text_line.text[at..range.start].to_owned(), false));
        }
        spans.push((text_line.text[range.clone()].to_owned(), true));
        at = range.end;
    }
    if at < text_line.text.len() {
        spans.push((text_line.text[at..].to_owned(), false));
    }
    for (part, highlighted) in spans {
        for piece in diff::pieces(&part) {
            let el = match piece {
                diff::Piece::Text(run) => {
                    let (shown, next) = expand_tabs(run, column);
                    column = next;
                    div().child(SharedString::from(shown))
                }
                diff::Piece::Escape(c) => {
                    column += 1;
                    div().flex().items_center().h_full().child(
                        div()
                            .px(m.px(2.0))
                            .rounded(m.px(2.0))
                            .border(m.border(1.0))
                            .border_color(colors.escape)
                            .text_size(m.px(10.0))
                            .line_height(m.px(13.0))
                            .child(SharedString::from(diff::Piece::label(c))),
                    )
                }
            };
            text = text.child(
                el.flex_none()
                    .whitespace_nowrap()
                    .when(highlighted, |el| el.bg(text_bg)),
            );
        }
    }
    div()
        .relative()
        .flex()
        .w(m.px(inner - 14.0))
        .h(m.px(19.0))
        .when(index == 0, |el| {
            el.child(
                div()
                    .absolute()
                    .left(m.px(INLINE_TEXT))
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .border_t(m.px(2.0))
                    .border_b(m.px(2.0))
                    .border_color(colors.current_line),
            )
        })
        .child(gutter)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .when_some(line_bg, |el, bg| el.bg(bg))
                .child(text),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_expand_to_four_column_stops() {
        assert_eq!(expand_tabs("\tx", 0), ("    x".to_owned(), 5));
        assert_eq!(expand_tabs("ab\tc", 0), ("ab  c".to_owned(), 5));
        assert_eq!(expand_tabs("\t", 6), ("  ".to_owned(), 8));
    }

    #[test]
    fn pages_append_and_refuse_inconsistent_ones() {
        let mut git = GitUi::new();
        let summary = |id| geppio_core::git::history::Summary {
            id,
            hash: "8f283991ce48".into(),
            author: "GeppIO Teste".into(),
            date: "2026-01-07T17:15:00.000Z".into(),
            subject: "Documenta o guia de uso".into(),
        };
        let page = |commits: Vec<_>, cursor| Page {
            snapshot: 1,
            commits,
            cursor,
            detached: false,
            unborn: false,
            limited: false,
        };
        accept_page(&mut git, page(vec![summary(1), summary(2)], Some(9)), None);
        assert_eq!(git.history.as_ref().unwrap().commits.len(), 2);
        let previous = git.history.clone();
        accept_page(&mut git, page(vec![summary(3)], None), previous);
        assert_eq!(git.history.as_ref().unwrap().commits.len(), 3);
        assert_eq!(git.history.as_ref().unwrap().cursor, None);
        let previous = git.history.clone();
        accept_page(&mut git, page(vec![summary(3)], None), previous);
        assert!(git.history.is_none());
        assert_eq!(
            git.history_error.as_deref(),
            Some("A página de commits é inconsistente. Atualize o histórico.")
        );
    }
}
