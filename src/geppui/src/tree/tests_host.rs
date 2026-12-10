//! What the host hears and chooses: every fold and unfold, a single click, Space, the
//! indentation and its minimum for the content, each row's description, folds and unfolds by
//! key, children listed later, keys and presses that come before the next frame, and a host
//! that reads the tree while it is asked.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    SharedString, Styled, TestAppContext, Window, div, prelude::FluentBuilder, px,
};

use super::tests::{CHILD, LEAF, Nodes};
use super::{Tree, TreeHierarchy, TreeNodes, TreeRow, TreeState, tree};
use crate::AutomationId;
use crate::keymap::Keymap;
use crate::keymap::lists::{list as list_keys, tree as tree_keys};
use crate::list::RowKey;
use crate::testing::ViewTest;

/// The tree of [`Nodes`], but the top level and the roots in `grown` have the number of
/// children given there (as after the host listed them again), each even root has a
/// description, and each row's content is named `files-label-{key}`. What the tree asked is
/// counted: the questions and render calls as [`Nodes`] counts them, and the rows built, the
/// names and the descriptions read apart.
pub(super) struct Listed {
    pub nodes: Nodes,
    pub top: Cell<Option<usize>>,
    pub grown: RefCell<HashMap<RowKey, usize>>,
    pub built: Cell<usize>,
    pub names: Cell<usize>,
    pub described: Cell<usize>,
    pub finds: Cell<usize>,
    /// A tree the host reads each time it is asked for children, and how often it did.
    pub peek: RefCell<Option<TreeState>>,
    pub peeked: Cell<usize>,
}

impl Listed {
    pub fn new(roots: usize, children: usize) -> Rc<Self> {
        Rc::new(Self {
            nodes: Nodes {
                roots,
                children,
                asked: Cell::default(),
                renders: Cell::default(),
            },
            top: Cell::default(),
            grown: RefCell::default(),
            built: Cell::default(),
            names: Cell::default(),
            described: Cell::default(),
            finds: Cell::default(),
            peek: RefCell::default(),
            peeked: Cell::default(),
        })
    }

    /// The host listed `parent` again (`None`: the top level) and found `count` children.
    pub fn list(&self, parent: Option<RowKey>, count: usize) {
        match parent {
            None => self.top.set(Some(count)),
            Some(node) => {
                self.grown.borrow_mut().insert(node, count);
            }
        }
    }
}

impl TreeHierarchy for Listed {
    fn children(&self, parent: Option<RowKey>) -> usize {
        if let Some(state) = self.peek.borrow().as_ref() {
            // Reads while the tree asks: none of its state is borrowed.
            let _ = (
                state.shown(),
                state.row(0),
                state.is_expanded(1),
                state.index_of(1),
            );
            self.peeked.set(self.peeked.get() + 1);
        }
        let grown = match parent {
            None => self.top.get(),
            Some(node) => self.grown.borrow().get(&node).copied(),
        };
        match grown {
            Some(count) => {
                self.nodes.ask();
                count
            }
            None => self.nodes.children(parent),
        }
    }
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        self.nodes.child(parent, index)
    }
    fn has_children(&self, node: RowKey) -> bool {
        self.nodes.has_children(node)
    }
}

impl TreeNodes for Listed {
    fn name(&self, node: RowKey) -> SharedString {
        self.names.set(self.names.get() + 1);
        self.nodes.name(node)
    }
    fn description(&self, node: RowKey) -> Option<SharedString> {
        self.described.set(self.described.get() + 1);
        (node < CHILD && node.is_multiple_of(2)).then(|| format!("even root {node}").into())
    }
    fn render(&self, rows: &[TreeRow], _: &mut Window, _: &mut App) -> Vec<AnyElement> {
        self.nodes.renders.set(self.nodes.renders.get() + 1);
        self.built.set(self.built.get() + rows.len());
        rows.iter()
            .map(|row| {
                div()
                    .automation_id(format!("files-label-{}", row.node))
                    .child(format!("{}", row.node))
                    .into_any_element()
            })
            .collect()
    }
}

/// [`Listed`] with an index of its names for type-ahead, which here never matches.
struct Indexed(Rc<Listed>);

impl TreeHierarchy for Indexed {
    fn children(&self, parent: Option<RowKey>) -> usize {
        self.0.children(parent)
    }
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        self.0.child(parent, index)
    }
    fn has_children(&self, node: RowKey) -> bool {
        self.0.has_children(node)
    }
}

