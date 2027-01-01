//! "Projects", the window with the projects that GeppIO knows ([`crate::projects_fs`]): each with its
//! path, whether the person trusts it and who may see it. "Manage projects…" of the project's menu
//! opens it, and the menu of a row is the only way to the question about a folder
//! ([`geppio_app_core::protected::trust`]).
//!
//! - **It shows what this run knows** ([`Projects::listed`]), read again as it opens and after each
//!   thing that the person does here. The file and the drives are asked off the interface's thread.
//! - **What gives is asked first**: "Trust…" and "Who can see…" have the folder looked at, then the
//!   question comes, and its answer is taken with one more look. Nothing comes of a question when
//!   this window is gone by then.
//! - **What takes away asks nothing** and counts at once, for the plugins too. A row whose change is
//!   not in the file says so.
//! - **What went wrong is told here**, above the list, and an end that was not saved also in the
//!   bell, by whoever is told that something is over, also when this window is gone by then.
//! - **A menu is for the row as it was when it opened**: it closes when it would have another item.

use std::rc::Rc;

use geppio_app_core::protected::{self, Allowed, Choosable};
use geppio_app_core::text::own_path;
use geppio_core::projects::{Folder, ProjectId, Visibility};
use geppio_i18n::plural;
use geppui::list::RowKey;
use geppui::{
    AnchorHandle, Announce, AutomationId, ListRows, ListState, Metrics, Ring, RowHeights, RowState,
    SelectionMode, Theme, anchor_probe, badge, button, css_weight, dialog, empty_state, fonts,
    icon, list, menu_item, own_order, popover, titled, wrapped_text,
};
use gpui::{
    AnyElement, App, AppContext, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Window, div, prelude::FluentBuilder,
};

use crate::host_fs::{self, HostFs};
use crate::i18n::{Msg, Tr, tr};
use crate::panels::Menu;
use crate::projects_fs::{Held, Listed, Projects, Refused, Row, Shown, Taking, Trusts};
use crate::workbench::Workbench;

/// The height of a row, of what the panel has around the rows and of the message above them, in CSS
/// pixels.
const ROW: f32 = 54.0;
const AROUND: f32 = 84.0;
const NOTE: f32 = 52.0;
/// Where the names of the projects and the other texts of the panel begin.
const TEXT: f32 = 22.0;
/// What a marked row leaves free at each side: as much as the list keeps for its scroll bar.
const SIDE: f32 = 15.0;
/// The width of the line around the row that has the keyboard.
const RING: f32 = 2.0;
/// How low and how high the panel is, whatever is in it.
const HEIGHTS: (f32, f32) = (230.0, 560.0);

type Close = Rc<dyn Fn(&mut Window, &mut App)>;
/// Who is told that something is over that was done with the list.
type Over = Rc<dyn Fn(&mut App)>;
/// What an item of a row's menu does with its project.
type Act = fn(&mut ProjectsView, ProjectId, &mut Window, &mut Context<ProjectsView>);
/// The plugins that the person can choose now, by the window's record of them.
type ToChoose = Rc<dyn Fn(&App) -> Vec<Choosable>>;

/// A project as its row shows it.
struct Line {
    key: RowKey,
    id: ProjectId,
    name: SharedString,
    path: SharedString,
    trusts: Trusts,
    trust: SharedString,
    /// Whether any plugin sees it.
    is_shared: bool,
    who: SharedString,
    is_open: bool,
    is_unsaved: bool,
}

/// What there is to show.
enum Shows {
    /// Nobody read the list yet, or it could not be read now.
    Nothing,
    /// The file cannot be read.
    Damaged,
    Lines(Rc<[Line]>),
}

pub(crate) struct ProjectsView {
    projects: Projects,
    to_choose: ToChoose,
    over: Over,
    close: Close,
    shows: Shows,
    /// The number of the readings of `shows`.
    revision: u64,
    /// The projects that had a row, each at the place that is its key.
    keys: Vec<ProjectId>,
    list: ListState,
    /// The focus of the list.
    focus: FocusHandle,
    /// The focus goes to the list as soon as there is one.
    goes_to_list: bool,
    /// The project whose menu is open, and where its row has the dots.
    menu: Option<ProjectId>,
    dots: AnchorHandle,
    /// A folder is looked at for a question, or the question shows.
    asking: bool,
    note: Option<Msg>,
}

