//! The tree by keyboard and pointer, its counted work over 100,000 rows, and as assistive
//! technology sees it.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, Role, SharedString, Styled, TestAppContext, Window, div,
    prelude::FluentBuilder, px,
};

use super::{TreeHierarchy, TreeNodes, TreeRow, TreeState, tree};
use crate::list::RowKey;
use crate::testing::ViewTest;

/// `roots` top-level nodes (keys from 1), each with `children` children (keys from
/// 1_000_000, a thousand per root); the first child of each root has three leaves (keys from
/// 2_000_000). What the tree asked is counted.
pub(super) struct Nodes {
    pub roots: usize,
    pub children: usize,
    pub asked: Cell<usize>,
    pub renders: Cell<usize>,
}

pub(super) const CHILD: u64 = 1_000_000;
pub(super) const LEAF: u64 = 2_000_000;

impl Nodes {
    pub fn ask(&self) {
        self.asked.set(self.asked.get() + 1);
    }
}

impl TreeHierarchy for Nodes {
    fn children(&self, parent: Option<RowKey>) -> usize {
        self.ask();
        match parent {
            None => self.roots,
            Some(key) if key < CHILD => self.children,
            Some(key) if key < LEAF && key.is_multiple_of(1000) => 3,
            Some(_) => 0,
        }
    }
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        self.ask();
        match parent {
            None => index as u64 + 1,
            Some(key) if key < CHILD => CHILD + (key - 1) * 1000 + index as u64,
            Some(key) => LEAF + (key - CHILD) + index as u64,
        }
    }
    fn has_children(&self, node: RowKey) -> bool {
        self.ask();
        node < CHILD || (node < LEAF && node.is_multiple_of(1000))
    }
}

impl TreeNodes for Nodes {
    fn name(&self, node: RowKey) -> SharedString {
        match node {
            n if n < CHILD => format!("root {n}"),
            n if n < LEAF => format!("item {}", n - CHILD),
            n => format!("leaf {}", n - LEAF),
        }
        .into()
    }
    fn render(&self, rows: &[TreeRow], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        self.renders.set(self.renders.get() + 1);
        rows.iter()
            .map(|row| {
                // Root 3 holds a focusable control of its own.
                let inner = (row.node == 3).then(|| {
                    let focus = crate::focus::handle("files-inner", window, cx);
                    div().id("files-inner").track_focus(&focus).child("x")
                });
                div()
                    .child(format!("{}", row.node))
                    .children(inner)
                    .into_any_element()
            })
            .collect()
    }
}

struct Host {
    state: TreeState,
    nodes: Rc<Nodes>,
    opened: Rc<RefCell<Vec<RowKey>>>,
    /// The nodes the host was told the cursor moved to.
    told: Rc<RefCell<Vec<(RowKey, usize)>>>,
    height: f32,
    /// The tree keeps its cursor in view when it gets shorter.
    keep_cursor: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (opened, told) = (self.opened.clone(), self.told.clone());
        let nodes: Rc<dyn TreeNodes> = self.nodes.clone();
        div().p(px(10.0)).child(
            tree("files", &self.state, nodes)
                .name("Files")
                .on_activate(move |key, _, _, _| opened.borrow_mut().push(key))
                .on_select(move |key, index, _, _| told.borrow_mut().push((key, index)))
                .when(self.keep_cursor, super::Tree::keep_cursor_in_view)
                .w(px(300.0))
                .h(px(self.height)),
        )
    }
}

fn open(cx: &mut TestAppContext, roots: usize, children: usize) -> ViewTest<Host> {
    ViewTest::open(cx, (400.0, 300.0), move |_, _| Host {
        state: TreeState::new(20.0),
        nodes: Rc::new(Nodes {
            roots,
            children,
            asked: Cell::default(),
            renders: Cell::default(),
        }),
        opened: Rc::default(),
        told: Rc::default(),
        height: 200.0,
        keep_cursor: false,
    })
}

fn cursor(view: &ViewTest<Host>) -> Option<(RowKey, usize)> {
    view.read(|h, _| h.state.list().cursor())
}

