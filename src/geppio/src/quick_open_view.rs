//! Quick Open, "Abrir arquivo do projeto".
//!
//! - **Opening**: the rail's "Abrir arquivo do projeto..." or Ctrl+P in the GeppIO Code
//!   shell, with a project, outside Edit and while the Explorer, the documents and Git's
//!   interactive work are idle. Ctrl+P is ignored when repeated, with Shift, Alt or Meta,
//!   while a menu, popover or dialog is open, and while the focus is in the terminal, the
//!   editor, a text field, a checkbox or a floating window.
//! - **Inventory** ([`search_fs::run_inventory`]): one per open dialog, started 150 ms
//!   after the first valid term; later terms rank the same inventory (read from memory,
//!   again every 100 ms while it runs). Names and identity chains only: no source byte is
//!   read. Closing the dialog revokes it; a changed root or an Explorer write closes it.
//! - **Keyboard**: the field has the initial focus; Enter opens the first result,
//!   ArrowDown moves into the list, ArrowUp/Down move between rows and ArrowUp on the first
//!   row returns to the field; Escape closes, except while a file opens. Closing returns the
//!   focus to the opener (the rail button when there was none); an open file takes it.
//! - **Opening a file** ([`search_fs::open_inventoried`], then
//!   [`Workbench::document_adopt_found`]): the root, the file's chain before and after the
//!   read; an open tab of the same file keeps its model and undo history.
use std::sync::Arc;
use std::time::Duration;

use geppio_core::document::DocumentError;
use geppio_core::document::registry::Location;
use geppio_core::explorer::NodeId;
use geppio_core::search::quick_open::{self, DEBOUNCE_MS, FIELD, LIST, POLL_MS, TITLE};
use geppio_core::search::scan::{Job, QuickData, QuickPage, Slot, SystemClock};
use geppio_core::search::{SEARCH_LIMITS, Status, valid_query};
use geppui::{Accessible, Announce, AutomationId, Metrics, TextField, Theme, css_weight, dialog};
use gpui::{
    AnyElement, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Task, Window, div, prelude::FluentBuilder,
};

use crate::i18n::{self, Text};
use crate::said::{Notice, Saying};
use crate::search_fs::{self, OpenFailure};
use crate::workbench::Workbench;

/// The dialog's session (`QuickOpenSession`).
pub struct QuickOpenUi {
    pub visible: bool,
    pub field: Entity<TextField>,
    pub query: String,
    pub page: Option<QuickPage>,
    pub error: Option<Text>,
    pub opening: bool,
    pub(crate) root: Option<NodeId>,
    /// The window's one inventory scanner: the current job, and whether a scan task still
    /// runs.
    scanner: Slot<QuickData>,
    /// The root the current inventory lists (opens refuse another grant's root).
    job_root: Option<NodeId>,
    /// A fetch waits for the previous inventory task to return (one scanner per window).
    pending: bool,
    next_job: u64,
    generation: u64,
    timer: Option<Task<()>>,
    saying: Saying,
    /// Where the focus returns when the dialog closes.
    opener: Option<FocusHandle>,
    scroll: ScrollHandle,
}

/// The row `i`'s control id.
fn row_id(i: usize) -> SharedString {
    SharedString::from(format!("quick-open-row-{i}"))
}

