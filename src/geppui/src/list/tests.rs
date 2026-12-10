//! The list by pointer, keyboard and focus, across data changes, and as assistive
//! technology sees it.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, IntoElement, Modifiers, MouseButton, ParentElement, Render, Role,
    ScrollDelta, ScrollEvent, SharedString, Styled, TestAppContext, Window, div, point, px,
};

use super::{ListRows, ListState, RowHeights, RowKey, RowState, SelectionMode, list};
use crate::testing::ViewTest;

/// Rows with keys `base + i`, named by `name`, with what the list asked of them.
pub(super) struct Rows {
    pub count: Cell<usize>,
    pub base: Cell<u64>,
    pub revision: Cell<u64>,
    pub heights: Option<fn(usize) -> f32>,
    pub name: fn(u64) -> String,
    pub renders: Cell<usize>,
    pub rendered: Cell<usize>,
    pub keys: Cell<usize>,
    pub names: Cell<usize>,
    pub height_calls: Cell<usize>,
    /// Answers type-ahead from an index of its own (here: never a match).
    pub indexed: bool,
    pub finds: Cell<usize>,
    /// `index_of` calls, and the last row built.
    pub index_ofs: Cell<usize>,
    pub last_built: Cell<usize>,
}

impl Rows {
    pub fn new(count: usize) -> Rc<Self> {
        Rc::new(Self {
            count: Cell::new(count),
            base: Cell::new(0),
            revision: Cell::new(0),
            heights: None,
            name: |key| format!("Row {key}"),
            renders: Cell::default(),
            rendered: Cell::default(),
            keys: Cell::default(),
            names: Cell::default(),
            height_calls: Cell::default(),
            indexed: false,
            finds: Cell::default(),
            index_ofs: Cell::default(),
            last_built: Cell::default(),
        })
    }

    /// `count` rows whose content is `heights(index)` tall.
    pub fn sized(count: usize, heights: fn(usize) -> f32) -> Rc<Self> {
        let mut rows = Rc::into_inner(Self::new(count)).unwrap_or_else(|| unreachable!());
        rows.heights = Some(heights);
        Rc::new(rows)
    }

    /// Forgets what was asked so far.
    pub fn reset_counts(&self) {
        for counter in [
            &self.renders,
            &self.rendered,
            &self.keys,
            &self.names,
            &self.height_calls,
            &self.index_ofs,
        ] {
            counter.set(0);
        }
    }
}

impl ListRows for Rows {
    fn count(&self) -> usize {
        self.count.get()
    }
    fn key(&self, index: usize) -> RowKey {
        self.keys.set(self.keys.get() + 1);
        self.base.get() + index as u64
    }
    fn name(&self, index: usize) -> SharedString {
        self.names.set(self.names.get() + 1);
        (self.name)(self.base.get() + index as u64).into()
    }
    fn render(&self, rows: &[RowState], _: &mut Window, _: &mut App) -> Vec<AnyElement> {
        self.renders.set(self.renders.get() + 1);
        self.rendered.set(self.rendered.get() + rows.len());
        if let Some(last) = rows.last() {
            self.last_built.set(self.last_built.get().max(last.index));
        }
        rows.iter()
            .map(|row| {
                let content = div().child(format!("{}", row.key));
                match self.heights {
                    Some(height) => content.h(px(height(row.index))),
                    None => content,
                }
                .into_any_element()
            })
            .collect()
    }
    fn height(&self, index: usize) -> f32 {
        self.height_calls.set(self.height_calls.get() + 1);
        self.heights.map_or(20.0, |f| f(index))
    }
    fn revision(&self) -> u64 {
        self.revision.get()
    }
    fn index_of(&self, key: RowKey, _: usize) -> Option<usize> {
        self.index_ofs.set(self.index_ofs.get() + 1);
        let index = key.checked_sub(self.base.get())? as usize;
        (index < self.count.get()).then_some(index)
    }
    fn find_prefix(&self, prefix: &str, start: usize) -> Option<usize> {
        if !self.indexed {
            let count = self.count();
            return (0..count)
                .map(|step| (start + step) % count)
                .find(|i| super::starts_with_ignoring_case(&self.name(*i), prefix));
        }
        self.finds.set(self.finds.get() + 1);
        None
    }
}

