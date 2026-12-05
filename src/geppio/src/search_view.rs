//! "Busca no projeto": one memory-only session per window,
//! shown by GeppIO Code's Search activity and by the floating window ([`crate::floating`]).
//!
//! - **Session**: the query, the case option and the filters are shared by both
//!   presentations (each has its own fields, kept in step); a search, its pages and its
//!   feedback survive switching activities and closing the window.
//! - **Jobs** ([`search_fs::run_search`]): Enter or "Buscar" starts one scan off the UI
//!   thread with a copy of the Explorer's grant; a new search revokes the previous job,
//!   Cancel keeps the matches found, and a changed or lost root (or an Explorer write)
//!   revokes the results. The scan pushes its matches in batches of 100 ([`Signal`]); the
//!   window applies at most one batch per turn of its thread, never polls and never reads the
//!   disk.
//! - **Opening a match** goes through the document transaction ([`search_fs::open_match`],
//!   then [`Workbench::document_adopt_found`]): the root, the file's chain, content and
//!   witness are checked again; an open tab keeps its model, draft and undo; the match is
//!   selected only while the tab's saved snapshot and displayed text both equal the scanned
//!   file, otherwise a notice says the tab was kept. The editor takes the
//!   focus.
//! - **Filtered replacement** ("Substituir ocorrências", [`geppio_core::search::replace`]):
//!   the selected matches, grouped per scanned file, are reviewed by "Gerar prévia": each
//!   file's open tab must be clean (its id and revision are bound), the app profile is
//!   ineligible, and the disk must still be the scanned file ([`replace_fs::review`]). Nothing
//!   is written on scan, filter changes or preview. "Confirmar substituição" writes one file
//!   at a time through the document writer ([`replace_fs::apply`]), each inside the document
//!   transaction until its tab adopted the new text (a changed clean tab resets its undo
//!   history); the first refusal stops the batch, "Interromper após este arquivo" stops after
//!   the current one, and confirmed files survive. A file whose grant is held by an Explorer
//!   operation in flight waits, then the preview, the root and the disk evidence are checked
//!   again before it is written.
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use geppio_core::document::DocumentError;
use geppio_core::document::registry::Location;
use geppio_core::explorer::DirectoryStore;
use geppio_core::explorer::NodeId;
use geppio_core::search::replace::{
    self, Binding, Exclusion, Outcome, Preview, PreviewFile, Review, SearchState, Span,
};
use geppio_core::search::scan::{Job, Page, SearchData, SearchMatch, Slot, SystemClock};
use geppio_core::search::text::char_to_byte;
use geppio_core::search::{
    self, Filters, SEARCH_LIMITS, Status, excluded_directories, inside_git, texts, valid_query,
};
use geppui::{Accessible, AutomationId, Metrics, TextField, Theme, button, checkbox, disclosure};
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, FocusHandle, Hsla, InteractiveElement,
    IntoElement, ParentElement, Rgba, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Task, Window, div, prelude::FluentBuilder,
};

use crate::floating::Kind;
use crate::i18n::{Msg, Text};
use crate::replace_fs::{self, Applied, ApplyFailure, ReviewFailure};
use crate::search_fs::{self, OpenFailure, Target, Witness};
use crate::signal::Signal;
use crate::workbench::Workbench;

/// Where the search panel is shown; each keeps its own fields, disclosures and scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// GeppIO Code's Search activity (with "Abrir busca em janela").
    Panel,
    /// The floating window.
    Window,
}

impl Surface {
    fn index(self) -> usize {
        self as usize
    }
    /// The element ids' prefix.
    fn key(self) -> &'static str {
        match self {
            Surface::Panel => "code-search",
            Surface::Window => "window-search",
        }
    }
    const ALL: [Surface; 2] = [Surface::Panel, Surface::Window];
}

/// One of the four text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Query,
    Path,
    Extensions,
    Replacement,
}

/// One presentation's own state.
pub struct SurfaceUi {
    pub query: Entity<TextField>,
    pub path: Entity<TextField>,
    pub extensions: Entity<TextField>,
    /// "Substituir por".
    pub replacement: Entity<TextField>,
    filters_open: bool,
    excluded_open: bool,
    /// "Substituir ocorrências" is open (the results then show their checkboxes).
    pub replace_open: bool,
    scroll: ScrollHandle,
}

impl SurfaceUi {
    fn field(&self, field: Field) -> &Entity<TextField> {
        match field {
            Field::Query => &self.query,
            Field::Path => &self.path,
            Field::Extensions => &self.extensions,
            Field::Replacement => &self.replacement,
        }
    }

    /// The fields' accessible names and placeholders in the interface language.
    fn relabel(&self, tr: crate::i18n::Tr, cx: &mut gpui::App) {
        for (field, label, placeholder) in [
            (&self.query, texts::QUERY, SharedString::default()),
            (&self.path, texts::PATH, tr.t(texts::PATH_PLACEHOLDER)),
            (
                &self.extensions,
                texts::EXTENSIONS,
                texts::EXTENSIONS_PLACEHOLDER.into(),
            ),
            (
                &self.replacement,
                replace::texts::FIELD,
                SharedString::default(),
            ),
        ] {
            field.update(cx, |f, _| f.relabel(tr.t(label), placeholder));
        }
    }
}

/// One reviewed file of the current preview: the file the scan froze, the selected spans and
/// the open tab it is bound to. Never shown.
#[derive(Clone)]
struct PlanFile {
    id: u64,
    target: Target,
    spans: Vec<Span>,
    open: Option<Binding>,
}

/// The reviewed plan of the current preview (`job.plan`): the job and root it belongs to,
/// the replacement and the files still to write, in preview order.
struct Plan {
    id: u64,
    job: u64,
    root: NodeId,
    replacement: String,
    pending: VecDeque<PlanFile>,
}

/// How a batch's file step goes on.
enum Step {
    /// Interrupted, superseded or locked: the batch ends without a receipt for this file.
    Stop,
    /// Refused before any write: the receipt, and the batch ends.
    Refuse(Msg),
}

/// A file's write once its grant is at hand: the grant's copy, the root, the reviewed file
/// and the replacement.
struct Write {
    store: DirectoryStore,
    root: NodeId,
    file: PlanFile,
    replacement: String,
}

/// How long a file in flight waits for the Explorer's grant (an operation, such as the
/// remembered project's write, holds it) before it is refused.
const GRANT_WAIT: Duration = Duration::from_secs(10);

/// The window's search session (`SearchSession`).
pub struct SearchUi {
    surfaces: [SurfaceUi; 2],
    pub query: String,
    pub match_case: bool,
    pub filters: Filters,
    /// The root the session belongs to.
    root: Option<NodeId>,
    pub submitted: String,
    pub status: Status,
    /// The last page without its items (its counts and reason).
    pub page: Option<Page>,
    pub matches: Vec<SearchMatch>,
    pub feedback: Option<Text>,
    /// The window's one scanner: the current job, and whether a scan task still runs.
    scanner: Slot<SearchData<Witness>>,
    /// The search's submitted case option and filters (`submittedCase`, `submittedFilters`).
    submitted_case: bool,
    submitted_filters: Filters,
    /// The filtered replacement's review: selection, text, preview and receipts.
    pub review: Review,
    /// The current preview's reviewed files (`job.plan`).
    plan: Option<Plan>,
    next_preview: u64,
    /// The running batch's authority: cleared when the search, the root or the window goes,
    /// so a write in flight stops before its rename.
    apply_live: Option<Arc<AtomicBool>>,
    /// The root the current job scans (opens refuse another grant's root).
    job_root: Option<NodeId>,
    next_job: u64,
    /// Bumped by every new search, revocation and reset: older batches and opens apply
    /// nothing.
    generation: u64,
    /// A start waits for the Explorer's operation to return the grant, or for the previous
    /// scan task to return (one scanner per window).
    waiting: bool,
    /// The task that applies the current job's pushed batches.
    follow: Option<Task<()>>,
    opening: bool,
}