impl QuickOpenUi {
    pub fn new(cx: &mut Context<Workbench>) -> Self {
        let field = cx.new(|cx| {
            TextField::new("quick-open-query", cx)
                .font(13.0, 17.0)
                .max_length(SEARCH_LIMITS.query)
        });
        cx.subscribe(&field, |this, field, event, cx| match event {
            geppui::TextFieldEvent::Changed => {
                let text = field.read(cx).text().to_owned();
                this.quick_open_query(text, cx);
            }
            geppui::TextFieldEvent::Submitted => this.quick_open_first(cx),
        })
        .detach();
        Self {
            visible: false,
            field,
            query: String::new(),
            page: None,
            error: None,
            opening: false,
            root: None,
            scanner: Slot::default(),
            job_root: None,
            pending: false,
            next_job: 0,
            generation: 0,
            timer: None,
            saying: Saying::Over,
            opener: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// `reset()`: older replies apply nothing and the inventory is revoked.
    fn reset(&mut self) {
        self.generation += 1;
        self.timer = None;
        self.saying = Saying::Over;
        self.pending = false;
        self.scanner.revoke();
        self.job_root = None;
    }

    /// The status line: the prompt, a search that runs, its answer, or what was refused.
    fn line(&self) -> Text {
        let page = self.page.as_ref();
        quick_open::status_line(
            self.opening,
            self.error.as_ref(),
            &self.query,
            page.map(|p| (p.status, p.items.len(), p.truncated)),
        )
    }

    /// Whether the line answers what was typed.
    fn answers(&self) -> bool {
        let page = self.page.as_ref();
        let ended = page.is_some_and(|page| page.status != Status::Running);
        self.error.is_some() || ended
    }

    /// Whether something still waits for time to pass: a search to start or go on, or the
    /// typing to stop.
    #[cfg(test)]
    pub(crate) fn waits(&self) -> bool {
        let page = self.page.as_ref();
        matches!(self.saying, Saying::Typing(_))
            || page.is_some_and(|page| page.status == Status::Running)
    }

    /// `closed`.
    fn closed(&mut self, cx: &mut Context<Workbench>) {
        self.visible = false;
        self.query.clear();
        self.page = None;
        self.error = None;
        self.field.update(cx, |f, cx| f.set_text("", cx));
    }
}

impl Workbench {
    /// The session is `busy` (the Explorer or the documents hold the disk).
    fn quick_open_busy(&self) -> bool {
        self.explorer.busy || self.documents.busy
    }

    /// Opening a file also waits for what the document transaction waits for: an Explorer
    /// write, an index write and the window close.
    fn quick_open_locked(&self) -> bool {
        self.editing() || self.documents_disabled() || self.explorer_disabled()
    }

    /// The rail button is enabled: a project, idle sessions, no Git interaction or
    /// comparison, outside Edit.
    pub(crate) fn quick_open_available(&self) -> bool {
        self.quick_open.root.is_some()
            && !self.quick_open_busy()
            && !self.window_closing()
            && !self.git.interactive
            && self.git.comparison.is_none()
            && !self.editing()
    }

    /// `quickOpenBlocked()` and the open modal or popover check.
    fn quick_open_blocked(&self) -> bool {
        self.menu.is_some()
            || self.git.interactive
            || self.git.comparison.is_some()
            || self.explorer.form.is_some()
            || self.removing.is_some()
            || self.editing()
            || self.regions.resizing.is_some()
    }

    /// `show()`: the dialog opens with its field focused.
    pub(crate) fn quick_open_show(
        &mut self,
        opener: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> bool {
        let q = &self.quick_open;
        if q.root.is_none()
            || self.editing()
            || self.quick_open_busy()
            || self.window_closing()
            || q.opening
            || q.visible
            || self.quick_open_blocked()
        {
            return false;
        }
        self.quick_open.visible = true;
        self.quick_open.opener = opener;
        self.pending_text_focus = Some(self.quick_open.field.clone());
        cx.notify();
        true
    }

    /// `dismiss()`: closes and revokes the inventory (not while a file opens); the focus
    /// returns to the opener, else to the rail button.
    pub(crate) fn quick_open_dismiss(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let q = &mut self.quick_open;
        if !q.visible || q.opening {
            return;
        }
        q.reset();
        q.closed(cx);
        let target = q
            .opener
            .take()
            .unwrap_or_else(|| self.controls.handle("code-quick-open", cx));
        match window {
            Some(window) => window.focus(&target, cx),
            None => self.pending_handle_focus = Some(target),
        }
        cx.notify();
    }

    /// `setQuery`: the list empties, an invalid term says so, a valid one is ranked after
    /// the debounce.
    fn quick_open_query(&mut self, query: String, cx: &mut Context<Self>) {
        let locked = self.editing();
        let q = &mut self.quick_open;
        if !q.visible || q.opening || locked || query == q.query {
            return;
        }
        let valid = valid_query(&query);
        q.timer = None;
        q.page = None;
        q.error = (!query.is_empty() && !valid).then(|| quick_open::INVALID.into());
        q.query = query;
        if valid {
            self.quick_open_schedule(DEBOUNCE_MS, cx);
        }
        self.quick_open.saying = Saying::typing(cx, |this, cx| {
            this.quick_open.saying = Saying::Due;
            this.quick_open_say(cx);
        });
        cx.notify();
    }

    /// Says the answer to what was typed, if it is due and there.
    fn quick_open_say(&mut self, cx: &mut Context<Self>) {
        let q = &mut self.quick_open;
        if matches!(q.saying, Saying::Due) && q.answers() {
            q.saying = Saying::Over;
            let line = q.line();
            self.say(Announce::Status, &line, cx);
        }
    }

    fn quick_open_schedule(&mut self, ms: u64, cx: &mut Context<Self>) {
        let generation = self.quick_open.generation;
        self.quick_open.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms))
                .await;
            let _ = this.update(cx, |this, cx| this.quick_open_fetch(generation, cx));
        }));
    }

    /// `fetch()`: starts the dialog's inventory once, then ranks it for the current term.
    fn quick_open_fetch(&mut self, generation: u64, cx: &mut Context<Self>) {
        let locked = self.editing();
        let q = &self.quick_open;
        if generation != q.generation
            || q.root.is_none()
            || !valid_query(&q.query)
            || !q.visible
            || q.opening
            || locked
        {
            return;
        }
        let job = match q.scanner.current() {
            Some(job) => job,
            None => {
                // One scanner per window: a revoked inventory still returning comes first.
                if q.scanner.scanning() {
                    self.quick_open.pending = true;
                    return;
                }
                let Some(Some((root, store))) = self.explorer.terminal_grant() else {
                    // The Explorer holds the grant for a moment: try again.
                    self.quick_open_schedule(POLL_MS, cx);
                    return;
                };
                if Some(root) != self.quick_open.root {
                    return;
                }
                let q = &mut self.quick_open;
                q.next_job += 1;
                let job = Arc::new(Job::quick(
                    q.next_job,
                    SEARCH_LIMITS,
                    Box::new(SystemClock::start()),
                ));
                q.scanner.begin(job.clone());
                q.job_root = Some(root);
                let scan = job.clone();
                let task = cx
                    .background_executor()
                    .spawn(async move { search_fs::run_inventory(&scan, &store, root) });
                cx.spawn(async move |this, cx| {
                    task.await;
                    let _ = this.update(cx, |this, cx| {
                        let q = &mut this.quick_open;
                        q.scanner.finished();
                        if std::mem::take(&mut q.pending) {
                            let generation = q.generation;
                            this.quick_open_fetch(generation, cx);
                        }
                    });
                })
                .detach();
                job
            }
        };
        let page = job.quick_page(&self.quick_open.query);
        let running = page.status == Status::Running;
        self.quick_open.page = Some(page);
        self.quick_open.error = None;
        if running {
            self.quick_open_schedule(POLL_MS, cx);
        }
        self.quick_open_say(cx);
        cx.notify();
    }

    /// Enter in the field: the first result.
    fn quick_open_first(&mut self, cx: &mut Context<Self>) {
        if self.quick_open_busy() {
            return;
        }
        if let Some(&(id, _)) = self.quick_open.page.as_ref().and_then(|p| p.items.first()) {
            self.quick_open_open(id, cx);
        }
    }

    /// `open(id)`: the file opens through the document transaction; the dialog closes and
    /// the editor takes the focus on success.
    fn quick_open_open(&mut self, id: u64, cx: &mut Context<Self>) {
        let locked = self.quick_open_locked();
        let busy = self.quick_open_busy();
        let q = &self.quick_open;
        let listed = q
            .page
            .as_ref()
            .is_some_and(|p| p.items.iter().any(|(item, _)| *item == id));
        if !listed || !q.visible || busy || q.opening || locked {
            return;
        }
        let Some(target) = q.scanner.current().and_then(|job| job.quick_target(id)) else {
            return;
        };
        let Some(Some((root, store))) = self.explorer.terminal_grant() else {
            return;
        };
        // The person has the answer: what is said from here on is what became of the file.
        self.quick_open.saying = Saying::Over;
        let q = &self.quick_open;
        // The grant must still be the root the dialog and its inventory belong to.
        if Some(root) != q.root || Some(root) != q.job_root {
            let stale = DocumentError::Stale.message().into();
            self.say(Announce::Alert, &stale, cx);
            self.quick_open.error = Some(stale);
            return;
        }
        let generation = q.generation;
        self.quick_open.opening = true;
        self.quick_open.timer = None;
        self.document_begin(cx);
        let task = cx.background_executor().spawn(async move {
            search_fs::open_inventoried(&store, root, &target.file, &target.chain)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.quick_open_opened(generation, root, result, cx)
            });
        })
        .detach();
        cx.notify();
    }

    fn quick_open_opened(
        &mut self,
        generation: u64,
        root: NodeId,
        result: Result<search_fs::Found, OpenFailure>,
        cx: &mut Context<Self>,
    ) {
        self.quick_open.opening = false;
        let current = generation == self.quick_open.generation;
        let error = match result {
            Err(OpenFailure::Expired) => {
                let q = &mut self.quick_open;
                if current {
                    q.reset();
                    q.page = None;
                }
                Some(DocumentError::Stale.message())
            }
            Err(OpenFailure::Stale) => Some(DocumentError::Stale.message()),
            Err(OpenFailure::Document(code)) => Some(code.message()),
            Ok((opened, names)) => {
                let location = Some(Location {
                    root: root.0,
                    names,
                });
                self.document_adopt_found(opened, location, None, cx).err()
            }
        };
        self.document_end(cx);
        if !self.quick_open.visible {
            self.quick_open.reset();
            cx.notify();
            return;
        }
        if !current {
            cx.notify();
            return;
        }
        match error {
            Some(message) => {
                self.documents.notice = Some(Notice::refused(message));
                self.quick_open.error = Some(message.into());
                if self
                    .quick_open
                    .page
                    .as_ref()
                    .is_some_and(|p| p.status == Status::Running)
                {
                    self.quick_open_schedule(POLL_MS, cx);
                }
            }
            None => {
                let q = &mut self.quick_open;
                q.reset();
                q.closed(cx);
                q.opener = None;
                if let Some(editor) = self.documents.active_editor() {
                    self.pending_handle_focus = Some(gpui::Focusable::focus_handle(editor, cx));
                }
            }
        }
        cx.notify();
    }

    /// The root or the tree changed: the dialog closes and its inventory goes.
    pub(crate) fn quick_open_sync(&mut self, mutated: bool, cx: &mut Context<Self>) {
        let root = self.explorer.session().root().map(|r| r.id);
        let q = &mut self.quick_open;
        if root == q.root && !mutated {
            return;
        }
        q.reset();
        if !q.opening {
            q.closed(cx);
        }
        q.root = root;
        cx.notify();
    }

    /// The window is closing: the dialog closes and its inventory is revoked.
    pub(crate) fn quick_open_revoke(&mut self, cx: &mut Context<Self>) {
        let q = &mut self.quick_open;
        q.reset();
        if !q.opening {
            q.closed(cx);
        }
    }

    /// Ctrl+P in the GeppIO Code shell; `true` when it opened the dialog.
    pub(crate) fn quick_open_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        let m = &k.modifiers;
        if k.key != "p" || !m.control || m.shift || m.alt || m.platform || m.function {
            return false;
        }
        if event.is_held || !self.code_active() || self.quick_open_blocked() {
            return false;
        }
        // The terminal, the editor, text fields, checkboxes and dialogs keep their keys.
        let contexts = window.context_stack();
        if contexts.iter().any(|c| {
            c.contains("TextField")
                || c.contains("CodeEditor")
                || c.contains("Terminal")
                || c.contains("FloatingWindow")
        }) {
            return false;
        }
        let checkbox = ["code-search-match-case", "window-search-match-case"]
            .iter()
            .any(|id| self.controls.handle(*id, cx).is_focused(window));
        if checkbox {
            return false;
        }
        let opener = window.focused(cx).filter(|f| *f != self.focus);
        self.quick_open_show(opener, cx)
    }

    /// Keys while the dialog is open: Escape closes it (not while a file opens); every key
    /// stays inside the modal dialog. Returns whether the dialog is open.
    pub(crate) fn quick_open_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.quick_open.visible {
            return false;
        }
        if event.keystroke.key == "escape" && !event.is_held {
            self.quick_open_dismiss(Some(window), cx);
        }
        true
    }

    /// ArrowDown in the field moves into the list.
    fn quick_open_field_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &event.keystroke;
        if k.key != "down" || k.modifiers.modified() || self.quick_open_busy() {
            return;
        }
        if self
            .quick_open
            .page
            .as_ref()
            .is_some_and(|p| !p.items.is_empty())
        {
            cx.stop_propagation();
            window.focus(&self.controls.handle(row_id(0), cx), cx);
        }
    }

    /// ArrowUp/Down between the rows; ArrowUp on the first row returns to the field.
    fn quick_open_list_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &event.keystroke;
        if !matches!(k.key.as_str(), "up" | "down") {
            return;
        }
        let count = self.quick_open.page.as_ref().map_or(0, |p| p.items.len());
        let Some(i) = (0..count).find(|i| self.controls.handle(row_id(*i), cx).is_focused(window))
        else {
            return;
        };
        cx.stop_propagation();
        if k.key == "up" && i == 0 {
            let handle = gpui::Focusable::focus_handle(&self.quick_open.field, cx);
            window.focus(&handle, cx);
        } else {
            let next = if k.key == "up" {
                i - 1
            } else {
                (i + 1).min(count - 1)
            };
            window.focus(&self.controls.handle(row_id(next), cx), cx);
        }
    }

    /// The dialog (`Dialog` with `.quick-open-dialog`).
    pub(crate) fn quick_open_dialog(
        &mut self,
        m: Metrics,
        t: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let q = &self.quick_open;
        if !q.visible {
            return None;
        }
        let busy = self.quick_open_busy();
        // The field's accessible name follows the interface language.
        q.field.update(cx, |f, _| f.relabel(i18n::t(FIELD), ""));
        let focused = q.field.read(cx).is_focused(window);
        let page = q.page.as_ref();
        let status = i18n::text(&quick_open::status_line(
            q.opening,
            q.error.as_ref(),
            &q.query,
            page.map(|p| (p.status, p.items.len(), p.truncated)),
        ));
        let field_focus = gpui::Focusable::focus_handle(&q.field, cx);
        let ring = t.ring;
        let rows: Vec<AnyElement> = page
            .map(|p| p.items.as_slice())
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(i, (id, file))| {
                let id = *id;
                let file = geppui::own_order(file.clone());
                let focus = self.controls.handle(row_id(i), cx);
                div()
                    .automation_id(row_id(i))
                    .accessible(gpui::Role::Button, file.clone())
                    .when(!busy, |el| {
                        el.track_focus(&focus).cursor_pointer().on_click(
                            cx.listener(move |this, _, _, cx| this.quick_open_open(id, cx)),
                        )
                    })
                    .when(busy, |el| el.opacity(0.5))
                    .when(!busy, |el| el.hover(move |s| s.bg(t.control_hover)))
                    // `:focus-visible` with `outline-offset: -2px`: the ring sits inside.
                    .border(m.border(2.0))
                    .border_color(gpui::transparent_black())
                    .focus_visible(move |s| s.bg(t.control_hover).border_color(ring))
                    .flex()
                    .items_center()
                    .w_full()
                    .min_h(m.px(38.0))
                    .px(m.px(9.0))
                    .py(m.px(7.0))
                    .rounded(m.px(7.0))
                    .text_size(m.px(13.0))
                    .line_height(m.px(20.0))
                    .child(div().min_w_0().child(file))
                    .into_any_element()
            })
            .collect();
        let view = cx.entity().downgrade();
        let dismiss = move |window: &mut Window, cx: &mut gpui::App| {
            let _ = view.update(cx, |this, cx| this.quick_open_dismiss(Some(window), cx));
        };
        let field = div()
            .relative()
            .w_full()
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                this.quick_open_field_key(e, window, cx)
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(m.px(23.0))
                    .text_color(t.text)
                    .cursor_text()
                    .when(busy, |el| el.opacity(0.5))
                    .child(div().flex_1().min_w_0().child(q.field.clone())),
            )
            .when(focused, |el| {
                el.child(
                    div()
                        .absolute()
                        .top(m.px(-2.0))
                        .left(m.px(-2.0))
                        .right(m.px(-2.0))
                        .bottom(m.px(-2.0))
                        .border(m.border(2.0))
                        .border_color(ring),
                )
            });
        let list = div()
            .automation_id("quick-open-results")
            .accessible(gpui::Role::List, i18n::t(LIST))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                this.quick_open_list_key(e, window, cx)
            }))
            .child(
                geppui::scroll_area("quick-open-scroll", &q.scroll)
                    .gutter(11.0, 5.0)
                    .arrows(true)
                    .auto_gutter()
                    .child(div().flex().flex_col().children(rows)),
            );
        let max_list = (self.viewport.1 as f32 * 0.5).min(24.0 * 16.0);
        Some(
            dialog("quick-open", i18n::t(TITLE))
                .initial_focus(&field_focus)
                .on_dismiss(dismiss)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(m.px(3.0))
                        .text_size(m.px(13.0))
                        .font_weight(css_weight(600.0))
                        .child(i18n::t(FIELD))
                        .child(div().font_weight(css_weight(400.0)).child(field)),
                )
                .child(
                    Announce::Quiet.show(
                        div()
                            .automation_id("quick-open-status")
                            .mt(m.px(8.0))
                            .mb(m.px(8.2))
                            .text_color(t.text_muted),
                        status,
                    ),
                )
                .child(div().max_h(m.px(max_list)).flex().flex_col().child(list))
                .into_any_element(),
        )
    }

    /// The trace's view of Quick Open: visibility, status line (in the interface language),
    /// result count and focus.
    pub(crate) fn trace_quick_open(&self, window: &Window, cx: &gpui::App) -> serde_json::Value {
        let q = &self.quick_open;
        let page = q.page.as_ref();
        let count = page.map_or(0, |p| p.items.len());
        let focus = if q.field.read(cx).is_focused(window) {
            Some("field".to_owned())
        } else {
            geppui::focus::focused(window, cx)
                .filter(|id| id.starts_with("quick-open-row-"))
                .map(|id| id.replace("quick-open-row-", "row:"))
        };
        serde_json::json!({
            "visible": q.visible,
            "status": q.visible.then(|| i18n::text(&q.line())),
            "count": count,
            "items": page.map(|p| p.items.iter().map(|(_, f)| f.clone()).collect::<Vec<_>>()),
            "focus": focus,
            "inventory": q.scanner.current().is_some(),
            "settling": matches!(q.saying, Saying::Typing(_)),
        })
    }
}