/// A 300×200 list of `rows` (its height can change); activated rows are recorded.
pub(super) struct Host {
    pub state: ListState,
    pub rows: Rc<Rows>,
    pub activated: Rc<RefCell<Vec<(RowKey, usize)>>>,
    pub on_click: bool,
    /// How many times the host heard the cursor move.
    pub selects: Rc<Cell<usize>>,
    pub height: f32,
    /// The list keeps its cursor in view when it gets shorter.
    pub keep_cursor: bool,
}

impl Host {
    pub fn new(rows: Rc<Rows>, heights: RowHeights, selection: SelectionMode) -> Self {
        Self {
            state: ListState::new(heights, selection),
            rows,
            activated: Rc::default(),
            on_click: false,
            selects: Rc::default(),
            height: 200.0,
            keep_cursor: false,
        }
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (activated, selects) = (self.activated.clone(), self.selects.clone());
        let rows: Rc<dyn ListRows> = self.rows.clone();
        let mut items = list("items", &self.state, rows)
            .name("Items")
            .on_activate(move |key, index, _, _| activated.borrow_mut().push((key, index)))
            .on_select(move |_, _, _, _| selects.set(selects.get() + 1));
        if self.on_click {
            items = items.activate_on_click();
        }
        if self.keep_cursor {
            items = items.keep_cursor_in_view();
        }
        div()
            .p(px(10.0))
            .child(items.w(px(300.0)).h(px(self.height)))
    }
}

pub(super) fn open(cx: &mut TestAppContext, count: usize, heights: RowHeights) -> ViewTest<Host> {
    open_with(cx, Rows::new(count), heights, SelectionMode::Single)
}

pub(super) fn open_with(
    cx: &mut TestAppContext,
    rows: Rc<Rows>,
    heights: RowHeights,
    selection: SelectionMode,
) -> ViewTest<Host> {
    ViewTest::open(cx, (400.0, 300.0), move |_, _| {
        Host::new(rows, heights, selection)
    })
}

pub(super) fn state(view: &ViewTest<Host>) -> ListState {
    view.read(|h, _| h.state.clone())
}

pub(super) fn cursor(view: &ViewTest<Host>) -> Option<usize> {
    state(view).cursor().map(|(_, i)| i)
}

pub(super) fn wheel(view: &mut ViewTest<Host>, dy: f32) {
    let at = view.bounds("items").center();
    view.cx().simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    view.settle();
}

#[gpui::test]
fn only_the_shown_rows_and_a_few_more_are_built(cx: &mut TestAppContext) {
    let mut view = open(cx, 100_000, RowHeights::Uniform(20.0));
    let s = state(&view);
    assert_eq!(s.total(), 100_000);
    assert_eq!(s.visible_range(), 0..10);
    assert_eq!(s.rendered_range(), 0..13);
    assert!(view.exists("items-row-12"));
    assert!(!view.exists("items-row-13"), "the 14th row is not built");
    let shown = view.elements();
    let list = shown.iter().find(|e| e.id == "items").expect("the list");
    assert_eq!(
        (list.role, list.name.as_deref()),
        (Some(Role::List), Some("Items"))
    );
    let row = shown.iter().find(|e| e.id == "items-row-4").expect("a row");
    assert_eq!(row.role, Some(Role::ListItem));
    assert_eq!(row.name.as_deref(), Some("Row 4"));
    assert_eq!(
        row.position,
        Some((5, 100_000)),
        "its place among all the rows"
    );
    assert_eq!(row.bounds.size.height, px(20.0));
}

#[gpui::test]
fn a_click_selects_and_a_double_click_activates(cx: &mut TestAppContext) {
    let mut view = open(cx, 1_000, RowHeights::Uniform(20.0));
    view.click("items-row-3");
    assert_eq!(cursor(&view), Some(3));
    assert!(state(&view).is_selected(3));
    assert_eq!(
        view.focused_control().as_deref(),
        Some("items"),
        "the list takes the focus"
    );
    let row = view.elements().into_iter().find(|e| e.id == "items-row-3");
    assert_eq!(row.map(|r| r.states), Some(vec!["selected"]));
    let at = view.bounds("items-row-5").center();
    let cx = view.cx();
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    view.settle();
    assert_eq!(
        *view.read(|h, _| h.activated.borrow().clone()),
        vec![(5, 5)]
    );
}