/// What the person is told when nothing came of "Trust…" or "Who can see…", before the question.
fn not_asked(refused: Refused) -> Option<Msg> {
    match refused {
        Refused::Changed => Some(Msg::ProjectsOtherFolder),
        other => not_allowed(other),
    }
}

/// What they are told when nothing came of their answer.
fn not_allowed(refused: Refused) -> Option<Msg> {
    match refused {
        // Its row is gone, which says it; and the other two are of no answer.
        Refused::NotListed | Refused::Open | Refused::NotRead => None,
        Refused::Unreachable => Some(Msg::ProjectsUnreachable),
        Refused::Changed => Some(Msg::ProjectsChanged),
        Refused::NotSaved => Some(Msg::ProjectsAnswerNotSaved),
    }
}

/// What they are told of what was taken away. The row says of itself what is not saved, but one that
/// left the list has none.
fn not_taken(refused: Refused) -> Option<Msg> {
    match refused {
        Refused::Open => Some(Msg::ProjectsRemoveOpen),
        Refused::NotSaved => Some(Msg::ProjectsChangeNotSaved),
        _ => None,
    }
}

/// The folder of a project held open on the disk.
fn hold(folder: &Folder) -> Option<Box<dyn Held>> {
    let held = host_fs::hold(folder.path(), folder.chain())?;
    Some(Box::new(held))
}

impl Workbench {
    /// "Manage projects…" of the project's menu: that closes, and the window opens in its place.
    pub(crate) fn manage_projects(&mut self, cx: &mut Context<Self>) {
        let trigger = self.panels.trigger.clone();
        self.set_menu(Some(Menu::Projects), trigger, None, cx);
        let (projects, close) = (self.explorer.projects().clone(), self.close_handler(cx));
        let (window, told) = (cx.weak_entity(), cx.weak_entity());
        let to_choose = move |cx: &App| {
            let choose = |wb: &Self, cx: &App| wb.plugins.to_choose(wb.explorer.projects(), cx);
            window.read_with(cx, choose).unwrap_or_default()
        };
        let over = move |cx: &mut App| {
            let _ = told.update(cx, |this, cx| this.projects_done(cx));
        };
        let view = cx.new(|cx| ProjectsView::new(projects, to_choose, over, close, cx));
        self.panels.projects = Some(view);
    }

    /// The window, while it is open. A folder that was registered shows in it ([`Self::projects_changed`]).
    pub(crate) fn projects_dialog(&self) -> Option<Entity<ProjectsView>> {
        self.panels.projects.clone()
    }

    /// The list of projects may have changed for another reason than what the person did in its
    /// window: the registration of a folder is over, for which the file `was_read` or not.
    pub(crate) fn projects_changed(&self, was_read: bool, cx: &mut Context<Self>) {
        if let Some(view) = &self.panels.projects {
            view.update(cx, |view, cx| view.changed(was_read, cx));
        }
    }
}