impl TreeNodes for Indexed {
    fn name(&self, node: RowKey) -> SharedString {
        self.0.name(node)
    }
    fn description(&self, node: RowKey) -> Option<SharedString> {
        self.0.description(node)
    }
    fn find_prefix(&self, _: &str, _: usize, _: &TreeState) -> Option<usize> {
        self.0.finds.set(self.0.finds.get() + 1);
        None
    }
    fn render(&self, rows: &[TreeRow], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        self.0.render(rows, window, cx)
    }
}

/// What the host chose for its tree.
#[derive(Default)]
pub(super) struct Options {
    pub on_click: bool,
    pub on_space: bool,
    pub indent: Option<f32>,
    pub min_content: Option<f32>,
    /// The tree's width (300px by default).
    pub width: Option<f32>,
    pub indexed: bool,
    pub inert: bool,
    pub locked: bool,
}

/// A tree 200px tall; the leaves opened, the cursor's moves and the folds and unfolds the
/// host heard are recorded.
pub(super) struct Host {
    pub state: TreeState,
    pub nodes: Rc<Listed>,
    pub options: Options,
    pub opened: Rc<RefCell<Vec<RowKey>>>,
    pub told: Rc<RefCell<Vec<(RowKey, usize)>>>,
    pub toggled: Rc<RefCell<Vec<(RowKey, bool)>>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (opened, told) = (self.opened.clone(), self.told.clone());
        let toggled = self.toggled.clone();
        let o = &self.options;
        let nodes: Rc<dyn TreeNodes> = if o.indexed {
            Rc::new(Indexed(self.nodes.clone()))
        } else {
            self.nodes.clone()
        };
        let files = tree("files", &self.state, nodes)
            .name("Files")
            .on_activate(move |key, _, _, _| opened.borrow_mut().push(key))
            .on_select(move |key, index, _, _| told.borrow_mut().push((key, index)))
            .on_toggled(move |key, open, _, _| toggled.borrow_mut().push((key, open)))
            .when(o.on_click, Tree::activate_on_click)
            .when(o.on_space, Tree::activate_on_space)
            .inert(o.inert)
            .locked(o.locked)
            .when_some(o.indent, Tree::indent)
            .when_some(o.min_content, Tree::min_content_width);
        let width = o.width.unwrap_or(300.0);
        div().p(px(10.0)).child(files.w(px(width)).h(px(200.0)))
    }
}

pub(super) fn open(cx: &mut TestAppContext, nodes: Rc<Listed>, state: TreeState) -> ViewTest<Host> {
    open_with_keymap(cx, &Keymap::defaults(), nodes, state)
}

fn open_with_keymap(
    cx: &mut TestAppContext,
    keymap: &Keymap,
    nodes: Rc<Listed>,
    state: TreeState,
) -> ViewTest<Host> {
    ViewTest::open_with_keymap(cx, keymap, (400.0, 300.0), move |_, _| Host {
        state,
        nodes,
        options: Options::default(),
        opened: Rc::default(),
        told: Rc::default(),
        toggled: Rc::default(),
    })
}

pub(super) fn choose(view: &mut ViewTest<Host>, f: impl FnOnce(&mut Options)) {
    view.update(|h, _, cx| {
        f(&mut h.options);
        cx.notify();
    });
}

pub(super) fn cursor(view: &ViewTest<Host>) -> Option<(RowKey, usize)> {
    view.read(|h, _| h.state.list().cursor())
}

fn expanded(view: &ViewTest<Host>, node: RowKey) -> bool {
    view.read(|h, _| h.state.is_expanded(node))
}

fn shown(view: &ViewTest<Host>) -> usize {
    view.read(|h, _| h.state.shown())
}

/// The folds and unfolds the host heard since the last call.
fn heard(view: &ViewTest<Host>) -> Vec<(RowKey, bool)> {
    view.read(|h, _| h.toggled.take())
}

fn opened(view: &ViewTest<Host>) -> Vec<RowKey> {
    view.read(|h, _| h.opened.borrow().clone())
}