#[gpui::test]
fn the_keys_move_the_cursor_and_show_its_row(cx: &mut TestAppContext) {
    let mut view = open(cx, 100_000, RowHeights::Uniform(20.0));
    view.click("items-row-0");
    view.press("down down");
    assert_eq!(cursor(&view), Some(2));
    view.press("pagedown");
    assert_eq!(cursor(&view), Some(12));
    assert!(view.exists("items-row-12"), "the cursor's row is shown");
    view.press("end");
    assert_eq!(cursor(&view), Some(99_999));
    assert_eq!(state(&view).visible_range(), 99_990..100_000);
    assert!(view.exists("items-row-99999") && !view.exists("items-row-0"));
    view.press("up pageup");
    assert_eq!(cursor(&view), Some(99_988));
    view.press("home");
    assert_eq!((cursor(&view), state(&view).scroll_top()), (Some(0), 0.0));
}

#[gpui::test]
fn enter_activates_once_per_press_and_arrows_repeat(cx: &mut TestAppContext) {
    let mut view = open(cx, 1_000, RowHeights::Uniform(20.0));
    view.click("items-row-0");
    view.press_held("down", 5);
    assert_eq!(cursor(&view), Some(6), "a held arrow moves on");
    view.press_held("enter", 20);
    assert_eq!(
        *view.read(|h, _| h.activated.borrow().clone()),
        vec![(6, 6)],
        "a held Enter opens one row"
    );
    view.press("enter");
    assert_eq!(view.read(|h, _| h.activated.borrow().len()), 2);
}

#[gpui::test]
fn typing_moves_to_a_row_by_name_and_starts_again_after_a_pause(cx: &mut TestAppContext) {
    let rows = Rows::new(6);
    // `name` reads the key: 0 apple, 1 banana, 2 blueberry, 3 cherry, 4 berry, 5 citrus.
    let mut rows = Rc::into_inner(rows).expect("one owner");
    rows.name = |key| {
        ["apple", "banana", "blueberry", "cherry", "berry", "citrus"][key as usize].to_owned()
    };
    let mut view = open_with(
        cx,
        Rc::new(rows),
        RowHeights::Uniform(20.0),
        SelectionMode::Single,
    );
    view.click("items-row-0");
    view.type_text("bl");
    assert_eq!(cursor(&view), Some(2), "\"bl\" is blueberry");
    view.advance(std::time::Duration::from_millis(1_000));
    view.type_text("b");
    assert_eq!(
        cursor(&view),
        Some(4),
        "after a pause, \"b\" starts again after the cursor"
    );
    view.type_text("b");
    assert_eq!(
        cursor(&view),
        Some(1),
        "the same letter again moves on, wrapping"
    );
    view.advance(std::time::Duration::from_millis(1_000));
    view.type_text("CI");
    assert_eq!(cursor(&view), Some(5), "case does not matter");
}

#[gpui::test]
fn the_cursor_and_the_top_row_follow_their_keys_when_rows_arrive(cx: &mut TestAppContext) {
    // Keys 10..1010 at indices 0..1000; then ten rows arrive before them (keys 0..10).
    let rows = Rows::new(1_000);
    rows.base.set(10);
    let mut view = open_with(cx, rows, RowHeights::Uniform(20.0), SelectionMode::Single);
    wheel(&mut view, -400.0);
    assert_eq!(state(&view).visible_range(), 20..30);
    view.click("items-row-35");
    assert_eq!(state(&view).cursor(), Some((35, 25)));
    view.update(|h, _, cx| {
        h.rows.base.set(0);
        h.rows.count.set(1_010);
        h.rows.revision.set(1);
        cx.notify();
    });
    assert_eq!(state(&view).total(), 1_010);
    assert_eq!(
        state(&view).cursor(),
        Some((35, 35)),
        "the cursor stays on its row"
    );
    assert_eq!(
        state(&view).visible_range(),
        30..40,
        "the top row stays at the top"
    );
    assert!(view.exists("items-row-35"));
    let row = view.elements().into_iter().find(|e| e.id == "items-row-35");
    assert_eq!(row.map(|r| r.states), Some(vec!["selected"]));
}