impl ProjectsView {
    pub(crate) fn new(
        projects: Projects,
        to_choose: impl Fn(&App) -> Vec<Choosable> + 'static,
        over: impl Fn(&mut App) + 'static,
        close: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            projects,
            to_choose: Rc::new(to_choose),
            over: Rc::new(over),
            close: Rc::new(close),
            shows: Shows::Nothing,
            revision: 0,
            keys: Vec::new(),
            list: ListState::new(RowHeights::Uniform(ROW), SelectionMode::Single),
            focus: cx.focus_handle(),
            goes_to_list: true,
            menu: None,
            dots: AnchorHandle::default(),
            asking: false,
            note: None,
        };
        this.refresh(cx);
        let looked = |was_read: bool, this: &mut Self| {
            let note = match this.projects.listed() {
                Listed::Unread => Msg::ProjectsNotRead,
                Listed::Projects(_) => Msg::ProjectsNotReadAgain,
                // That is said in the place of the rows.
                Listed::Unreadable => return,
            };
            if !was_read {
                this.note = Some(note);
            }
        };
        this.does(|projects| projects.look(), looked, cx);
        this
    }

    /// Something else did something with the list, and the file `was_read` for it or not.
    fn changed(&mut self, was_read: bool, cx: &mut Context<Self>) {
        self.refresh(cx);
        if was_read {
            let is_that =
                |note: &mut Msg| matches!(note, Msg::ProjectsNotRead | Msg::ProjectsNotReadAgain);
            self.note.take_if(is_that);
        }
    }

    /// Shows the list as this run knows it now.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let offered = self.offers();
        self.shows = match self.projects.listed() {
            Listed::Unread => Shows::Nothing,
            Listed::Unreadable => Shows::Damaged,
            Listed::Projects(rows) => {
                let tr = tr(cx);
                let lines = rows.into_iter().map(|row| self.line(row, tr));
                Shows::Lines(lines.collect())
            }
        };
        // A press that is meant for one of its items would be for another one, or for what is under it.
        if offered.is_some() && self.offers() != offered {
            self.menu = None;
            self.goes_to_list = true;
        }
        self.revision += 1;
        cx.notify();
    }

    /// What the items of the open menu come from: whether its project is trusted, shared and open.
    fn offers(&self) -> Option<[bool; 3]> {
        let (lines, place) = self.line_of(self.menu.as_ref()?)?;
        let line = &lines[place];
        Some([line.trusts != Trusts::No, line.is_shared, line.is_open])
    }

    fn line(&mut self, row: Row, tr: Tr) -> Line {
        let place = self.keys.iter().position(|id| *id == row.id);
        let place = place.unwrap_or_else(|| {
            self.keys.push(row.id.clone());
            self.keys.len() - 1
        });
        let trust = match row.trusts {
            Trusts::No => Msg::ProjectsRestricted,
            Trusts::Yes => Msg::ProjectsTrusted,
            Trusts::ForNow => Msg::ProjectsTrustedForNow,
        };
        let some = |count: usize| {
            let msg = plural(count, Msg::ProjectsSeenByOne, Msg::ProjectsSeenByOther);
            tr.f(msg, &[&count.to_string()])
        };
        let who = match &row.who {
            Visibility::All => tr.t(Msg::ProjectsSeenByAll),
            Visibility::Chosen(chosen) => some(chosen.installations().len()),
            Visibility::Creator => some(1),
            Visibility::Core => tr.t(Msg::ProjectsSeenByNobody),
        };
        Line {
            key: place as RowKey,
            id: row.id,
            name: own_order(row.name),
            path: own_path(&row.path),
            trusts: row.trusts,
            trust: tr.t(trust),
            is_shared: row.who != Visibility::Core,
            who,
            is_open: row.open,
            is_unsaved: row.unsaved,
        }
    }

    /// Does `work` off the interface's thread, then shows the list as it is by then and what `after`
    /// makes of the outcome. The application is told that it is over, whether this window is still
    /// there or not.
    fn does<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Projects) -> T + Send + 'static,
        after: impl FnOnce(T, &mut Self) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (projects, writing) = (self.projects.clone(), self.projects.writes());
        let over = Rc::clone(&self.over);
        let done = cx
            .background_executor()
            .spawn(async move { work(&projects) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            // Until here the application is busy with it.
            drop(writing);
            let _ = this.update(cx, |this, cx| {
                after(done, this);
                this.refresh(cx);
            });
            cx.update(|cx| over(cx));
        })
        .detach();
    }

    /// `what` is taken away from the project `id`. Nobody is asked, and it counts at once, for the
    /// plugins too; the file has it after.
    fn takes(&mut self, id: ProjectId, what: Taking, cx: &mut Context<Self>) {
        let taken = self.projects.takes(&id, what);
        self.note = taken.err().and_then(not_taken);
        if taken.is_ok() {
            let after = |done: Result<(), Refused>, this: &mut Self| {
                this.note = done.err().and_then(not_taken);
            };
            self.does(move |projects| projects.saves(&id), after, cx);
        }
        self.refresh(cx);
    }

    /// The project leaves the list, and with that the view of each plugin that saw it. This is the
    /// one place that asks for it: when a plugin can be at work in a project, with its folder or a
    /// program there, that is where the person is asked about it first.
    fn removes(&mut self, id: ProjectId, cx: &mut Context<Self>) {
        self.takes(id, Taking::Place, cx);
    }

    /// "Trust…" and "Who can see…": the folder is looked at, and the question comes.
    fn asks(&mut self, id: ProjectId, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking || protected::is_asking(cx) {
            return;
        }
        self.asking = true;
        self.note = None;
        let (projects, working) = (self.projects.clone(), self.projects.works());
        let found = cx.background_executor();
        let found = found.spawn(async move { projects.ask(&id, &mut HostFs, hold) });
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            drop(working);
            let _ = this.update_in(cx, |this, window, cx| match found {
                Ok(shown) => this.question(shown, window, cx),
                Err(refused) => {
                    this.asking = false;
                    this.note = not_asked(refused);
                    this.refresh(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn question(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        let about = shown.about((self.to_choose)(cx));
        let view = cx.weak_entity();
        let answered = move |answer: Option<Allowed>, _: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.answered(shown, answer, cx));
        };
        self.asking = protected::trust(about, answered, window, cx);
        cx.notify();
    }

    /// The question is over.
    fn answered(&mut self, shown: Shown, answer: Option<Allowed>, cx: &mut Context<Self>) {
        self.asking = false;
        let allows = move |projects: &Projects| match answer {
            Some(answer) => projects.allow(&shown, answer, &mut HostFs),
            None => Ok(()),
        };
        let after = |done: Result<(), Refused>, this: &mut Self| {
            this.note = done.err().and_then(not_allowed);
        };
        self.does(allows, after, cx);
    }

    /// Begins a new list where the file cannot be read.
    fn starts_again(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        let after = |done: Result<(), Refused>, this: &mut Self| {
            this.note = done.err().map(|_| Msg::ProjectsNewListNotSaved);
            this.goes_to_list = true;
        };
        self.does(|projects| projects.start_again(), after, cx);
    }

    fn line_of(&self, id: &ProjectId) -> Option<(&Rc<[Line]>, usize)> {
        let Shows::Lines(lines) = &self.shows else {
            return None;
        };
        let place = lines.iter().position(|line| line.id == *id)?;
        Some((lines, place))
    }

    fn opens_menu(&mut self, key: RowKey, cx: &mut Context<Self>) {
        let id = usize::try_from(key).ok().and_then(|key| self.keys.get(key));
        self.menu = id.cloned();
        cx.notify();
    }

    fn closes_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// What the person is told, over the list, as wide as a marked row and with its words where the
    /// names begin. `fills` says that the panel leaves nothing free at its sides.
    fn says(
        &self,
        note: Msg,
        fills: bool,
        m: Metrics,
        t: Theme,
        tr: Tr,
    ) -> impl IntoElement + use<> {
        // The same words again are another message.
        let id = format!("projects-note-{}", self.revision);
        let line = 1.0;
        let band = div()
            .automation_id(id)
            .px(m.px(TEXT - SIDE - line))
            .py(m.px(6.0))
            .rounded(m.px(8.0))
            .border(m.border(line))
            .border_color(t.accent_border)
            .bg(t.accent_soft)
            .text_size(m.px(12.0))
            .line_height(m.px(16.0));
        let side = if fills { SIDE } else { SIDE - TEXT };
        let band = Announce::Status.show(band, tr.t(note));
        div().flex_none().mx(m.px(side)).child(band)
    }

    /// How high the panel is for its rows, in CSS pixels; `None` when it is as high as its text.
    fn height(&self) -> Option<f32> {
        let rows = match &self.shows {
            // The rows are about to come.
            Shows::Nothing => 0.0,
            Shows::Lines(lines) if !lines.is_empty() => lines.len() as f32 * ROW,
            Shows::Lines(_) | Shows::Damaged => return None,
        };
        let note = if self.note.is_some() { NOTE } else { 0.0 };
        Some((AROUND + rows + note).clamp(HEIGHTS.0, HEIGHTS.1))
    }

    /// The rows, or what is there instead of them.
    fn content(&self, m: Metrics, t: Theme, tr: Tr, cx: &Context<Self>) -> Option<AnyElement> {
        let lines = match &self.shows {
            Shows::Nothing => return None,
            Shows::Damaged => return Some(self.damaged(m, t, tr, cx).into_any_element()),
            Shows::Lines(lines) => lines,
        };
        if lines.is_empty() {
            let none =
                empty_state(tr.t(Msg::ProjectsNone)).ids("projects-none", "projects-none-hint");
            return Some(none.detail(tr.t(Msg::ProjectsNoneHint)).into_any_element());
        }
        let rows = Rows {
            lines: Rc::clone(lines),
            revision: self.revision,
            focus: self.focus.clone(),
            menu: self.menu.clone().map(|id| (id, self.dots.clone())),
            unsaved: (
                tr.t(Msg::ProjectsNotSaved),
                tr.t(Msg::ProjectsChangeNotSaved),
            ),
        };
        let view = cx.weak_entity();
        let list = list("projects-list", &self.list, Rc::new(rows))
            .name(tr.t(Msg::ProjectsTitle))
            .focus(&self.focus)
            .activate_on_click()
            .on_activate(move |key, _, _, cx| {
                let _ = view.update(cx, |this, cx| this.opens_menu(key, cx));
            })
            .flex_1()
            .min_h_0();
        Some(list.into_any_element())
    }

    /// The file cannot be read: what that means, and the way out.
    fn damaged(&self, m: Metrics, t: Theme, tr: Tr, cx: &Context<Self>) -> Div {
        div()
            .pt(m.px(11.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(m.px(13.0))
            .line_height(m.px(20.0))
            .child(wrapped_text(tr.t(Msg::ProjectsUnreadable)))
            .child(
                button("projects-start-again")
                    .label(tr.t(Msg::ProjectsStartAgain))
                    .on_click(cx.listener(|this, _, _, cx| this.starts_again(cx))),
            )
            .child(
                div()
                    .text_size(m.px(12.0))
                    .text_color(t.text_muted)
                    .child(wrapped_text(tr.t(Msg::ProjectsStartAgainNote))),
            )
    }

    /// The menu of the row whose dots were pressed.
    fn row_menu(&self, m: Metrics, t: Theme, tr: Tr, cx: &Context<Self>) -> Option<AnyElement> {
        let (lines, place) = self.line_of(self.menu.as_ref()?)?;
        let line = &lines[place];
        let mut items = Vec::new();
        let mut does = |id: &'static str, msg: Msg, act: Act| {
            let project = line.id.clone();
            items.push(SharedString::from(id));
            menu_item(id, tr.t(msg))
                .compact()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.closes_menu(window, cx);
                    act(this, project.clone(), window, cx);
                }))
        };
        let mut acts = Vec::new();
        if line.trusts == Trusts::No {
            acts.push(does("projects-trust", Msg::ProjectsTrust, Self::asks));
        } else {
            acts.push(does("projects-who", Msg::ProjectsWho, Self::asks));
            acts.push(does(
                "projects-stop-trusting",
                Msg::ProjectsStopTrusting,
                |this, id, _, cx| {
                    this.takes(id, Taking::Trust, cx);
                },
            ));
        }
        if line.is_shared {
            acts.push(does(
                "projects-stop-sharing",
                Msg::ProjectsStopSharing,
                |this, id, _, cx| {
                    this.takes(id, Taking::Sharing, cx);
                },
            ));
        }
        let remove = does("projects-remove", Msg::ProjectsRemove, |this, id, _, cx| {
            this.removes(id, cx);
        });
        let note = if line.is_open {
            items.pop();
            Msg::ProjectsRemoveOpen
        } else {
            Msg::ProjectsRemoveNote
        };
        let closes = || {
            let view = cx.weak_entity();
            move |window: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.closes_menu(window, cx));
            }
        };
        let menu = popover("projects-menu", &self.dots)
            .width(260.0)
            .padding(5.0, 5.0)
            .menu(items)
            .on_dismiss(closes())
            .on_escape(closes())
            .children(acts)
            .child(remove.disabled(line.is_open))
            .child(
                geppui::Announce::Quiet.show(
                    div()
                        .automation_id("projects-remove-note")
                        .px(m.px(11.0))
                        .pb(m.px(6.0))
                        .text_size(m.px(11.0))
                        .line_height(m.px(16.0))
                        .text_color(t.text_muted),
                    tr.t(note),
                ),
            );
        Some(menu.into_any_element())
    }
}