/// A press of the primary button at `at`, the `clicks`th of a series, and its release, with
/// no move of the pointer before it.
fn press_point(view: &mut ViewTest<Host>, at: gpui::Point<gpui::Pixels>, clicks: usize) {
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

/// A press on the centre of `id`, as the last frame drew it.
fn press_at(view: &mut ViewTest<Host>, id: &str, clicks: usize) {
    let at = view.bounds(id).center();
    press_point(view, at, clicks);
}

/// The bounds of node `key`'s disclosure triangle as the last frame drew it: the column of
/// [`super::DISCLOSURE_WIDTH`] before its content (`files-label-{key}`), the icon centred in
/// it.
pub(super) fn triangle_bounds<V: 'static>(
    view: &mut ViewTest<V>,
    key: RowKey,
) -> gpui::Bounds<gpui::Pixels> {
    let content = view.bounds(&format!("files-label-{key}"));
    let row = view.bounds(&format!("files-row-{key}"));
    let icon = px(super::DISCLOSURE_ICON);
    let inset = (px(super::DISCLOSURE_WIDTH) - icon) / 2.0;
    let left = content.left() - px(super::DISCLOSURE_WIDTH) + inset;
    gpui::Bounds::new(
        gpui::point(left, row.center().y - icon / 2.0),
        gpui::size(icon, icon),
    )
}

/// A press on the disclosure triangle of node `key`, as the last frame drew it.
fn triangle(view: &mut ViewTest<Host>, key: RowKey) {
    let at = triangle_bounds(view, key).center();
    press_point(view, at, 1);
}

#[gpui::test]
fn the_host_hears_every_fold_and_unfold(cx: &mut TestAppContext) {
    let mut view = open(cx, Listed::new(50, 10), TreeState::new(20.0));
    view.click("files-row-1");
    // Right unfolds and Left folds; Left on a folded child only moves to its parent.
    view.press("right down left left");
    assert_eq!(heard(&view), vec![(1, true), (1, false)], "the keys");
    triangle(&mut view, 2);
    triangle(&mut view, 2);
    assert_eq!(heard(&view), vec![(2, true), (2, false)], "the triangle");
    view.press("enter enter");
    press_at(&mut view, "files-row-3", 2);
    press_at(&mut view, "files-row-3", 2);
    assert_eq!(
        heard(&view),
        vec![(1, true), (1, false), (3, true), (3, false)],
        "Enter and a double click"
    );
    choose(&mut view, |o| o.on_click = true);
    view.click("files-row-4");
    view.click("files-row-4");
    triangle(&mut view, 5);
    assert_eq!(
        heard(&view),
        vec![(4, true), (4, false), (5, true)],
        "a click, and a click on the triangle toggles once"
    );
    assert!(expanded(&view, 5) && !expanded(&view, 4));
}

#[gpui::test]
fn a_single_click_activates_when_asked(cx: &mut TestAppContext) {
    let mut view = open(cx, Listed::new(50, 10), TreeState::new(20.0));
    view.click("files-row-1");
    view.click("files-row-2");
    assert!(
        !expanded(&view, 1) && !expanded(&view, 2),
        "a click selects"
    );
    view.press("right");
    view.click(&format!("files-row-{}", CHILD + 1001));
    assert_eq!(opened(&view), Vec::<RowKey>::new(), "a click opens no leaf");
    choose(&mut view, |o| o.on_click = true);
    let leaf = format!("files-row-{}", CHILD + 1002);
    press_at(&mut view, &leaf, 1);
    press_at(&mut view, &leaf, 2);
    assert_eq!(
        opened(&view),
        vec![CHILD + 1002],
        "a click opens a leaf; its second click does not again"
    );
    assert_eq!(cursor(&view), Some((CHILD + 1002, 4)), "and selects it");
    press_at(&mut view, "files-row-1", 1);
    press_at(&mut view, "files-row-1", 2);
    assert!(
        expanded(&view, 1),
        "a click unfolds; its second click does not fold"
    );
    assert_eq!(heard(&view), vec![(2, true), (1, true)]);
}

#[gpui::test]
fn space_activates_when_asked(cx: &mut TestAppContext) {
    let mut view = open(cx, Listed::new(50, 10), TreeState::new(20.0));
    view.click("files-row-1");
    view.press("space");
    assert!(!expanded(&view, 1), "without the option Space selects");
    choose(&mut view, |o| o.on_space = true);
    view.press("space down space down");
    assert_eq!(
        heard(&view),
        vec![(1, true), (CHILD, true)],
        "Space unfolds"
    );
    assert_eq!(cursor(&view), Some((LEAF, 2)));
    view.press_held("space", 5);
    assert_eq!(opened(&view), vec![LEAF], "a held Space opens a leaf once");

    // Ctrl+Space types the space of a name.
    let mut view = open(cx, Listed::new(50, 10), TreeState::new(20.0));
    choose(&mut view, |o| o.on_space = true);
    view.click("files-row-1");
    view.type_text("root");
    assert_eq!(
        cursor(&view),
        Some((2, 1)),
        "type-ahead finds the next root"
    );
    view.press("ctrl-space");
    view.type_text("5");
    assert_eq!(cursor(&view), Some((5, 4)), "\"root 5\"");
    assert!(heard(&view).is_empty(), "Ctrl+Space unfolds nothing");
    view.press("space");
    assert_eq!(heard(&view), vec![(5, true)]);
}