#[gpui::test]
fn several_rows_extend_toggle_and_select_all(cx: &mut TestAppContext) {
    let mut view = open_with(
        cx,
        Rows::new(1_000),
        RowHeights::Uniform(20.0),
        SelectionMode::Multiple,
    );
    view.click("items-row-2");
    view.press("shift-down shift-down");
    let mut selected = state(&view).selected();
    selected.sort();
    assert_eq!(selected, vec![2, 3, 4]);
    view.press("ctrl-down ctrl-down ctrl-space");
    assert_eq!(
        state(&view).selected().len(),
        4,
        "row 6 joins without the cursor's path"
    );
    assert!(state(&view).is_selected(6) && !state(&view).is_selected(5));
    view.press("ctrl-a");
    assert_eq!(state(&view).selected().len(), 1_000);
    view.press("down");
    assert_eq!(
        state(&view).selected(),
        vec![7],
        "a plain move selects one row again"
    );
}

#[gpui::test]
fn rows_of_their_own_heights_are_placed_by_their_sums(cx: &mut TestAppContext) {
    let rows = Rows::new(100_000);
    let mut rows = Rc::into_inner(rows).expect("one owner");
    rows.heights = Some(|i| if i % 2 == 0 { 20.0 } else { 40.0 });
    let mut view = open_with(cx, Rc::new(rows), RowHeights::Known, SelectionMode::Single);
    assert_eq!(
        state(&view).visible_range(),
        0..7,
        "20+40+20+40+20+40 then the 7th"
    );
    assert_eq!(view.bounds("items-row-1").size.height, px(40.0));
    let top = view.bounds("items").top();
    assert_eq!(view.bounds("items-row-3").top() - top, px(80.0));
    wheel(&mut view, -5_000_000.0);
    assert_eq!(
        state(&view).scroll_top(),
        3_000_000.0 - 200.0,
        "the sum of every row"
    );
    assert!(view.exists("items-row-99999"));
}

#[gpui::test]
fn measured_rows_take_the_height_of_their_content(cx: &mut TestAppContext) {
    let rows = Rows::new(10_000);
    let mut view = open_with(cx, rows, RowHeights::Measured(50.0), SelectionMode::Single);
    // The content is one line of text: shorter than the estimate, so more rows come in.
    let row = view.bounds("items-row-0").size.height;
    assert!(row < px(50.0), "{row:?}");
    let shown = state(&view).visible_range();
    assert!(shown.end > 4, "{shown:?}");
}

#[gpui::test]
fn the_shared_scrollbar_pages_the_list(cx: &mut TestAppContext) {
    let mut view = open(cx, 100_000, RowHeights::Uniform(20.0));
    let list = view.bounds("items");
    // The bar runs along the list's right 15px; below its thumb, a press pages down.
    let on_track = point(list.right() - px(7.5), list.top() + px(150.0));
    let cx = view.cx();
    cx.simulate_mouse_move(on_track, None, Modifiers::none());
    cx.simulate_mouse_down(on_track, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(on_track, MouseButton::Left, Modifiers::none());
    view.settle();
    assert_eq!(state(&view).scroll_top(), 175.0, "seven eighths of 200px");
    assert_eq!(state(&view).visible_range(), 8..19);
}

fn activations(view: &ViewTest<Host>) -> usize {
    view.read(|h, _| h.activated.borrow().len())
}

fn press_at(view: &mut ViewTest<Host>, id: &str, clicks: usize) {
    let at = view.bounds(id).center();
    view.cx().simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: clicks,
        first_mouse: false,
    });
    view.cx().simulate_event(gpui::MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: clicks,
    });
    view.settle();
}

#[gpui::test]
fn the_cursor_row_is_the_one_active_descendant(cx: &mut TestAppContext) {
    let mut view = open(cx, 1_000, RowHeights::Uniform(20.0));
    let active = |view: &mut ViewTest<Host>| -> Vec<SharedString> {
        view.elements()
            .into_iter()
            .filter(|e| e.active_descendant)
            .map(|e| e.id)
            .collect()
    };
    assert!(active(&mut view).is_empty(), "no cursor, no active row");
    view.click("items-row-3");
    assert_eq!(active(&mut view), vec![SharedString::from("items-row-3")]);
    view.press("down");
    assert_eq!(active(&mut view), vec![SharedString::from("items-row-4")]);
}