impl SearchUi {
    pub fn new(cx: &mut Context<Workbench>) -> Self {
        let surfaces = Surface::ALL.map(|surface| {
            // The labels and placeholders follow the language at each render (`relabel`).
            let field = |cx: &mut Context<Workbench>, which: Field, max: usize| {
                let entity = cx.new(|cx| {
                    let id = format!("{}-{which:?}", surface.key()).to_lowercase();
                    TextField::new(id, cx).font(12.0, 16.0).max_length(max)
                });
                cx.subscribe(&entity, move |this, _, event, cx| match event {
                    geppui::TextFieldEvent::Changed => {
                        this.search_field_changed(surface, which, cx)
                    }
                    // Enter in any field of the form submits it.
                    geppui::TextFieldEvent::Submitted => this.search_start(cx),
                })
                .detach();
                entity
            };
            SurfaceUi {
                replacement: field(cx, Field::Replacement, replace::limits::REPLACEMENT),
                replace_open: false,
                query: field(cx, Field::Query, SEARCH_LIMITS.query),
                path: field(cx, Field::Path, search::PATH_LIMIT),
                extensions: field(cx, Field::Extensions, search::EXTENSIONS_LIMIT),
                filters_open: false,
                excluded_open: false,
                scroll: ScrollHandle::new(),
            }
        });
        Self {
            surfaces,
            query: String::new(),
            match_case: false,
            filters: Filters::default(),
            root: None,
            submitted: String::new(),
            status: Status::Idle,
            page: None,
            matches: Vec::new(),
            feedback: None,
            scanner: Slot::default(),
            submitted_case: false,
            submitted_filters: Filters::default(),
            review: Review::default(),
            plan: None,
            next_preview: 0,
            apply_live: None,
            job_root: None,
            next_job: 0,
            generation: 0,
            waiting: false,
            follow: None,
            opening: false,
        }
    }

    /// `canCancel`.
    pub fn can_cancel(&self) -> bool {
        matches!(self.status, Status::Starting | Status::Running)
            || self.status == Status::Failed
                && self
                    .page
                    .as_ref()
                    .is_some_and(|p| p.status == Status::Running)
    }

    /// The panel's fields of `surface` (focus names, the trace).
    pub fn fields(&self, surface: Surface) -> &SurfaceUi {
        &self.surfaces[surface.index()]
    }

    /// `invalidate()`: older batches and opens apply nothing, and the running job is
    /// revoked (`release`).
    fn invalidate(&mut self) -> u64 {
        self.generation += 1;
        self.follow = None;
        self.waiting = false;
        self.scanner.revoke();
        self.job_root = None;
        if let Some(live) = self.apply_live.take() {
            live.store(false, Ordering::SeqCst);
        }
        self.generation
    }

    /// `idle`: no search, page or feedback; no selection, preview or receipts (the
    /// replacement text stays).
    fn idle(&mut self) {
        self.status = Status::Idle;
        self.submitted.clear();
        self.page = None;
        self.matches.clear();
        self.feedback = None;
        self.review = Review {
            replacement: std::mem::take(&mut self.review.replacement),
            version: self.review.version + 1,
            ..Review::default()
        };
        self.plan = None;
    }

    /// A review edit took effect (`Some`): a preview's plan goes with it.
    fn reviewed(&mut self, change: Option<bool>) -> bool {
        if change.is_some() && self.review.preview.is_none() {
            self.plan = None;
        }
        change.is_some()
    }
}

/// `color-mix(in srgb, a p, b)`.
fn mix(a: Hsla, b: Hsla, p: f32) -> Hsla {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    Rgba {
        r: a.r * p + b.r * (1.0 - p),
        g: a.g * p + b.g * (1.0 - p),
        b: a.b * p + b.b * (1.0 - p),
        a: 1.0,
    }
    .into()
}

/// A project-search text box (`padding: 5px 7px`, 4px radius) with the document focus
/// outline (2px in the text colour, 3px away).
fn search_input(field: &Entity<TextField>, focused: bool, m: Metrics, t: Theme) -> Div {
    div()
        .relative()
        .w_full()
        .child(
            div()
                .flex()
                .items_center()
                .px(m.px(7.0))
                .py(m.px(5.0))
                .rounded(m.px(4.0))
                .border(m.border(1.0))
                .border_color(t.border)
                .bg(t.surface)
                .text_color(t.text)
                .cursor_text()
                .child(div().flex_1().min_w_0().child(field.clone())),
        )
        .when(focused, |el| {
            el.child(
                div()
                    .absolute()
                    .top(m.px(-5.0))
                    .left(m.px(-5.0))
                    .right(m.px(-5.0))
                    .bottom(m.px(-5.0))
                    .rounded(m.px(9.0))
                    .border(m.border(2.0))
                    .border_color(t.text),
            )
        })
}

/// A `<label>` that focuses its field when clicked.
fn field_label(
    id: SharedString,
    text: SharedString,
    field: &Entity<TextField>,
    cx: &mut Context<Workbench>,
) -> impl IntoElement {
    let field = field.clone();
    div()
        .automation_id(id)
        .accessible(gpui::Role::Label, text.clone())
        .child(text)
        .on_click(cx.listener(move |_, _, window, cx| {
            let handle = gpui::Focusable::focus_handle(&field, cx);
            window.focus(&handle, cx);
        }))
}

impl Workbench {
    /// A field changed in one presentation: the session takes it and the other
    /// presentation's field follows.
    fn search_field_changed(&mut self, surface: Surface, which: Field, cx: &mut Context<Self>) {
        let text = self.search.surfaces[surface.index()]
            .field(which)
            .read(cx)
            .text()
            .to_owned();
        let s = &mut self.search;
        let current = match which {
            Field::Query => s.query.clone(),
            Field::Path => s.filters.path.clone(),
            Field::Extensions => s.filters.extensions.clone(),
            Field::Replacement => s.review.replacement.clone(),
        };
        if text == current {
            return;
        }
        // Every field is a review edit (`changeReview`); while a batch writes it is refused
        // and the field takes the session's text back.
        let change = if which == Field::Replacement {
            s.review.set_replacement(&text)
        } else {
            s.review.change()
        };
        if !s.reviewed(change) {
            let field = s.surfaces[surface.index()].field(which).clone();
            field.update(cx, |f, cx| f.set_text(&current, cx));
            cx.notify();
            return;
        }
        match which {
            Field::Query => s.query = text.clone(),
            Field::Path => s.filters.path = text.clone(),
            Field::Extensions => s.filters.extensions = text.clone(),
            Field::Replacement => {}
        }
        for other in Surface::ALL.into_iter().filter(|s| *s != surface) {
            let twin = self.search.surfaces[other.index()].field(which).clone();
            if twin.read(cx).text() != text {
                twin.update(cx, |f, cx| f.set_text(&text, cx));
            }
        }
        cx.notify();
    }

    /// "Buscar" is available: a root, a valid query and filters, outside Edit and while no
    /// replacement batch writes.
    fn search_startable(&self) -> bool {
        let s = &self.search;
        s.root.is_some()
            && !self.editing()
            && !self.window_closing()
            && !s.review.applying
            && valid_query(&s.query)
            && s.filters.valid()
    }