#[gpui::test]
fn the_host_rebinds_space_like_any_other_key(cx: &mut TestAppContext) {
    let mut keymap = Keymap::defaults();
    let context = Some(tree_keys::SPACE_ACTIVATES);
    assert_eq!(keymap.unbind("space", context), 1);
    keymap.bind("f5", list_keys::Activate, context);
    let mut view = open_with_keymap(cx, &keymap, Listed::new(50, 10), TreeState::new(20.0));
    choose(&mut view, |o| o.on_space = true);
    view.click("files-row-1");
    view.press("space");
    assert!(heard(&view).is_empty(), "Space selects again");
    view.press("f5");
    assert_eq!(heard(&view), vec![(1, true)], "F5 activates");
}

/// The left edge of each row's content, from its row's: the indentation and the triangle's
/// column.
fn offsets<const N: usize>(view: &mut ViewTest<Host>, keys: [RowKey; N]) -> [gpui::Pixels; N] {
    keys.map(|key| {
        let row = view.bounds(&format!("files-row-{key}"));
        view.bounds(&format!("files-label-{key}")).left() - row.left()
    })
}

#[gpui::test]
fn the_indent_follows_the_host(cx: &mut TestAppContext) {
    let mut view = open(cx, Listed::new(50, 10), TreeState::new(20.0));
    view.click("files-row-1");
    // Root 1, its first child and that child's leaves: depths 0, 1 and 2.
    view.press("right down right");
    assert_eq!(
        offsets(&mut view, [1, CHILD, LEAF]),
        [px(16.0), px(32.0), px(48.0)],
        "16px a level by default, then the triangle's column of 16px"
    );
    choose(&mut view, |o| o.indent = Some(12.0));
    assert_eq!(
        offsets(&mut view, [1, CHILD, LEAF]),
        [px(16.0), px(28.0), px(40.0)]
    );
}

#[gpui::test]
fn a_narrow_tree_keeps_the_content_s_minimum_width(cx: &mut TestAppContext) {
    let mut view = open(cx, Listed::new(50, 10), TreeState::new(20.0));
    choose(&mut view, |o| {
        o.indent = Some(12.0);
        o.width = Some(120.0);
    });
    view.click("files-row-1");
    view.press("right down right");
    assert_eq!(
        offsets(&mut view, [1, CHILD, LEAF]),
        [px(16.0), px(28.0), px(40.0)],
        "without a minimum the indentation never shrinks"
    );
    choose(&mut view, |o| o.min_content = Some(70.0));
    let row = view.bounds(&format!("files-row-{LEAF}")).size.width;
    assert!(
        row - px(70.0) < px(40.0),
        "the leaves' 24px do not fit: {row:?}"
    );
    assert_eq!(
        offsets(&mut view, [1, CHILD, LEAF]),
        [px(16.0), px(28.0), row - px(70.0)],
        "the leaves' indentation shrinks to keep 70px for their content; the triangle's \
         column and the shallower rows keep theirs"
    );
}

#[gpui::test]
fn a_row_reports_its_description(cx: &mut TestAppContext) {
    let nodes = Listed::new(50, 10);
    let mut view = open(cx, nodes.clone(), TreeState::new(20.0));
    let shown = view.elements();
    let row = |key: RowKey| {
        shown
            .iter()
            .find(|e| e.id == format!("files-row-{key}"))
            .cloned()
            .expect("a shown row")
    };
    assert_eq!(
        (row(2).name.as_deref(), row(2).description.as_deref()),
        (Some("root 2"), Some("even root 2"))
    );
    assert_eq!(row(1).description, None);
    for counter in [
        &nodes.described,
        &nodes.names,
        &nodes.built,
        &nodes.nodes.renders,
    ] {
        counter.set(0);
    }
    view.update(|_, window, _| window.refresh());
    assert_eq!(
        (
            nodes.nodes.renders.get(),
            nodes.built.get(),
            nodes.names.get(),
            nodes.described.get()
        ),
        (1, 13, 13, 13),
        "one frame builds the ten rows on screen and the three after them, and reads the \
         name and description of each"
    );
}