#[gpui::test]
fn a_double_click_activates_once_in_either_mode(cx: &mut TestAppContext) {
    let mut view = open(cx, 1_000, RowHeights::Uniform(20.0));
    press_at(&mut view, "items-row-2", 1);
    press_at(&mut view, "items-row-2", 2);
    assert_eq!(activations(&view), 1, "a double click activates");
    view.update(|h, _, cx| {
        h.on_click = true;
        cx.notify();
    });
    press_at(&mut view, "items-row-3", 1);
    press_at(&mut view, "items-row-3", 2);
    assert_eq!(
        activations(&view),
        2,
        "a click activates; its second click does not"
    );
}

#[gpui::test]
fn held_keys_that_change_nothing_do_nothing(cx: &mut TestAppContext) {
    let rows = Rows::new(1_000);
    let mut view = open_with(
        cx,
        rows.clone(),
        RowHeights::Uniform(20.0),
        SelectionMode::Multiple,
    );
    view.click("items-row-0");
    view.press("end");
    let selects = view.read(|h, _| h.selects.clone());
    selects.set(0);
    rows.reset_counts();
    view.press_held("down", 10);
    view.press_held("shift-down", 10);
    assert_eq!(selects.get(), 0, "the host hears nothing");
    assert_eq!(rows.renders.get(), 0, "and nothing is drawn");
    view.press("ctrl-a");
    rows.reset_counts();
    view.press_held("ctrl-a", 10);
    assert_eq!(
        (rows.renders.get(), rows.keys.get()),
        (0, 0),
        "all is all already"
    );
    // Space toggles once per press.
    view.press("home");
    view.press("ctrl-down");
    view.press_held("ctrl-space", 7);
    assert!(
        state(&view).is_selected(1),
        "eight key-downs of one press toggle it once"
    );
}

#[gpui::test]
fn the_range_anchor_and_a_pending_scroll_follow_their_rows(cx: &mut TestAppContext) {
    // Keys 10..1010; then ten rows arrive before them.
    let rows = Rows::new(1_000);
    rows.base.set(10);
    let mut view = open_with(cx, rows, RowHeights::Uniform(20.0), SelectionMode::Multiple);
    view.click("items-row-15");
    view.press("shift-down shift-down");
    let arrive = |h: &mut Host| {
        h.rows.base.set(0);
        h.rows.count.set(h.rows.count.get() + 10);
        h.rows.revision.set(h.rows.revision.get() + 1);
    };
    view.update(|h, _, cx| {
        arrive(h);
        cx.notify();
    });
    view.press("shift-down");
    let mut selected = state(&view).selected();
    selected.sort();
    assert_eq!(
        selected,
        vec![15, 16, 17, 18],
        "the range keeps its first row"
    );
    // A scroll asked for the cursor's row, then rows arrive before the frame shows it.
    view.update(|h, _, cx| {
        h.state.select(900, 910);
        arrive(h);
        cx.notify();
    });
    assert_eq!(state(&view).cursor(), Some((910, 910)));
    assert!(
        state(&view).visible_range().contains(&910),
        "the row asked for is shown"
    );
}

#[gpui::test]
fn type_ahead_asks_an_indexed_provider_instead_of_reading_every_name(cx: &mut TestAppContext) {
    let rows = Rows::new(1_000);
    let mut view = open_with(
        cx,
        rows.clone(),
        RowHeights::Uniform(20.0),
        SelectionMode::Single,
    );
    view.click("items-row-0");
    // A first key: the switch from pointer to keyboard redraws once by itself.
    view.press("home");
    rows.reset_counts();
    view.type_text("z");
    assert_eq!(
        rows.names.get(),
        1_000,
        "the default reads every name when none matches"
    );
    let rows = Rows::new(1_000);
    let mut indexed = Rc::into_inner(rows).expect("one owner");
    indexed.indexed = true;
    let rows = Rc::new(indexed);
    let mut view = open_with(
        cx,
        rows.clone(),
        RowHeights::Uniform(20.0),
        SelectionMode::Single,
    );
    view.click("items-row-0");
    // A first key: the switch from pointer to keyboard redraws once by itself.
    view.press("home");
    rows.reset_counts();
    view.type_text("z");
    assert_eq!((rows.names.get(), rows.finds.get()), (0, 1));
}