    /// The case option (`setMatchCase`): a review edit, refused while a batch writes.
    fn search_set_case(&mut self, checked: bool, cx: &mut Context<Self>) {
        let s = &mut self.search;
        let change = s.review.change();
        if s.reviewed(change) {
            s.match_case = checked;
        }
        cx.notify();
    }

    /// `start()`: a new search replaces the previous one.
    pub(crate) fn search_start(&mut self, cx: &mut Context<Self>) {
        if !self.search_startable() {
            return;
        }
        let s = &mut self.search;
        s.invalidate();
        s.idle();
        s.status = Status::Starting;
        s.submitted = s.query.clone();
        s.submitted_case = s.match_case;
        s.submitted_filters = s.filters.clone();
        self.search_launch(cx);
        cx.notify();
    }

    /// Starts the job once the Explorer's grant is at hand (an Explorer operation holds it
    /// for a moment: the start waits for it).
    fn search_launch(&mut self, cx: &mut Context<Self>) {
        let generation = self.search.generation;
        // One scanner per window: a revoked scan still returning comes first.
        if self.search.scanner.scanning() {
            self.search.waiting = true;
            return;
        }
        let Some(grant) = self.explorer.terminal_grant() else {
            self.search.waiting = true;
            return;
        };
        self.search.waiting = false;
        let refused = |this: &mut Self| {
            this.search.status = Status::Failed;
            this.search.feedback = Some(texts::UNAVAILABLE.into());
        };
        let Some((root, _, store)) = grant.filter(|(root, _, _)| Some(*root) == self.search.root)
        else {
            refused(self);
            return;
        };
        // `scope`: a root at or beneath `.git` is refused.
        if store.descriptor().is_none_or(|(path, _)| inside_git(path)) {
            refused(self);
            return;
        }
        self.search.next_job += 1;
        let Some(job) = Job::search(
            self.search.next_job,
            &self.search.submitted,
            self.search.match_case,
            self.search.filters.clone(),
            SEARCH_LIMITS,
            Box::new(SystemClock::start()),
        ) else {
            refused(self);
            return;
        };
        let signal = Arc::new(Signal::default());
        let pushed = signal.clone();
        let job = Arc::new(job.pushing(Arc::new(move || pushed.notify())));
        // A Cancel pressed while the start waited cancels the new job before it reads.
        if self.search.status == Status::Canceling {
            job.cancel();
        }
        self.search.scanner.begin(job.clone());
        self.search.job_root = Some(root);
        let scan = job.clone();
        let task = cx
            .background_executor()
            .spawn(async move { search_fs::run_search(&scan, &store, root) });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                this.search.scanner.finished();
                if this.search.waiting {
                    this.search_launch(cx);
                }
                cx.notify();
            });
        })
        .detach();
        // Each push of the scan wakes this task, which applies one batch per turn of the UI
        // thread until it caught up, then waits for the next push.
        self.search.follow = Some(cx.spawn(async move |this, cx| {
            loop {
                signal.wait().await;
                while let Ok(Some(true)) =
                    this.update(cx, |this, cx| this.search_take(generation, cx))
                {
                    // The window draws between two batches.
                    cx.background_executor()
                        .timer(Duration::from_millis(1))
                        .await;
                }
            }
        }));
        self.search_take(generation, cx);
    }

    /// `accept(result)`: the next pushed batch of the current search (at most
    /// [`SEARCH_LIMITS`]`.batch` matches). `None` once the job is no longer this search's,
    /// else whether pushed matches still wait; until none waits the search runs for the
    /// window, whatever the job's status.
    fn search_take(&mut self, generation: u64, cx: &mut Context<Self>) -> Option<bool> {
        if generation != self.search.generation {
            return None;
        }
        let job = self.search.scanner.current()?;
        let s = &mut self.search;
        let mut page = job.batch(s.matches.len());
        s.matches.extend(std::mem::take(&mut page.items));
        s.status = match page.status {
            _ if !page.more => page.status,
            Status::Canceled => Status::Canceling,
            _ => Status::Running,
        };
        let more = page.more;
        s.page = Some(page);
        cx.notify();
        Some(more)
    }

    /// `cancel()`: the job stops and the matches found so far stay (the batches still
    /// waiting are applied).
    pub(crate) fn search_cancel(&mut self, cx: &mut Context<Self>) {
        if !self.search.can_cancel() {
            return;
        }
        let s = &mut self.search;
        s.feedback = None;
        let Some(job) = s.scanner.current() else {
            // The start still waits: the job is canceled when it starts.
            s.status = Status::Canceling;
            cx.notify();
            return;
        };
        job.cancel();
        let generation = s.generation;
        self.search_take(generation, cx);
    }

    /// The Explorer's root or tree changed (`connect`'s sync): a different root resets the
    /// session; an Explorer write revokes the results with a notice. A start
    /// that waited for the grant goes ahead.
    pub(crate) fn search_sync(&mut self, mutated: bool, cx: &mut Context<Self>) {
        let root = self.explorer.session.root().map(|r| r.id);
        if root == self.search.root && !mutated {
            if self.search.waiting {
                self.search_launch(cx);
                cx.notify();
            }
            return;
        }
        let s = &mut self.search;
        let had_page = s.page.is_some();
        s.invalidate();
        s.idle();
        s.root = root;
        if mutated && had_page {
            s.feedback = Some(texts::TREE_CHANGED.into());
        }
        cx.notify();
    }

    /// `expired(feedback)`: the job's root no longer validates; the results go.
    fn search_expired(&mut self, feedback: Msg) {
        let s = &mut self.search;
        s.invalidate();
        s.idle();
        s.feedback = Some(feedback.into());
    }

    /// The window is closing: the search and the Quick Open inventory are revoked at once
    /// (their scans stop at the next check) and nothing starts again.
    pub(crate) fn project_jobs_revoke(&mut self, cx: &mut Context<Self>) {
        // The results go with their job: nothing shown may point at a revoked scan.
        self.search.invalidate();
        self.search.idle();
        self.quick_open_revoke(cx);
        cx.notify();
    }

    /// `open(id)`: a match opens through the document transaction (busy while it runs).
    pub(crate) fn search_open(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.editing() || self.documents_disabled() || self.explorer_disabled() {
            return;
        }
        let Some(job) = self.search.scanner.current() else {
            return;
        };
        let Some((found, target)) = job.target(id) else {
            return;
        };
        let Some(Some((root, _, store))) = self.explorer.terminal_grant() else {
            return;
        };
        // The grant must still be the root the session and the job belong to.
        if Some(root) != self.search.root || Some(root) != self.search.job_root {
            self.search.feedback = Some(texts::STALE_RESULT.into());
            cx.notify();
            return;
        }
        let job_id = job.id;
        self.search.opening = true;
        self.document_begin(cx);
        let read = target.clone();
        let task = cx
            .background_executor()
            .spawn(async move { search_fs::open_match(&store, root, &read) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.search_opened(job_id, root, found, &target, result, cx)
            });
        })
        .detach();
        cx.notify();
    }

    /// The open ended: the document is adopted even when the search moved on (its grant
    /// survives), and only the current search selects its match.
    fn search_opened(
        &mut self,
        job_id: u64,
        root: NodeId,
        found: SearchMatch,
        target: &Target,
        result: Result<search_fs::Found, OpenFailure>,
        cx: &mut Context<Self>,
    ) {
        self.search.opening = false;
        // Validity follows the job and its results: a Cancel keeps both, a new search, a
        // reset or a revocation replaces them.
        let current = self
            .search
            .scanner
            .current()
            .is_some_and(|job| job.id == job_id);
        let outcome = match result {
            Err(OpenFailure::Expired) => {
                let message = DocumentError::Stale.message();
                self.documents.notice = Some(message.into());
                if current {
                    self.search_expired(message);
                }
                None
            }
            Err(failure) => {
                let message = match failure {
                    OpenFailure::Document(code) => code.message(),
                    _ => texts::STALE_RESULT,
                };
                self.documents.notice = Some(message.into());
                if current {
                    self.search.feedback = Some(message.into());
                }
                None
            }
            Ok((opened, names)) => {
                let location = Some(Location {
                    root: root.0,
                    names,
                });
                match self.document_adopt_found(opened, location, Some(&target.2), cx) {
                    Ok(adopted) => Some(adopted),
                    Err(message) => {
                        self.documents.notice = Some(message.into());
                        if current {
                            self.search.feedback = Some(message.into());
                        }
                        None
                    }
                }
            }
        };
        self.document_end(cx);
        if let Some(id) = outcome
            && current
        {
            let shown = self.document_reveal(id, (found.line, found.column, found.length), cx);
            self.search.feedback = (!shown).then(|| texts::PRESERVED.into());
        }
        cx.notify();
    }

    /// "Abrir busca em janela" from the panel.
    fn search_open_window(&mut self, cx: &mut Context<Self>) {
        let opener =
            geppui::button::registered_focus(&SharedString::from("code-search-window"), cx);
        self.floating_open(Kind::Search, Some(opener), cx);
    }

    // ---- filtered replacement --------------------------------------------------------------

    /// `previewUnavailable`: why "Gerar prévia" (and "Confirmar substituição") is unavailable.
    pub(crate) fn replace_unavailable(&self) -> Option<Msg> {
        let locked = self.editing() || self.window_closing();
        let s = &self.search;
        s.review.unavailable(&SearchState {
            locked,
            status: s.status,
            found: s.page.as_ref().map(|p| p.found),
            shown: s.matches.len(),
            query: &s.query,
            submitted: &s.submitted,
            match_case: s.match_case,
            submitted_case: s.submitted_case,
            filters: &s.filters,
            submitted_filters: &s.submitted_filters,
        })
    }

    /// A result's "Incluir na substituição" (`selectMatch`).
    fn replace_select(&mut self, id: u64, checked: bool, cx: &mut Context<Self>) {
        let s = &mut self.search;
        let change = s.review.select(id, checked);
        s.reviewed(change);
        cx.notify();
    }

    /// "Selecionar todas as ocorrências" (`selectAll`).
    fn replace_select_all(&mut self, checked: bool, cx: &mut Context<Self>) {
        let s = &mut self.search;
        let ids: Vec<u64> = s.matches.iter().map(|m| m.id).collect();
        let change = s.review.select_all(ids.into_iter(), checked);
        s.reviewed(change);
        cx.notify();
    }

    /// The Explorer's grant while no operation holds it, for the root the session, the job
    /// and (when given) the plan belong to.
    fn replace_grant(&self, plan_root: Option<NodeId>) -> Result<(NodeId, DirectoryStore), bool> {
        let Some(grant) = self.explorer.terminal_grant() else {
            // An operation holds it: wait.
            return Err(true);
        };
        let s = &self.search;
        match grant {
            Some((root, _, store))
                if Some(root) == s.root
                    && Some(root) == s.job_root
                    && plan_root.is_none_or(|r| r == root) =>
            {
                Ok((root, store))
            }
            _ => Err(false),
        }
    }

    /// "Gerar prévia" (`prepare`): the selection grouped per scanned file, each file's open
    /// tab bound (clean, by id and revision) or the file excluded, then the disk checked off
    /// the UI thread. Nothing is written.
    pub(crate) fn replace_prepare(&mut self, cx: &mut Context<Self>) {
        if self.replace_unavailable().is_some() {
            return;
        }
        let generation = self.search.generation;
        let version = self.search.review.begin_prepare();
        self.search.plan = None;
        self.search.feedback = None;
        cx.notify();
        let refuse = |this: &mut Self, message: Msg| {
            if this.search.review.finish_prepare(version, None) {
                this.search.feedback = Some(message.into());
            }
        };
        if self.documents.busy || self.explorer_writing_now() || self.git.index_writing() {
            refuse(self, replace::texts::BUSY);
            return;
        }
        let Some(job) = self.search.scanner.current() else {
            refuse(self, replace::texts::EXPIRED);
            return;
        };
        // A running or failed job cannot be reviewed (`busy`).
        if matches!(job.progress().status, Status::Running | Status::Failed) {
            refuse(self, replace::texts::EXPIRED);
            return;
        }
        let (root, store) = match self.replace_grant(None) {
            Ok(grant) => grant,
            Err(true) => {
                refuse(self, replace::texts::BUSY);
                return;
            }
            Err(false) => {
                refuse(self, replace::texts::EXPIRED);
                return;
            }
        };
        let groups = {
            let state = job.lock();
            replace::group(&state.1.hits, &self.search.review.selected)
        };
        let groups = match groups {
            Ok(groups) => groups,
            Err(failure) => {
                refuse(self, failure.message());
                return;
            }
        };
        // The open tabs live on the UI thread: each file is bound here, or left out.
        let mut files: Vec<(PlanFile, String, Option<Exclusion>)> = Vec::new();
        for group in groups {
            self.search.next_preview += 1;
            let id = self.search.next_preview;
            let binding = self.document_replace_binding(&group.target.0, &group.target.2);
            let excluded = binding.is_err().then_some(Exclusion::Other);
            files.push((
                PlanFile {
                    id,
                    target: group.target,
                    spans: group.spans,
                    open: binding.ok().flatten(),
                },
                group.file,
                excluded,
            ));
        }
        let replacement = self.search.review.replacement.clone();
        let protected = self.documents.protected_folders();
        let checks: Vec<(Target, Vec<Span>)> = files
            .iter()
            .filter(|(_, _, excluded)| excluded.is_none())
            .map(|(file, _, _)| (file.target.clone(), file.spans.clone()))
            .collect();
        let text = replacement.clone();
        let task = cx.background_executor().spawn(async move {
            checks
                .iter()
                .map(|(target, spans)| {
                    replace_fs::review(&store, root, target, spans, &text, &protected)
                })
                .collect::<Vec<_>>()
        });
        let job_id = job.id;
        let partial = job.progress().status != Status::Complete;
        cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |this, cx| {
                this.replace_previewed(
                    (generation, version, job_id, root),
                    replacement,
                    files,
                    results,
                    partial,
                    cx,
                );
            });
        })
        .detach();
    }

    /// The preview's disk checks returned: the preview, or its refusal, for the review and
    /// search it was asked for.
    fn replace_previewed(
        &mut self,
        (generation, version, job, root): (u64, u64, u64, NodeId),
        replacement: String,
        mut files: Vec<(PlanFile, String, Option<Exclusion>)>,
        results: Vec<Result<(), ReviewFailure>>,
        partial: bool,
        cx: &mut Context<Self>,
    ) {
        if generation != self.search.generation {
            return;
        }
        let mut results = results.into_iter();
        for (_, _, excluded) in files.iter_mut().filter(|(_, _, e)| e.is_none()) {
            match results.next() {
                Some(Ok(())) => {}
                Some(Err(ReviewFailure::Excluded(reason))) => *excluded = Some(reason),
                Some(Err(ReviewFailure::Expired)) | None => {
                    if self.search.review.finish_prepare(version, None) {
                        self.search.feedback = Some(replace::texts::EXPIRED.into());
                    }
                    cx.notify();
                    return;
                }
            }
        }
        self.search.next_preview += 1;
        let preview = Preview {
            id: self.search.next_preview,
            files: files
                .iter()
                .map(|(file, name, excluded)| PreviewFile {
                    id: file.id,
                    file: name.clone(),
                    matches: file.spans.len(),
                    open: file.open,
                    excluded: *excluded,
                })
                .collect(),
            partial,
        };
        let id = preview.id;
        if !self.search.review.finish_prepare(version, Some(preview)) {
            return;
        }
        self.search.plan = Some(Plan {
            id,
            job,
            root,
            replacement,
            pending: files
                .into_iter()
                .filter(|(_, _, excluded)| excluded.is_none())
                .map(|(file, _, _)| file)
                .collect(),
        });
        cx.notify();
    }

    /// An Explorer write runs (its form is submitting).
    fn explorer_writing_now(&self) -> bool {
        self.explorer.form.as_ref().is_some_and(|f| f.submitting)
    }

    /// "Cancelar prévia", or "Interromper após este arquivo" while a batch writes
    /// (`cancelReplacement`).
    pub(crate) fn replace_cancel(&mut self, cx: &mut Context<Self>) {
        let s = &mut self.search;
        if s.review.applying {
            s.review.stop_requested = true;
            s.feedback = Some(replace::texts::INTERRUPTING.into());
        } else {
            let change = s.review.cancel();
            if s.reviewed(change) {
                s.feedback = Some(replace::texts::CANCELED.into());
            }
        }
        cx.notify();
    }

    /// "Confirmar substituição" (`apply`): the reviewed files one at a time, in preview
    /// order, until the first refusal or an interruption.
    pub(crate) fn replace_apply(&mut self, cx: &mut Context<Self>) {
        if self.replace_unavailable().is_some()
            || self
                .search
                .review
                .preview
                .as_ref()
                .is_none_or(|p| self.search.plan.as_ref().is_none_or(|plan| plan.id != p.id))
        {
            return;
        }
        let Some(pending) = self.search.review.begin_apply() else {
            return;
        };
        let generation = self.search.generation;
        let live = Arc::new(AtomicBool::new(true));
        self.search.apply_live = Some(live.clone());
        self.search.feedback = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut wrote = false;
            for file in pending {
                let outcome = Self::replace_file(&this, generation, file, &live, cx).await;
                let go_on = this
                    .update(cx, |this, cx| {
                        let Some(outcome) = outcome else {
                            return false;
                        };
                        if generation != this.search.generation {
                            return false;
                        }
                        wrote |= outcome.wrote();
                        let go_on = this.search.review.record(file, outcome);
                        cx.notify();
                        go_on
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if generation == this.search.generation {
                    // `release(job)`: the plan goes; another batch needs a new preview.
                    this.search.plan = None;
                    this.search.apply_live = None;
                    this.search.review.finish_apply();
                    this.search.feedback = Some(replace::texts::DONE.into());
                    if wrote {
                        this.explorer_refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// One file of a batch: the editor's and the document's checks, the document transaction,
    /// the wait for a grant held by an Explorer operation, the preview, root and binding
    /// checked again, the write off the UI thread and the tab's adoption. `None` ends the
    /// batch without a receipt (interrupted or superseded).
    async fn replace_file(
        this: &gpui::WeakEntity<Self>,
        generation: u64,
        file: u64,
        live: &Arc<AtomicBool>,
        cx: &mut gpui::AsyncApp,
    ) -> Option<Outcome> {
        match this
            .update(cx, |this, cx| this.replace_file_begin(generation, file, cx))
            .ok()?
        {
            Ok(()) => {}
            Err(Step::Stop) => return None,
            Err(Step::Refuse(message)) => return Some(Outcome::Refused(message)),
        }
        // The transaction is held from here: every exit ends it. A test profile may hold it
        // for a moment first (the flows' file "in flight"); the checks below come after.
        let hold = this
            .update(cx, |this, _| this.automation.replace_hold)
            .ok()?;
        if let Some(hold) = hold {
            cx.background_executor().timer(hold).await;
        }
        let started = std::time::Instant::now();
        let write = loop {
            let ready = this
                .update(cx, |this, cx| this.replace_file_ready(generation, file, cx))
                .ok();
            match ready {
                Some(Ok(Some(write))) => break Ok(write),
                Some(Ok(None)) if started.elapsed() < GRANT_WAIT => {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                }
                Some(Ok(None)) => break Err(Step::Refuse(replace::texts::BUSY)),
                Some(Err(step)) => break Err(step),
                None => return None,
            }
        };
        let write = match write {
            Ok(write) => write,
            Err(step) => {
                let _ = this.update(cx, |this, cx| this.document_end(cx));
                return match step {
                    Step::Stop => None,
                    Step::Refuse(message) => Some(Outcome::Refused(message)),
                };
            }
        };
        let Write {
            store,
            root,
            file: reviewed,
            replacement,
        } = write;
        let binding = reviewed.open;
        let path = reviewed.target.0.clone();
        let flag = live.clone();
        let protected = this
            .update(cx, |this, _| this.documents.protected_folders())
            .ok()?;
        let result = cx
            .background_executor()
            .spawn(async move {
                replace_fs::apply(
                    &store,
                    root,
                    &reviewed.target,
                    &reviewed.spans,
                    &replacement,
                    &protected,
                    &|| flag.load(Ordering::SeqCst),
                )
            })
            .await;
        this.update(cx, |this, cx| {
            let outcome = this.replace_file_end(binding, &path, result, cx);
            this.document_end(cx);
            outcome
        })
        .ok()
    }

    /// Before a file is written: the batch goes on, the
    /// editor is free and the bound tab is still clean at its revision, no Explorer or index
    /// write runs. Then the file holds the document transaction.
    fn replace_file_begin(
        &mut self,
        generation: u64,
        file: u64,
        cx: &mut Context<Self>,
    ) -> Result<(), Step> {
        let s = &self.search;
        if generation != s.generation
            || s.review.stop_requested
            || self.editing()
            || self.window_closing()
        {
            return Err(Step::Stop);
        }
        let Some(planned) = s
            .plan
            .as_ref()
            .and_then(|plan| plan.pending.front())
            .filter(|f| f.id == file)
        else {
            self.search.plan = None;
            return Err(Step::Refuse(replace::texts::FILE_REFUSED));
        };
        if self.documents.busy
            || planned
                .open
                .is_some_and(|binding| !self.document_replace_clean(binding))
        {
            return Err(Step::Refuse(replace::texts::TAB_CHANGED));
        }
        if self.explorer_writing_now() || self.git.index_writing() {
            self.search.plan = None;
            return Err(Step::Refuse(replace::texts::BUSY));
        }
        self.document_begin(cx);
        Ok(())
    }

    /// Inside the transaction, after a test hold or a wait: Edit, the window close and an
    /// interruption requested meanwhile stop the file before its write; `Ok(None)` while an
    /// Explorer operation holds the grant (the file waits); otherwise the preview, the search,
    /// the root and the tab binding are checked again and the write is ready.
    fn replace_file_ready(
        &mut self,
        generation: u64,
        file: u64,
        _: &mut Context<Self>,
    ) -> Result<Option<Write>, Step> {
        // "Interromper após este arquivo" is checked before a file begins: a file already in flight
        // finishes. Edit mode and the window close stop it.
        if generation != self.search.generation || self.window_closing() || self.editing() {
            return Err(Step::Stop);
        }
        let preview = self.search.review.preview.as_ref().map(|p| p.id);
        let Some(plan) = self
            .search
            .plan
            .as_ref()
            .filter(|plan| Some(plan.id) == preview)
        else {
            return Err(Step::Refuse(replace::texts::FILE_REFUSED));
        };
        let plan_root = plan.root;
        let Some(planned) = plan.pending.front().filter(|f| f.id == file).cloned() else {
            self.search.plan = None;
            return Err(Step::Refuse(replace::texts::FILE_REFUSED));
        };
        let current_job = self.search.scanner.current().map(|j| j.id);
        if current_job != Some(plan.job) {
            self.search.plan = None;
            return Err(Step::Refuse(replace::texts::FILE_REFUSED));
        }
        let replacement = plan.replacement.clone();
        let (root, store) = match self.replace_grant(Some(plan_root)) {
            Ok(grant) => grant,
            Err(true) => return Ok(None),
            Err(false) => {
                self.search.plan = None;
                return Err(Step::Refuse(replace::texts::FILE_REFUSED));
            }
        };
        // `replaceSearchFile`: the binding observed now is the one the preview bound.
        let observed = self.document_replace_binding(&planned.target.0, &planned.target.2);
        if observed != Ok(planned.open) {
            self.search.plan = None;
            return Err(Step::Refuse(replace::texts::FILE_REFUSED));
        }
        Ok(Some(Write {
            store,
            root,
            file: planned,
            replacement,
        }))
    }

    /// A file's write returned: the bound tab adopts the new text (its undo history resets
    /// when the text changed), the tree and Git follow a write, and the receipt.
    fn replace_file_end(
        &mut self,
        binding: Option<Binding>,
        path: &str,
        result: Result<Applied, ApplyFailure>,
        cx: &mut Context<Self>,
    ) -> Outcome {
        let wrote = match &result {
            Ok(applied) => applied.wrote,
            Err(ApplyFailure::Uncertain) => true,
            Err(ApplyFailure::Refused) => false,
        };
        if wrote {
            // `writeCount` moved: Git and Quick Open are revoked, the tree expires.
            self.quick_open_revoke(cx);
            self.git_sync(Some(crate::git_view::DiskChange::Saved), cx);
        }
        let outcome = match result {
            Ok(applied) => {
                if let Some(plan) = self.search.plan.as_mut() {
                    plan.pending.pop_front();
                    if plan.pending.is_empty() {
                        self.search.plan = None;
                    }
                }
                let adopted = match binding {
                    Some(binding) => self.document_replace_adopt(binding, path, applied, cx),
                    None => !self.document_holds(path),
                };
                if adopted {
                    Outcome::Confirmed(None)
                } else {
                    self.search.plan = None;
                    self.document_replace_lost(binding, cx);
                    Outcome::Uncertain(replace::texts::LOST)
                }
            }
            Err(ApplyFailure::Uncertain) => {
                self.search.plan = None;
                self.document_replace_lost(binding, cx);
                Outcome::Uncertain(replace::texts::LOST)
            }
            Err(ApplyFailure::Refused) => {
                self.search.plan = None;
                Outcome::Refused(replace::texts::FILE_REFUSED)
            }
        };
        cx.notify();
        outcome
    }

    /// The disclosure "Substituir ocorrências" of `surface` (only with matches): the field,
    /// the selection, "Gerar prévia" with its unavailable reason, and the preview region with
    /// its rows, receipts and buttons.
    fn replace_section(
        &mut self,
        surface: Surface,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = surface.key();
        let id = |part: &str| SharedString::from(format!("{key}-replace-{part}"));
        let tr = crate::i18n::tr(cx);
        let unavailable = self.replace_unavailable();
        let locked = self.editing() || self.window_closing();
        let s = &self.search;
        let ui = &s.surfaces[surface.index()];
        let index = surface.index();
        let open = ui.replace_open;
        let review = &s.review;
        let applying = review.applying;
        let field_focused = ui.replacement.read(cx).is_focused(window);
        let all = !s.matches.is_empty() && review.all_selected(s.matches.len());
        let field = div()
            .relative()
            .child(search_input(&ui.replacement, field_focused, m, t))
            .when(applying, |el| {
                el.opacity(0.5).child(
                    div()
                        .id(id("field-cover"))
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .occlude(),
                )
            });
        let select_all = div()
            .automation_id(id("all-row"))
            .flex()
            .items_center()
            .gap(m.px(6.0))
            .when(!applying, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| this.replace_select_all(!all, cx)))
            })
            .child(
                checkbox(id("all"), all)
                    .label(tr.t(replace::texts::SELECT_ALL))
                    .disabled(applying)
                    .on_toggle(cx.listener(|this, checked: &bool, _, cx| {
                        this.replace_select_all(*checked, cx)
                    })),
            )
            .child(tr.t(replace::texts::SELECT_ALL));
        // `.project-search details { color: muted }`: the buttons' text inherits it.
        let muted = t.text_muted;
        let preview_button = div().flex().child(
            button(id("preview"))
                .label(tr.t(replace::texts::PREVIEW))
                .text(12.0, 400.0)
                .foreground(muted)
                .disabled(unavailable.is_some())
                .on_click(cx.listener(|this, _, _, cx| this.replace_prepare(cx))),
        );
        let note: Option<AnyElement> = if review.preparing {
            Some(
                div()
                    .id(id("preparing"))
                    .accessible_role(gpui::Role::Status)
                    .my(m.px(8.0))
                    .child(tr.t(replace::texts::PREPARING))
                    .into_any_element(),
            )
        } else {
            unavailable.filter(|_| !applying).map(|reason| {
                div()
                    .id(id("unavailable"))
                    .my(m.px(8.0))
                    .child(tr.t(reason))
                    .into_any_element()
            })
        };
        let region = review.preview.as_ref().map(|preview| {
            // The header with the query and the replacement as code.
            let parts = replace::header_pieces(
                &tr.t(replace::texts::HEADER),
                &s.submitted,
                &review.replacement,
                &tr.t(replace::texts::EMPTY_TEXT),
            );
            let text: String = parts.iter().map(|(p, _)| p.as_str()).collect();
            let runs: Vec<gpui::TextRun> = parts
                .iter()
                .filter(|(p, _)| !p.is_empty())
                .map(|(p, mono)| gpui::TextRun {
                    len: p.len(),
                    font: if *mono {
                        gpui::font("Consolas")
                    } else {
                        gpui::font(geppui::UI_FONT)
                    },
                    color: t.text_muted,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                })
                .collect();
            let rows: Vec<AnyElement> = preview
                .files
                .iter()
                .map(|file| {
                    div()
                        .id(SharedString::from(format!("{key}-replace-row-{}", file.id)))
                        .accessible_role(gpui::Role::ListItem)
                        .child(tr.text(&replace::row_text(file, review.outcomes.get(&file.id))))
                        .into_any_element()
                })
                .collect();
            let writable = preview.writable();
            let confirm = review.confirm_shown().then(|| {
                div().flex().child(
                    button(id("confirm"))
                        .label(tr.t(replace::texts::CONFIRM))
                        .text(12.0, 400.0)
                        .foreground(muted)
                        .disabled(locked || !writable)
                        .on_click(cx.listener(|this, _, _, cx| this.replace_apply(cx))),
                )
            });
            let cancel = review.cancel_shown().then(|| {
                div().flex().child(
                    button(id("cancel"))
                        .label(tr.t(if applying {
                            replace::texts::INTERRUPT
                        } else {
                            replace::texts::CANCEL
                        }))
                        .text(12.0, 400.0)
                        .foreground(muted)
                        .on_click(cx.listener(|this, _, _, cx| this.replace_cancel(cx))),
                )
            });
            // The paragraphs' 8px margins collapse: one 8px gap between them and the list.
            div()
                .id(id("region"))
                .accessible(gpui::Role::Region, tr.t(replace::texts::REGION))
                .flex()
                .flex_col()
                .pt(m.px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(m.px(8.0))
                        .child(gpui::StyledText::new(text).with_runs(runs))
                        .when(preview.partial, |el| {
                            el.child(tr.t(replace::texts::PARTIAL))
                        })
                        .child(
                            div()
                                .id(id("rows"))
                                .accessible_role(gpui::Role::List)
                                .flex()
                                .flex_col()
                                .children(rows),
                        ),
                )
                .children(confirm)
                .children(cancel)
        });
        let content = div()
            .flex()
            .flex_col()
            .text_color(t.text_muted)
            .child(field_label(
                id("field-label"),
                tr.t(replace::texts::FIELD),
                &ui.replacement,
                cx,
            ))
            .child(field)
            .child(select_all)
            .child(preview_button)
            .children(note)
            .children(region);
        div()
            .mt(m.px(8.0))
            .text_color(t.text_muted)
            .child(
                disclosure(
                    SharedString::from(format!("{key}-replace")),
                    tr.t(replace::texts::DISCLOSURE),
                    open,
                )
                .color(t.text_muted)
                .on_toggle(cx.listener(move |this, open: &bool, _, cx| {
                    this.search.surfaces[index].replace_open = *open;
                    cx.notify();
                }))
                .child(content),
            )
            .into_any_element()
    }

    /// The trace's view of the replacement (names and texts only, never a path), its texts
    /// in the interface language.
    fn trace_replace(&self) -> serde_json::Value {
        let tr = crate::i18n::current();
        let s = &self.search;
        let r = &s.review;
        let files = r
            .preview
            .as_ref()
            .map(|p| p.files.as_slice())
            .unwrap_or(&[]);
        serde_json::json!({
            "open": Surface::ALL.map(|surface| s.surfaces[surface.index()].replace_open),
            "selected": r.selected.len(),
            "replacement": r.replacement,
            "unavailable": self.replace_unavailable().map(|reason| tr.t(reason)),
            "preparing": r.preparing,
            "applying": r.applying,
            "partial": r.preview.as_ref().map(|p| p.partial),
            "previewFiles": files.iter().map(|f| f.file.clone()).collect::<Vec<_>>(),
            "openTabs": files.iter().filter(|f| f.open.is_some()).map(|f| f.file.clone()).collect::<Vec<_>>(),
            "excluded": files.iter().filter(|f| f.excluded.is_some()).map(|f| f.file.clone()).collect::<Vec<_>>(),
            "outcomes": files
                .iter()
                .filter_map(|f| r.outcomes.get(&f.id).map(|o| (f.file.clone(), tr.text(&o.label()))))
                .collect::<std::collections::BTreeMap<_, _>>(),
            "rows": files.iter().map(|f| tr.text(&replace::row_text(f, r.outcomes.get(&f.id)))).collect::<Vec<_>>(),
        })
    }

    // ---- rendering -------------------------------------------------------------------------

    /// `SearchPanel`: the form, the policy, the excluded folders, the status, the feedback,
    /// the (unavailable) replacement and the results.
    pub(crate) fn search_panel(
        &mut self,
        surface: Surface,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let replace = (!self.search.matches.is_empty())
            .then(|| self.replace_section(surface, m, t, window, cx));
        let key = surface.key();
        let id = |part: &str| SharedString::from(format!("{key}-{part}"));
        let tr = crate::i18n::tr(cx);
        let locked = self.editing();
        let startable = self.search_startable();
        let s = &self.search;
        let ui = &s.surfaces[surface.index()];
        ui.relabel(tr, cx);
        let focused = |field: &Entity<TextField>| field.read(cx).is_focused(window);
        let (query_focused, path_focused, extensions_focused) = (
            focused(&ui.query),
            focused(&ui.path),
            focused(&ui.extensions),
        );
        let query_invalid = !s.query.is_empty() && !valid_query(&s.query);
        let filters_valid = s.filters.valid();
        let filters = div()
            .flex()
            .flex_col()
            .text_color(t.text_muted)
            .child(field_label(
                id("path-label"),
                tr.t(texts::PATH),
                &ui.path,
                cx,
            ))
            .child(locked_while(
                s.review.applying,
                id("path-cover"),
                search_input(&ui.path, path_focused, m, t),
            ))
            .child(field_label(
                id("extensions-label"),
                tr.t(texts::EXTENSIONS),
                &ui.extensions,
                cx,
            ))
            .child(locked_while(
                s.review.applying,
                id("extensions-cover"),
                search_input(&ui.extensions, extensions_focused, m, t),
            ))
            .when(!filters_valid, |el| {
                el.child(
                    div()
                        .id(id("filters-alert"))
                        .accessible_role(gpui::Role::Alert)
                        .my(m.px(8.0))
                        .child(tr.t(texts::FILTERS_INVALID)),
                )
            });
        let match_case = s.match_case;
        let applying = s.review.applying;
        let filters_open = ui.filters_open;
        let excluded_open = ui.excluded_open;
        let can_cancel = s.can_cancel();
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(m.px(6.0))
            .child(
                button(id("start"))
                    .label(tr.t(texts::START))
                    .text(12.0, 400.0)
                    .disabled(!startable)
                    .on_click(cx.listener(|this, _, _, cx| this.search_start(cx))),
            )
            .child(
                button(id("cancel"))
                    .label(tr.t(texts::CANCEL))
                    .text(12.0, 400.0)
                    .disabled(!can_cancel)
                    .on_click(cx.listener(|this, _, _, cx| this.search_cancel(cx))),
            )
            .when(surface == Surface::Panel, |el| {
                el.child(
                    button("code-search-window")
                        .label(tr.t(texts::OPEN_WINDOW))
                        .text(12.0, 400.0)
                        .on_click(cx.listener(|this, _, _, cx| this.search_open_window(cx))),
                )
            });
        let index = surface.index();
        let form = div()
            .flex()
            .flex_col()
            .gap(m.px(6.0))
            .child(field_label(
                id("query-label"),
                tr.t(texts::QUERY),
                &ui.query,
                cx,
            ))
            .child(locked_while(
                applying,
                id("query-cover"),
                search_input(&ui.query, query_focused, m, t),
            ))
            .when(query_invalid, |el| {
                el.child(div().my(m.px(8.0)).child(tr.t(texts::QUERY_INVALID)))
            })
            .child(
                div()
                    .automation_id(id("option"))
                    .flex()
                    .items_center()
                    .gap(m.px(6.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let checked = !this.search.match_case;
                        this.search_set_case(checked, cx);
                    }))
                    .child(
                        checkbox(id("match-case"), match_case)
                            .label(tr.t(texts::MATCH_CASE))
                            .disabled(applying)
                            .on_toggle(cx.listener(|this, checked: &bool, _, cx| {
                                this.search_set_case(*checked, cx);
                            })),
                    )
                    .child(tr.t(texts::MATCH_CASE)),
            )
            .child(
                disclosure(id("filters"), tr.t(texts::FILTERS), filters_open)
                    .color(t.text_muted)
                    .on_toggle(cx.listener(move |this, open: &bool, _, cx| {
                        this.search.surfaces[index].filters_open = *open;
                        cx.notify();
                    }))
                    .child(filters),
            )
            .child(actions);
        let status = (!s.submitted.is_empty()).then(|| {
            search::status_line(
                s.status,
                &s.submitted,
                s.page
                    .as_ref()
                    .map(|p| (p.found, p.files, p.skipped, p.reason)),
            )
        });
        let mark = mix(t.accent, t.surface, 0.42);
        let include = ui.replace_open;
        let applying_rows = s.review.applying;
        let results = (!s.matches.is_empty()).then(|| {
            let rows: Vec<AnyElement> = s
                .matches
                .iter()
                .enumerate()
                .map(|(i, found)| {
                    let selected =
                        include.then(|| (s.review.selected.contains(&found.id), applying_rows));
                    result_row(surface, i, found, locked, selected, mark, m, t, cx)
                })
                .collect();
            div()
                .id(id("results"))
                .accessible(gpui::Role::List, tr.t(texts::RESULTS))
                .my(m.px(8.0))
                .flex()
                .flex_col()
                .children(rows)
        });
        let content = div()
            .flex()
            .flex_col()
            .p(m.px(10.0))
            .child(form)
            .when(s.root.is_none(), |el| {
                el.child(div().mt(m.px(8.0)).child(tr.t(texts::NO_PROJECT)))
            })
            .child(
                div()
                    .mt(m.px(8.0))
                    .text_color(t.text_muted)
                    .child(tr.t(texts::POLICY)),
            )
            .child(
                div().mt(m.px(8.0)).child(
                    disclosure(id("excluded"), tr.t(texts::EXCLUDED), excluded_open)
                        .color(t.text_muted)
                        .on_toggle(cx.listener(move |this, open: &bool, _, cx| {
                            this.search.surfaces[index].excluded_open = *open;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .mt(m.px(8.0))
                                .text_color(t.text_muted)
                                .child(excluded_directories()),
                        ),
                ),
            )
            .when_some(status, |el, line| {
                el.child(
                    div()
                        .id(id("status"))
                        .accessible_role(gpui::Role::Status)
                        .mt(m.px(8.0))
                        .child(tr.text(&line)),
                )
            })
            .when_some(s.feedback.as_ref(), |el, feedback| {
                el.child(
                    div()
                        .id(id("feedback"))
                        .accessible_role(gpui::Role::Alert)
                        .mt(m.px(8.0))
                        .child(tr.text(feedback)),
                )
            })
            .children(replace)
            .children(results);
        div()
            .id(id(""))
            .accessible(gpui::Role::Region, tr.t(texts::TITLE))
            .size_full()
            .text_size(m.px(12.0))
            .line_height(m.px(16.0))
            .text_color(t.text)
            .child(
                // `.ui-scrollbar` on an `overflow: auto` box: an 11px custom bar with a
                // 5px pill and end arrows, only while the content overflows.
                geppui::scroll_area(id("scroll"), &ui.scroll)
                    .gutter(11.0, 5.0)
                    .arrows(true)
                    .auto_gutter()
                    .child(content),
            )
            .into_any_element()
    }

    /// The trace's view of the search: status, counts, results and whether the window is
    /// open (never a path), its texts in the interface language.
    pub(crate) fn trace_search(&self) -> serde_json::Value {
        let tr = crate::i18n::current();
        let s = &self.search;
        serde_json::json!({
            "status": s.status.as_str(),
            "query": s.submitted,
            "found": s.page.as_ref().map(|p| p.found),
            "files": s.page.as_ref().map(|p| p.files),
            "skipped": s.page.as_ref().map(|p| p.skipped),
            "reason": s.page.as_ref().and_then(|p| p.reason).map(|reason| tr.t(reason)),
            "results": s.matches.len(),
            "first": s.matches.first().map(|m| format!("{} {}:{}", m.file, m.line, m.column)),
            "feedback": s.feedback.as_ref().map(|feedback| tr.text(feedback)),
            "matchCase": s.match_case,
            "window": self.floating.is_open(Kind::Search),
            "replace": self.trace_replace(),
        })
    }
}

/// A field that takes no input while a replacement batch writes (`disabled`).
fn locked_while(locked: bool, id: SharedString, field: Div) -> Div {
    div().relative().child(field).when(locked, |el| {
        el.opacity(0.5).child(
            div()
                .id(id)
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .occlude(),
        )
    })
}

/// One result (`li`): with "Substituir ocorrências" open, its "Incluir na substituição"
/// checkbox (`selected`: checked and disabled), then the `button.search-result` with
/// `{file} L:C` and the snippet with its highlight.
#[allow(clippy::too_many_arguments)]
fn result_row(
    surface: Surface,
    index: usize,
    found: &SearchMatch,
    locked: bool,
    selected: Option<(bool, bool)>,
    mark: Hsla,
    m: Metrics,
    t: Theme,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let button = result_button(surface, index, found, locked, mark, m, t, cx);
    let Some((checked, disabled)) = selected else {
        return button;
    };
    let id = found.id;
    let include = div()
        .automation_id(format!("{}-include-row-{index}", surface.key()))
        .flex()
        .items_center()
        .gap(m.px(6.0))
        .when(!disabled, |el| {
            el.on_click(cx.listener(move |this, _, _, cx| this.replace_select(id, !checked, cx)))
        })
        .child(
            checkbox(
                SharedString::from(format!("{}-include-{index}", surface.key())),
                checked,
            )
            .label(crate::i18n::text(&replace::include_label(
                &found.file,
                found.line,
                found.column,
            )))
            .disabled(disabled)
            .on_toggle(
                cx.listener(move |this, value: &bool, _, cx| this.replace_select(id, *value, cx)),
            ),
        )
        .child(crate::i18n::t(replace::texts::INCLUDE));
    div()
        .flex()
        .flex_col()
        .child(include)
        .child(button)
        .into_any_element()
}

/// `button.search-result`: `{file} L:C` and the snippet with its highlight.
#[allow(clippy::too_many_arguments)]
fn result_button(
    surface: Surface,
    index: usize,
    found: &SearchMatch,
    locked: bool,
    mark: Hsla,
    m: Metrics,
    t: Theme,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let key = SharedString::from(format!("{}-result-{index}", surface.key()));
    let focus: FocusHandle = geppui::button::registered_focus(&key, cx);
    let label = crate::i18n::text(&search::result_label(&found.file, found.line, found.column));
    let snippet = &found.snippet;
    let start = char_to_byte(snippet, found.highlight_start);
    let end = char_to_byte(snippet, found.highlight_end).max(start);
    let run = |len: usize, bold: bool| gpui::TextRun {
        len,
        font: gpui::Font {
            weight: if bold {
                gpui::FontWeight::BOLD
            } else {
                gpui::FontWeight::NORMAL
            },
            ..gpui::font("Consolas")
        },
        color: t.text,
        background_color: bold.then_some(mark),
        underline: None,
        strikethrough: None,
    };
    let runs: Vec<gpui::TextRun> = [
        (start, false),
        (end - start, true),
        (snippet.len() - end, false),
    ]
    .into_iter()
    .filter(|(len, _)| *len > 0)
    .map(|(len, bold)| run(len, bold))
    .collect();
    let id = found.id;
    let ring = t.ring;
    div()
        .automation_id(key)
        .accessible(gpui::Role::Button, label)
        .when(!locked, |el| {
            el.track_focus(&focus)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.search_open(id, cx)))
        })
        .when(locked, |el| el.opacity(0.5))
        .focus_visible(move |s| {
            s.shadow(vec![
                gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                    .spread_radius(gpui::px(2.0)),
            ])
        })
        .w_full()
        .min_w_0()
        .px(m.px(3.0))
        .py(m.px(5.0))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(m.px(3.0))
                .child(SharedString::from(found.file.clone()))
                .child(
                    div()
                        .flex_none()
                        .text_size(m.px(10.0))
                        .text_color(t.text_muted)
                        .whitespace_nowrap()
                        .child(SharedString::from(format!(
                            "{}:{}",
                            found.line, found.column
                        ))),
                ),
        )
        .child(
            div()
                .text_size(m.px(11.0))
                .line_height(m.px(13.0))
                .child(gpui::StyledText::new(snippet.clone()).with_runs(runs)),
        )
        .into_any_element()
}