#[gpui::test]
fn the_host_folds_and_unfolds_by_key(cx: &mut TestAppContext) {
    let nodes = Listed::new(50, 10);
    let mut view = open(cx, nodes, TreeState::new(20.0));
    let set = |view: &mut ViewTest<Host>, node: RowKey, open: bool| {
        view.update(|h, _, cx| {
            cx.notify();
            h.state.set_expanded(node, open, h.nodes.as_ref())
        })
    };
    assert!(set(&mut view, 3, true));
    assert_eq!(
        (shown(&view), view.read(|h, _| h.state.index_of(3))),
        (60, Some(2)),
        "a shown node unfolds at once"
    );
    assert!(set(&mut view, 3, false) && shown(&view) == 50);
    // Root 1's first child is not shown: it is only recorded, and shows unfolded with root 1.
    assert_eq!(view.read(|h, _| h.state.index_of(CHILD)), None);
    assert!(set(&mut view, CHILD, true) && shown(&view) == 50);
    assert!(set(&mut view, 1, true));
    assert_eq!(
        shown(&view),
        63,
        "root 1's ten children and its first child's three"
    );
    // Folding a node that is not shown forgets it.
    assert!(set(&mut view, 1, false));
    assert!(set(&mut view, CHILD, false) && !expanded(&view, CHILD));
    assert!(set(&mut view, 1, true));
    assert_eq!(shown(&view), 60, "its first child folded");
    // A shown node marked unfolded is only recorded; setting it inserts its rows.
    view.update(|h, _, _| h.state.mark_expanded([5]));
    assert!(expanded(&view, 5) && shown(&view) == 60);
    assert!(set(&mut view, 5, true));
    assert_eq!(shown(&view), 70);
    assert!(
        heard(&view).is_empty(),
        "the host is not told of its own changes"
    );
}

#[gpui::test]
fn the_host_replaces_the_top_level(cx: &mut TestAppContext) {
    let nodes = Listed::new(50, 10);
    let mut view = open(cx, nodes.clone(), TreeState::new(20.0));
    view.click("files-row-5");
    view.update(|h, _, cx| {
        cx.notify();
        h.state.set_expanded(4, true, h.nodes.as_ref())
    });
    view.read(|h, _| h.told.take());
    let replace = |view: &mut ViewTest<Host>, count: usize| {
        nodes.list(None, count);
        view.update(|h, _, cx| {
            cx.notify();
            h.state.replace_children(None, h.nodes.as_ref())
        })
    };
    assert!(replace(&mut view, 3));
    assert_eq!(shown(&view), 3);
    assert_eq!(
        (cursor(&view), view.read(|h, _| h.told.take())),
        (Some((3, 2)), vec![(3, 2)]),
        "root 5 went: the cursor goes to the row now at its place, and the host is told"
    );
    assert!(
        !expanded(&view, 4),
        "root 4 went: its unfolded state is forgotten"
    );
    assert!(replace(&mut view, 50));
    assert_eq!((shown(&view), cursor(&view)), (50, Some((3, 2))));
}

#[gpui::test]
fn keys_and_presses_act_on_their_node_after_rows_moved(cx: &mut TestAppContext) {
    let nodes = Listed::new(50, 2);
    let mut view = open(cx, nodes.clone(), TreeState::new(20.0));
    view.click("files-row-2");
    view.press("right");
    view.click("files-row-4");
    // The first key after the pointer redraws by itself; this one leaves the cursor in place.
    view.press("down up");
    assert_eq!(cursor(&view), Some((4, 5)));
    assert_eq!(heard(&view), vec![(2, true)]);
    // Root 2's listing lands with `count` children before the next frame: the rows the
    // list stored at the last frame are out of date.
    let land = |view: &mut ViewTest<Host>, count: usize| {
        nodes.list(Some(2), count);
        view.update(|h, _, _| h.state.replace_children(Some(2), h.nodes.as_ref()));
        let (drawn, now) = view.read(|h, _| (h.state.list().total(), h.state.shown()));
        assert_ne!(drawn, now, "no frame drew the change");
    };
    land(&mut view, 5);
    view.press("right");
    assert!(expanded(&view, 4), "Right unfolds the cursor's node");
    land(&mut view, 2);
    view.press("left");
    assert!(!expanded(&view, 4), "Left folds it");
    land(&mut view, 5);
    view.press("enter");
    assert!(expanded(&view, 4), "Enter unfolds it");
    view.press("enter");
    // Root 5 is the last row on screen; three rows above it go.
    land(&mut view, 2);
    triangle(&mut view, 5);
    assert!(
        expanded(&view, 5) && !expanded(&view, 8),
        "a press on root 5's triangle unfolds root 5"
    );
    // Root 6 is the last row on screen; three rows arrive above it.
    land(&mut view, 5);
    press_at(&mut view, "files-row-6", 1);
    assert_eq!(
        cursor(&view).map(|(key, _)| key),
        Some(6),
        "a press selects root 6"
    );
    assert_eq!(
        heard(&view),
        vec![(4, true), (4, false), (4, true), (4, false), (5, true)]
    );
}