#[gpui::test]
fn a_tree_that_keeps_its_cursor_in_view_follows_it_as_it_gets_shorter(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut view = open(cx, 50, 10);
        view.update(|host, _, cx| {
            host.keep_cursor = keep;
            cx.notify();
        });
        // The cursor on the eleventh root, the last row on screen.
        view.click("files-row-1");
        view.press("pagedown");
        assert_eq!(cursor(&view), Some((11, 10)));
        view.update(|host, _, cx| {
            host.height = 150.0;
            cx.notify();
        });
        view.settle();
        let whole = view.exists("files-row-11") && {
            let (list, row) = (view.bounds("files"), view.bounds("files-row-11"));
            row.top() >= list.top() && row.bottom() <= list.bottom()
        };
        assert_eq!(whole, keep, "kept: {keep}");
        let scrolled = view.read(|host, _| host.state.list().scroll_top());
        assert_eq!(scrolled, if keep { 70.0 } else { 20.0 }, "kept: {keep}");
    }
}

#[gpui::test]
fn the_arrows_fold_unfold_and_walk_the_levels(cx: &mut TestAppContext) {
    let mut view = open(cx, 50, 10);
    view.click("files-row-1");
    view.press("right");
    assert!(view.read(|h, _| h.state.is_expanded(1)), "Right unfolds");
    assert_eq!(view.read(|h, _| h.state.shown()), 60);
    view.press("right");
    assert_eq!(
        cursor(&view),
        Some((CHILD, 1)),
        "Right again: the first child"
    );
    view.press("right right");
    assert_eq!(
        cursor(&view),
        Some((LEAF, 2)),
        "unfolds item 0, then its first leaf"
    );
    view.press("left");
    assert_eq!(
        cursor(&view),
        Some((CHILD, 1)),
        "Left on a leaf: its parent"
    );
    view.press("left");
    assert_eq!(view.read(|h, _| h.state.shown()), 60, "Left folds the item");
    view.press("left");
    assert_eq!(
        cursor(&view),
        Some((1, 0)),
        "Left on a folded item: its parent"
    );
    view.press("left");
    assert_eq!(view.read(|h, _| h.state.shown()), 50, "Left folds the root");
    view.press("end");
    assert_eq!(cursor(&view), Some((50, 49)));
    view.press("home");
    view.type_text("root");
    view.press("space");
    view.type_text("4");
    assert_eq!(
        cursor(&view),
        Some((4, 3)),
        "type-ahead finds a node by name"
    );
}

#[gpui::test]
fn the_tree_reports_levels_states_and_positions(cx: &mut TestAppContext) {
    let mut view = open(cx, 50, 10);
    view.click("files-row-2");
    view.press("right");
    let shown = view.elements();
    let find = |id: &str| shown.iter().find(|e| e.id == id).cloned();
    let tree = find("files").expect("the tree");
    assert_eq!(
        (tree.role, tree.name.as_deref()),
        (Some(Role::Tree), Some("Files"))
    );
    let root = find("files-row-2").expect("root 2");
    assert_eq!(root.role, Some(Role::TreeItem));
    assert_eq!(root.states, vec!["selected", "expanded"]);
    assert_eq!((root.level, root.position), (Some(1), Some((2, 50))));
    let folded = find("files-row-1").expect("root 1");
    assert_eq!(folded.states, vec!["collapsed"]);
    let child = find(&format!("files-row-{}", CHILD + 1000 + 3)).expect("a child of root 2");
    assert_eq!((child.level, child.position), (Some(2), Some((4, 10))));
    let leaf_parent = find(&format!("files-row-{}", CHILD + 1001)).expect("a childless item");
    assert_eq!(
        leaf_parent.states,
        Vec::<&str>::new(),
        "a leaf is neither state"
    );
}

#[gpui::test]
fn the_pointer_unfolds_and_enter_activates_a_leaf_once(cx: &mut TestAppContext) {
    let mut view = open(cx, 50, 10);
    // A double click on a node with children folds or unfolds it.
    let at = view.bounds("files-row-1").center();
    view.cx().simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    view.settle();
    assert!(view.read(|h, _| h.state.is_expanded(1)));
    view.press("down down");
    assert_eq!(cursor(&view), Some((CHILD + 1, 2)));
    view.press_held("enter", 10);
    assert_eq!(
        *view.read(|h, _| h.opened.borrow().clone()),
        vec![CHILD + 1],
        "a held Enter activates one leaf"
    );
    assert!(view.read(|h, _| h.state.list().is_selected(CHILD + 1)));
}

