//! The virtual list: rows from a provider, of which only the visible ones and a few more
//! ([`OVERSCAN`] on each side) are built, laid out and painted in a frame, whatever the
//! number of rows.
//!
//! A host implements [`ListRows`] over its own data (the count, a stable key per row, its
//! name, and the elements of a range of rows), keeps a [`ListState`] in its view and draws
//! [`list`] with both. Rows are all one height ([`RowHeights::Uniform`]), have heights the
//! provider gives ([`RowHeights::Known`], read once per change of the data), or are
//! measured as they are first shown ([`RowHeights::Measured`], kept by key). The rows' running
//! heights live in a structure whose lookups grow with the logarithm of the count, so a
//! frame costs the same for a hundred rows and for a hundred thousand.
//!
//! The list holds the keyboard focus and its rows never do: the keys are the list's actions
//! ([`crate::keymap::lists::list`]): the arrows, Home, End and the Page keys move the cursor
//! and the selection (Shift extends it, Ctrl moves the cursor alone, Ctrl+Space toggles a
//! row and Ctrl+A selects every row when the list takes several), Enter activates the
//! cursor's row once per press, and typing the start of a row's name moves to it (the typed
//! text starts again after [`TYPE_AHEAD_MS`] on GeppUI's clock; Space belongs to a name
//! being typed). A click selects a row (with
//! Ctrl or Shift as the keys do) and a double click activates it, or a single click when the
//! host asks for it. A wheel scrolls; the shared scrollbar shows the position. Rows a host
//! marks ([`ListRows::skips`]) are passed over by the keys and take no press. An inert list
//! ([`List::inert`]) draws the same and takes no focus, keys or presses, but scrolls; a
//! locked one ([`List::locked`]) takes no input at all.
//!
//! The cursor, the selection and the scroll position follow rows by key: when the provider's
//! [`ListRows::revision`] changes, the cursor moves to its row's new place and the top row
//! stays where it was. A key or a press that comes after such a change and before the next
//! frame acts on its row by key: the cursor's row, or the row drawn under the pointer. A
//! list that keeps its cursor in view ([`List::keep_cursor_in_view`]) scrolls as little as
//! needed to keep the cursor's row whole on screen when it gets shorter.
//!
//! For assistive technology the list has its id, role and name; each shown row is named
//! `{list id}-row-{key}` with its role, name, description (when the provider gives one),
//! selected state and its position among all the rows, so the total is known while most
//! rows are not built, and the cursor's row is the active descendant that is announced as
//! focused while the list holds the focus. Ctrl+Space, like Enter, acts once per press.
//! [`ListState::visible_range`] and [`ListState::total`] tell a test which rows are shown,
//! [`ListState::scroll_top`] and [`ListState::max_scroll`] where the list is in its range.
//!
//! An idle list schedules no frame: nothing animates and no timer runs.
mod body;
pub(crate) mod heights;
mod keys;
mod state;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_keep;
#[cfg(test)]
mod tests_work;

use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StyleRefinement, Styled, Window, div, prelude::FluentBuilder,
};

pub use state::{ListState, ScrollTo};

use crate::scrollbar::{ScrollbarStyle, scrollbar};
use crate::{Accessible, AutomationId, metrics};

/// Rows laid out beyond each edge of the viewport, so a short scroll shows built rows.
pub const OVERSCAN: usize = 3;

/// The time after the last typed character when the type-ahead text starts again, in ms.
pub const TYPE_AHEAD_MS: f64 = 750.0;

/// A row's stable key: a number that stays with the row's data while rows are added,
/// removed or moved (a record's id, or an index into a table that only grows). It names
/// the row's element (`{list id}-row-{key}`) and keeps the row's cursor, selection and
/// element state.
pub type RowKey = u64;

/// How tall a list's rows are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowHeights {
    /// Every row this many CSS pixels.
    Uniform(f32),
    /// Each row as [`ListRows::height`] says; read for every row once per change of the
    /// data, never per frame.
    Known,
    /// Each row as tall as its element, measured when it is first laid out and kept by key;
    /// rows never shown count this estimate (CSS pixels). Only the rows measured at another
    /// height are kept, so rows mostly of the estimate cost what uniform rows do.
    Measured(f32),
}

/// What input a list takes ([`List::inert`], [`List::locked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    /// The focus, keys, the pointer and the wheel.
    All,
    /// The wheel and the scrollbar alone.
    Scroll,
    /// None.
    None,
}

/// Whether a list selects one row or several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMode {
    /// One row: the cursor's.
    Single,
    /// Several rows: Shift extends a range from the anchor, Ctrl toggles a row.
    Multiple,
}

/// What a row shows: handed to [`ListRows::render`] for each row of the range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowState {
    /// The row's index.
    pub index: usize,
    /// The row's key.
    pub key: RowKey,
    /// The row is selected.
    pub selected: bool,
    /// The row is the cursor's.
    pub cursor: bool,
    /// The list holds the keyboard focus (the cursor's row shows it).
    pub focused: bool,
}