#[gpui::test]
fn a_host_may_read_the_tree_while_it_is_asked(cx: &mut TestAppContext) {
    let nodes = Listed::new(50, 10);
    let state = TreeState::new(20.0);
    *nodes.peek.borrow_mut() = Some(state.clone());
    let mut view = open(cx, nodes.clone(), state);
    view.click("files-row-1");
    view.press("right");
    nodes.list(Some(1), 20);
    view.update(|h, _, cx| {
        cx.notify();
        assert!(h.state.replace_children(Some(1), h.nodes.as_ref()));
        assert!(h.state.set_expanded(2, true, h.nodes.as_ref()));
        h.state.reload();
    });
    assert_eq!(shown(&view), 50 + 20 + 10);
    assert!(nodes.peeked.get() > 0);
}

/// A wheel step of `dy` over the tree.
fn wheel(view: &mut ViewTest<Host>, dy: f32) {
    let at = view.bounds("files").center();
    view.cx().simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        ..Default::default()
    });
    view.settle();
}

fn scrolled(view: &ViewTest<Host>) -> f64 {
    view.read(|h, _| h.state.list().scroll_top())
}

#[gpui::test]
fn an_inert_tree_takes_no_focus_keys_or_presses_but_scrolls(cx: &mut TestAppContext) {
    let state = TreeState::new(20.0);
    state.mark_expanded([1]);
    let mut view = open(cx, Listed::new(50, 3), state);
    choose(&mut view, |o| {
        o.on_click = true;
        o.on_space = true;
        o.inert = true;
    });
    assert!(view.exists("files-row-1") && view.exists(&format!("files-row-{CHILD}")));
    // A press on a row and on its triangle, and the keys.
    press_at(&mut view, "files-row-2", 1);
    triangle(&mut view, 1);
    view.press("down right enter space");
    assert_eq!(view.focused_control(), None, "never focused");
    assert_eq!(cursor(&view), None, "no row selected");
    assert!(heard(&view).is_empty() && opened(&view).is_empty());
    assert!(expanded(&view, 1) && !expanded(&view, 2));
    // The wheel scrolls it.
    wheel(&mut view, -100.0);
    assert_eq!(scrolled(&view), 100.0);
    // The same tree, live: a press selects and takes the focus.
    choose(&mut view, |o| o.inert = false);
    press_at(&mut view, "files-row-7", 1);
    assert_eq!(view.focused_control().as_deref(), Some("files"));
    assert_eq!(heard(&view), vec![(7, true)]);
}

#[gpui::test]
fn a_locked_tree_takes_no_input_at_all(cx: &mut TestAppContext) {
    let mut view = open(cx, Listed::new(50, 3), TreeState::new(20.0));
    choose(&mut view, |o| {
        o.on_click = true;
        o.locked = true;
    });
    press_at(&mut view, "files-row-2", 1);
    triangle(&mut view, 1);
    view.press("down enter");
    wheel(&mut view, -100.0);
    // A press on the scrollbar's track, below its thumb, pages a list down.
    let list = view.bounds("files");
    press_point(
        &mut view,
        gpui::point(list.right() - px(7.5), list.top() + px(150.0)),
        1,
    );
    assert_eq!(view.focused_control(), None);
    assert_eq!(cursor(&view), None);
    assert!(heard(&view).is_empty() && opened(&view).is_empty());
    assert_eq!(
        scrolled(&view),
        0.0,
        "neither the wheel nor the bar moved it"
    );
    choose(&mut view, |o| o.locked = false);
    press_point(
        &mut view,
        gpui::point(list.right() - px(7.5), list.top() + px(150.0)),
        1,
    );
    assert_eq!(
        scrolled(&view),
        175.0,
        "unlocked, the same press pages it down"
    );
    wheel(&mut view, -100.0);
    assert_eq!(scrolled(&view), 275.0, "and the wheel scrolls it");
}