#[gpui::test]
fn unfolding_one_node_of_100000_rows_asks_only_about_its_children(cx: &mut TestAppContext) {
    // 1,000 roots of 100 children; every root but the first unfolded: 100,900 rows.
    let mut view = ViewTest::open(cx, (400.0, 300.0), |_, _| {
        let state = TreeState::new(20.0);
        state.mark_expanded(2..=1000);
        Host {
            state,
            nodes: Rc::new(Nodes {
                roots: 1000,
                children: 100,
                asked: Cell::default(),
                renders: Cell::default(),
            }),
            opened: Rc::default(),
            told: Rc::default(),
            height: 200.0,
            keep_cursor: false,
        }
    });
    assert_eq!(view.read(|h, _| h.state.shown()), 100_900);
    view.click("files-row-1");
    // A first key: the switch from pointer to keyboard redraws the window once by itself.
    view.press("home");
    let nodes = view.read(|h, _| h.nodes.clone());
    nodes.asked.set(0);
    nodes.renders.set(0);
    view.press("right");
    assert_eq!(view.read(|h, _| h.state.shown()), 101_000);
    assert_eq!(
        nodes.asked.get(),
        1 + 100 + 100,
        "the children's number, then each child and whether it has children"
    );
    assert_eq!(
        nodes.renders.get(),
        1,
        "one frame, one call for its shown rows"
    );
    assert_eq!(cursor(&view), Some((1, 0)), "the cursor stays on its node");
    nodes.asked.set(0);
    view.press("left");
    assert_eq!(view.read(|h, _| h.state.shown()), 100_900);
    assert_eq!(nodes.asked.get(), 0, "folding asks nothing");
    view.press("end");
    assert_eq!(cursor(&view).map(|(_, i)| i), Some(100_899));
    assert!(view.exists(&format!("files-row-{}", CHILD + 999 * 1000 + 99)));
}

/// Root 1 unfolded and the cursor on its child 50 (row 51), then the view scrolled back to
/// the top.
fn cursor_on_child_50(cx: &mut TestAppContext) -> ViewTest<Host> {
    let mut view = open(cx, 50, 100);
    view.click("files-row-1");
    view.press("right");
    for _ in 0..51 {
        view.press("down");
    }
    assert_eq!(cursor(&view), Some((CHILD + 50, 51)));
    let at = view.bounds("files").center();
    view.cx().simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(10_000.0))),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    view.settle();
    view.read(|h, _| h.told.borrow_mut().clear());
    view
}

fn folded_to_root(view: &ViewTest<Host>) {
    assert_eq!(view.read(|h, _| h.state.shown()), 50);
    assert_eq!(
        cursor(view),
        Some((1, 0)),
        "the cursor goes to the folded node"
    );
    assert_eq!(view.read(|h, _| h.state.list().selected()), vec![1]);
    assert_eq!(
        *view.read(|h, _| h.told.borrow().clone()),
        vec![(1, 0)],
        "the host is told once"
    );
}

#[gpui::test]
fn folding_by_the_triangle_takes_the_cursor_out_of_the_subtree(cx: &mut TestAppContext) {
    let mut view = cursor_on_child_50(cx);
    // The triangle is the first 16px of root 1's row (depth 0).
    let row = view.bounds("files-row-1");
    let triangle = gpui::point(row.left() + px(8.0), row.center().y);
    let cx = view.cx();
    cx.simulate_mouse_move(triangle, None, Modifiers::none());
    cx.simulate_mouse_down(triangle, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(triangle, MouseButton::Left, Modifiers::none());
    view.settle();
    folded_to_root(&view);
}

#[gpui::test]
fn folding_by_the_api_takes_the_cursor_out_of_the_subtree(cx: &mut TestAppContext) {
    let mut view = cursor_on_child_50(cx);
    view.update(|h, _, cx| {
        assert!(h.state.collapse(0));
        cx.notify();
    });
    folded_to_root(&view);
}

#[gpui::test]
fn left_and_right_act_only_with_the_focus_on_the_tree(cx: &mut TestAppContext) {
    let mut view = open(cx, 50, 10);
    view.click("files-row-3");
    view.press("right left");
    assert!(
        !view.read(|h, _| h.state.is_expanded(3)),
        "with the focus, they act"
    );
    // The focus on the row's own control: the tree's keys go on.
    view.update(|_, window, cx| {
        let inner = crate::focus::handle("files-inner", window, cx);
        window.focus(&inner, cx);
    });
    view.press("right");
    assert!(!view.read(|h, _| h.state.is_expanded(3)));
}