/// A row's place in a hierarchy, for assistive technology ([`ListRows::accessibility`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowAccessibility {
    /// The depth, the top level being 1.
    pub level: Option<usize>,
    /// Whether the row's children are shown; none for a row without children.
    pub expanded: Option<bool>,
    /// The position among its siblings (from 1) and their number; none means the position
    /// among all the rows.
    pub position: Option<(usize, usize)>,
}

/// A list's rows, from the host's own data.
///
/// The methods may run while the list's state is borrowed: they must not call the
/// [`ListState`]. What the list asks per frame is bounded by the rows it shows; a change of
/// [`ListRows::revision`] costs more, by mode, so a provider changes it only when its rows
/// did, never per frame:
/// - rows of one height and one selected row: nothing per row, plus [`ListRows::index_of`]
///   for the cursor, the range anchor and the top row (the default checks their previous
///   index first and reads every key only when they moved);
/// - rows of known heights ([`RowHeights::Known`]): one `height` per row;
/// - measured rows ([`RowHeights::Measured`]): [`ListRows::index_of`] for each row measured
///   at another height than the estimate;
/// - several rows with a selection ([`SelectionMode::Multiple`]): one `key` per row.
pub trait ListRows {
    /// The number of rows.
    fn count(&self) -> usize;
    /// The key of row `index` ([`RowKey`]).
    fn key(&self, index: usize) -> RowKey;
    /// The accessible name of row `index`; type-ahead matches its start.
    fn name(&self, index: usize) -> SharedString;
    /// The elements of a contiguous range of rows, one per entry of `rows`, in order. Called
    /// once per frame with the rows laid out in that frame.
    fn render(&self, rows: &[RowState], window: &mut Window, cx: &mut App) -> Vec<AnyElement>;
    /// The height of row `index` in CSS pixels, for [`RowHeights::Known`].
    fn height(&self, _index: usize) -> f32 {
        0.0
    }
    /// A number that changes whenever rows are added, removed, moved or change height; the
    /// list rereads its rows then (once, not per frame).
    fn revision(&self) -> u64 {
        0
    }
    /// The index of the row of `key`, which was at index `was` before the revision changed.
    /// The default looks at `was` first, then at every row; a provider that knows how its
    /// rows moved answers at once. Called a few times per change of the revision, never per
    /// frame.
    fn index_of(&self, key: RowKey, was: usize) -> Option<usize> {
        if was < self.count() && self.key(was) == key {
            return Some(was);
        }
        (0..self.count()).find(|i| self.key(*i) == key)
    }
    /// The row's place in a hierarchy, for assistive technology (a tree's rows).
    fn accessibility(&self, _index: usize) -> RowAccessibility {
        RowAccessibility::default()
    }
    /// The accessible description of row `index`, announced after its name; none by
    /// default. Read for the rows a frame builds, as their names are.
    fn description(&self, _index: usize) -> Option<SharedString> {
        None
    }
    /// Whether the cursor passes over row `index` (a row that only tells something, such as
    /// a message under a heading): the keys move past it, and a press on it selects and
    /// activates nothing. None by default. Read for the rows a key or a press reaches, and the
    /// rows next to them while they are skipped.
    fn skips(&self, _index: usize) -> bool {
        false
    }
    /// The first row from `start` on, wrapping around at the end, whose name starts with
    /// `prefix` (lowercase) ignoring case and that the cursor does not skip: type-ahead. The
    /// default reads names in that order until one matches, which is one `name` per row when
    /// none does; a provider with sorted or indexed names answers in far fewer steps
    /// ([`starts_with_ignoring_case`] compares).
    fn find_prefix(&self, prefix: &str, start: usize) -> Option<usize> {
        let count = self.count();
        (0..count)
            .map(|step| (start % count.max(1) + step) % count)
            .find(|i| !self.skips(*i) && starts_with_ignoring_case(&self.name(*i), prefix))
    }
}

/// Whether `name` starts with `prefix` (already lowercase), ignoring case, without
/// allocating.
pub fn starts_with_ignoring_case(name: &str, prefix: &str) -> bool {
    let mut name = name.chars().flat_map(char::to_lowercase);
    prefix.chars().all(|p| name.next() == Some(p))
}

/// What a list calls with a row: its key and index.
pub type RowHandler = Rc<dyn Fn(RowKey, usize, &mut Window, &mut App)>;

/// What a component built on the list adds to its focused element.
type Wrap = Box<dyn FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>>;

/// A virtual list; build it with [`list`].
#[derive(IntoElement)]
pub struct List {
    id: SharedString,
    state: ListState,
    rows: Rc<dyn ListRows>,
    role: Role,
    row_role: Role,
    name: Option<SharedString>,
    focus: Option<gpui::FocusHandle>,
    scrollbar: bool,
    input: Input,
    activate_on_click: bool,
    keep_cursor: bool,
    on_activate: Option<RowHandler>,
    on_select: Option<RowHandler>,
    wrap: Option<Wrap>,
    style: StyleRefinement,
}