impl Render for ProjectsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (m, t, tr) = (geppui::metrics(window, cx), geppui::theme(cx), tr(cx));
        let first = match &self.shows {
            Shows::Lines(lines) => lines.first().map(|line| line.key),
            Shows::Nothing | Shows::Damaged => None,
        };
        let has_rows = first.is_some();
        if let Some(first) = first
            && std::mem::take(&mut self.goes_to_list)
        {
            window.focus(&self.focus, cx);
            // Who came by the keyboard sees where it is.
            if window.last_input_was_keyboard() && self.list.cursor().is_none() {
                self.list.set_cursor(0, first);
            }
        }
        let close = Rc::clone(&self.close);
        let height = self.height();
        let note = self
            .note
            .map(|note| self.says(note, height.is_some(), m, t, tr));
        let content = div()
            .flex()
            .flex_col()
            .when(height.is_some(), |el| el.size_full())
            .gap(m.px(6.0))
            .children(note)
            .children(self.content(m, t, tr, cx));
        dialog("projects", tr.t(Msg::ProjectsTitle))
            .width(640.0)
            .when_some(height, |dialog, height| dialog.filled(height))
            .when(has_rows, |dialog| dialog.initial_focus(&self.focus))
            .on_dismiss(move |window, cx| close(window, cx))
            .child(content)
            .children(self.row_menu(m, t, tr, cx))
    }
}