/// The list `id` over `rows`, with its `state`: the list role, rows as list items, a
/// classic scrollbar. Size it as a `div` (it fills what it is given).
pub fn list(id: impl Into<SharedString>, state: &ListState, rows: Rc<dyn ListRows>) -> List {
    List {
        id: id.into(),
        state: state.clone(),
        rows,
        role: Role::List,
        row_role: Role::ListItem,
        name: None,
        focus: None,
        scrollbar: true,
        input: Input::All,
        activate_on_click: false,
        keep_cursor: false,
        on_activate: None,
        on_select: None,
        wrap: None,
        style: StyleRefinement::default(),
    }
}

impl List {
    /// The accessible name of the list.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// The roles of the list and of its rows (a list and list items by default).
    pub fn roles(mut self, list: Role, row: Role) -> Self {
        self.role = list;
        self.row_role = row;
        self
    }
    /// Uses a host-owned focus handle instead of the window's registered one for the id.
    pub fn focus(mut self, handle: &gpui::FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// Whether the list shows the shared scrollbar (it does by default).
    pub fn scrollbar(mut self, shown: bool) -> Self {
        self.scrollbar = shown;
        self
    }
    /// When `inert`, draws the rows as they are and takes no focus (it is no tab stop), no
    /// keys and no press on its rows; the wheel and the scrollbar still scroll it, the rows'
    /// own controls stay the host's, and assistive technology still reads the rows. For
    /// content shown inert.
    pub fn inert(mut self, inert: bool) -> Self {
        if inert && self.input == Input::All {
            self.input = Input::Scroll;
        }
        self
    }
    /// When `locked`, [`List::inert`], and the wheel and the scrollbar do not move it
    /// either: it keeps its position. For a picture of a list drawn beside its live copy.
    pub fn locked(mut self, locked: bool) -> Self {
        if locked {
            self.input = Input::None;
        }
        self
    }
    /// A single click activates a row (a double click does by default).
    pub fn activate_on_click(mut self) -> Self {
        self.activate_on_click = true;
        self
    }
    /// Keeps the cursor's row in view when the list gets shorter (something beside it grows,
    /// the window shrinks): a cursor's row the list showed whole stays whole in view, the
    /// list scrolling only as far as that needs. Without it the list keeps its position and
    /// the row may end up out of view. Only a shorter list moves it, and only for a cursor's
    /// row it showed whole: a row the wheel or the scrollbar took out of view stays out.
    pub fn keep_cursor_in_view(mut self) -> Self {
        self.keep_cursor = true;
        self
    }
    /// Called when a row is activated: Enter (once per press) or a click.
    pub fn on_activate(
        mut self,
        handler: impl Fn(RowKey, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }
    /// Called when the cursor moves to a row (by key or pointer).
    pub fn on_select(
        mut self,
        handler: impl Fn(RowKey, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
    /// Adds to the list's focused element: more actions or a key context of a component
    /// built on the list (the tree).
    pub(crate) fn wrap(
        mut self,
        f: impl FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> + 'static,
    ) -> Self {
        self.wrap = Some(Box::new(f));
        self
    }
}

impl Styled for List {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for List {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let m = metrics(window, cx);
        let focus = crate::focus::control(&self.id, self.focus.clone(), window, cx);
        let shared = keys::Shared {
            state: self.state.clone(),
            rows: self.rows.clone(),
            view: Some(window.current_view()),
            on_activate: self.on_activate.clone(),
            on_select: self.on_select.clone(),
            focus: focus.clone(),
        };
        let style = ScrollbarStyle::classic(&crate::theme(cx));
        let body = body::ListBody {
            list: self.id.clone(),
            shared: shared.clone(),
            row_role: self.row_role,
            activate_on_click: self.activate_on_click,
            input: self.input,
            keep_cursor: self.keep_cursor,
        };
        let locked = self.input == Input::None;
        let bar = self.scrollbar.then(|| {
            scrollbar(
                SharedString::from(format!("{}-scrollbar", self.id)),
                Rc::new(state::Scroll(self.state.clone(), locked)),
                gpui::Axis::Vertical,
                style,
            )
        });
        let mut root = div()
            .automation_id(self.id.clone())
            .accessible_role(self.role)
            .when_some(self.name, |el, name| el.accessible_name(name))
            .when(self.input == Input::All, |el| el.track_focus(&focus))
            .relative()
            .flex()
            .overflow_hidden()
            .child(body)
            .when(self.scrollbar, |el| {
                el.child(div().flex_none().w(m.px(style.gutter)))
            })
            .children(bar);
        if self.input == Input::All {
            root = keys::attach(root, &shared);
        }
        if let Some(wrap) = self.wrap {
            root = wrap(root);
        }
        gpui::prelude::Refineable::refine(root.style(), &self.style);
        root
    }
}