/// The rows of one frame.
struct Rows {
    lines: Rc<[Line]>,
    revision: u64,
    /// The focus of the list.
    focus: FocusHandle,
    /// The project whose menu is open, and where its row says that its dots are.
    menu: Option<(ProjectId, AnchorHandle)>,
    /// What a row says whose change is not in the file: in a word, and all of it.
    unsaved: (SharedString, SharedString),
}

/// `el` on one line that ends in dots where its room does, with a tooltip that has all of `text`.
fn one_line(el: Div, id: String, text: &SharedString) -> impl IntoElement {
    let line = el.id(id.clone()).min_w_0().overflow_hidden();
    let line = line.whitespace_nowrap().text_ellipsis();
    titled(line.child(text.clone()), id, Some(text.clone())).still()
}

impl Rows {
    fn row(&self, line: &Line, state: RowState, window: &Window, cx: &App) -> AnyElement {
        let (m, t) = (geppui::metrics(window, cx), geppui::theme(cx));
        let small = |el: Div| el.text_size(m.px(11.0)).line_height(m.px(16.0));
        let unsaved = line.is_unsaved.then(|| {
            let (word, all) = self.unsaved.clone();
            let id = format!("projects-unsaved-{}", line.key);
            let mark = badge(word).color(t.warning);
            let mark = div().automation_id(id.clone()).flex_none().child(mark);
            titled(mark, id, Some(all)).still()
        });
        let name = div().font_weight(css_weight(600.0));
        let path = small(div()).font_family(fonts(cx).mono.name.clone());
        let what = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(m.px(1.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(m.px(8.0))
                    .child(one_line(
                        name,
                        format!("projects-name-{}", line.key),
                        &line.name,
                    ))
                    .children(unsaved),
            )
            .child(one_line(
                path.text_color(t.text_muted),
                format!("projects-path-{}", line.key),
                &line.path,
            ));
        let is_trusted = line.trusts != Trusts::No;
        let how = div()
            .flex_none()
            .w(m.px(170.0))
            .flex()
            .flex_col()
            .gap(m.px(1.0))
            .child(
                div()
                    .text_size(m.px(12.0))
                    .text_color(if is_trusted { t.text } else { t.text_muted })
                    .child(line.trust.clone()),
            )
            .child(
                small(div())
                    .text_color(t.text_muted)
                    .child(line.who.clone()),
            );
        let dots = self.menu.as_ref().filter(|(id, _)| *id == line.id);
        let dots = div()
            .relative()
            .flex_none()
            .p(m.px(4.0))
            .child(
                icon("ellipsis-horizontal", m)
                    .size(16.0)
                    .color(t.text_muted),
            )
            .children(dots.map(|(_, anchor)| anchor_probe(anchor)));
        let whole = div()
            .size_full()
            .flex()
            .items_center()
            .gap(m.px(12.0))
            .px(m.px(TEXT - SIDE))
            .rounded(m.px(8.0))
            .when(state.selected, |el| el.bg(t.accent_soft))
            .child(what)
            .child(how)
            .child(dots);
        let ring = Ring::of(&self.focus, m.px(RING), window, cx).enabled(state.cursor);
        div()
            .size_full()
            .py(m.px(RING))
            .pl(m.px(SIDE))
            .child(ring.around(whole))
            .into_any_element()
    }
}

impl ListRows for Rows {
    fn count(&self) -> usize {
        self.lines.len()
    }

    fn key(&self, index: usize) -> RowKey {
        self.lines[index].key
    }

    fn name(&self, index: usize) -> SharedString {
        self.lines[index].name.clone()
    }

    fn description(&self, index: usize) -> Option<SharedString> {
        let line = &self.lines[index];
        let mut said = vec![line.path.as_ref(), &line.trust, &line.who];
        said.extend(line.is_unsaved.then_some(self.unsaved.1.as_ref()));
        Some(said.join("\n").into())
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn render(&self, rows: &[RowState], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let row = |state: &RowState| self.row(&self.lines[state.index], *state, window, cx);
        rows.iter().map(row).collect()
    }
}

#[cfg(all(test, windows))]
mod tests;
