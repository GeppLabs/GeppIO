//! A host that styles each row as a whole and draws some rows its own way, has the cursor
//! pass over some rows, and gives some rows a height of their own.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    TestAppContext, Window, div, px,
};

use super::tests::CHILD;
use super::tests_host::Listed;
use super::{TreeHierarchy, TreeNodes, TreeRow, TreeState, tree};
use crate::AutomationId;
use crate::list::RowKey;
use crate::testing::ViewTest;

/// [`Listed`]'s nodes, each row wrapped whole in `files-whole-{key}` (20px tall, `pad`
/// before the indentation), but those in `own`, drawn as `files-own-{key}` of that height;
/// the rows of `full` across the whole row; the cursor skips the nodes in `skipped`.
struct Framed {
    nodes: Rc<Listed>,
    pad: f32,
    own: HashMap<RowKey, f32>,
    full: HashSet<RowKey>,
    skipped: HashSet<RowKey>,
}

impl TreeHierarchy for Framed {
    fn children(&self, parent: Option<RowKey>) -> usize {
        self.nodes.children(parent)
    }
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        self.nodes.child(parent, index)
    }
    fn has_children(&self, node: RowKey) -> bool {
        self.nodes.has_children(node)
    }
}

impl TreeNodes for Framed {
    fn name(&self, node: RowKey) -> SharedString {
        self.nodes.name(node)
    }
    fn render(&self, rows: &[TreeRow], window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        self.nodes.render(rows, window, cx)
    }
    fn wrap_row(
        &self,
        row: &TreeRow,
        element: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // CSS pixels, at the zoom of the moment.
        let m = crate::metrics(window, cx);
        if let Some(height) = self.own.get(&row.node) {
            return div()
                .automation_id(format!("files-own-{}", row.node))
                .w_full()
                .h(m.px(*height))
                .child("own")
                .into_any_element();
        }
        div()
            .automation_id(format!("files-whole-{}", row.node))
            .w_full()
            .h(m.px(20.0))
            .pl(m.px(self.pad))
            .child(element)
            .into_any_element()
    }
    fn skips(&self, node: RowKey) -> bool {
        self.skipped.contains(&node)
    }
    fn full_width(&self, node: RowKey) -> bool {
        self.full.contains(&node)
    }
}

/// The tree, and when `copy` is set a second, locked one beside it over the same rows.
struct Host {
    state: TreeState,
    nodes: Rc<Framed>,
    opened: Rc<RefCell<Vec<RowKey>>>,
    copy: Option<TreeState>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let opened = self.opened.clone();
        let files = tree("files", &self.state, self.nodes.clone())
            .on_activate(move |key, _, _, _| opened.borrow_mut().push(key));
        let copy = self.copy.as_ref().map(|state| {
            tree("copy", state, self.nodes.clone())
                .locked(true)
                .w(px(300.0))
                .h(px(200.0))
        });
        div()
            .p(px(10.0))
            .flex()
            .child(files.w(px(300.0)).h(px(200.0)))
            .children(copy)
    }
}

/// Fifty roots of three children, root 1 unfolded, in `state`.
fn open(
    cx: &mut TestAppContext,
    state: TreeState,
    framed: impl FnOnce(&mut Framed),
) -> ViewTest<Host> {
    let mut nodes = Framed {
        nodes: Listed::new(50, 3),
        pad: 0.0,
        own: HashMap::new(),
        full: HashSet::new(),
        skipped: HashSet::new(),
    };
    framed(&mut nodes);
    state.mark_expanded([1]);
    let nodes = Rc::new(nodes);
    ViewTest::open(cx, (700.0, 300.0), move |_, _| Host {
        state,
        nodes,
        opened: Rc::default(),
        copy: None,
    })
}

fn cursor(view: &ViewTest<Host>) -> Option<RowKey> {
    view.read(|h, _| h.state.list().cursor().map(|(key, _)| key))
}

#[gpui::test]
fn a_host_styles_each_row_as_a_whole(cx: &mut TestAppContext) {
    let mut view = open(cx, TreeState::new(20.0), |f| f.pad = 10.0);
    for (key, depth) in [(1, 0.0), (CHILD, 1.0), (2, 0.0)] {
        let row = view.bounds(&format!("files-row-{key}"));
        assert_eq!(
            view.bounds(&format!("files-whole-{key}")),
            row,
            "row {key} whole"
        );
        // The content comes after the host's room, the indentation and the triangle.
        let label = view.bounds(&format!("files-label-{key}"));
        assert_eq!(label.left() - row.left(), px(10.0 + 16.0 * depth + 16.0));
    }
    // The triangle moved with the room before it: a press there folds root 1 alone.
    let triangle = super::tests_host::triangle_bounds(&mut view, 1);
    let row = view.bounds("files-row-1");
    assert_eq!(triangle.left() - row.left(), px(10.0 + 2.0));
    view.cx()
        .simulate_click(triangle.center(), gpui::Modifiers::none());
    view.settle();
    assert!(!view.read(|h, _| h.state.is_expanded(1)));
    assert_eq!(cursor(&view), None);
}

#[gpui::test]
fn a_host_draws_a_row_its_own_way(cx: &mut TestAppContext) {
    let mut view = open(cx, TreeState::new(20.0), |f| {
        f.own.insert(CHILD, 20.0);
    });
    let own = format!("files-own-{CHILD}");
    assert_eq!(
        view.bounds(&own),
        view.bounds(&format!("files-row-{CHILD}"))
    );
    assert!(
        !view.exists(&format!("files-label-{CHILD}")),
        "in place of the tree's"
    );
    assert!(view.exists(&format!("files-label-{}", CHILD + 1)));
}

#[gpui::test]
fn the_cursor_passes_over_skipped_rows(cx: &mut TestAppContext) {
    let mut view = open(cx, TreeState::new(20.0), |f| {
        f.skipped.insert(CHILD);
    });
    view.click("files-row-1");
    view.press("down");
    assert_eq!(cursor(&view), Some(CHILD + 1), "Down passes over it");
    view.press("up");
    assert_eq!(cursor(&view), Some(1), "and Up");
    view.press("right");
    assert_eq!(
        cursor(&view),
        Some(CHILD + 1),
        "Right goes to the first child it reaches"
    );
    view.click(&format!("files-row-{CHILD}"));
    assert_eq!(
        cursor(&view),
        Some(CHILD + 1),
        "a press on it selects nothing"
    );
    view.press("enter");
    assert_eq!(view.read(|h, _| h.opened.borrow().clone()), vec![CHILD + 1]);
    // Every child skipped: Right stays, Down goes to the next root.
    let mut view = open(cx, TreeState::new(20.0), |f| {
        f.skipped.extend([CHILD, CHILD + 1, CHILD + 2]);
    });
    view.click("files-row-1");
    view.press("right");
    assert_eq!(cursor(&view), Some(1));
    view.press("down");
    assert_eq!(cursor(&view), Some(2));
}

#[gpui::test]
fn measured_rows_take_their_own_height(cx: &mut TestAppContext) {
    let mut view = open(cx, TreeState::measured(20.0), |f| {
        f.own.insert(CHILD + 1, 60.0);
    });
    let tall = view.bounds(&format!("files-row-{}", CHILD + 1));
    assert_eq!(tall.size.height, px(60.0));
    let next = view.bounds(&format!("files-row-{}", CHILD + 2));
    assert_eq!((next.top(), next.size.height), (tall.bottom(), px(20.0)));
    // Folded and unfolded again, root 1's rows keep their heights; the rows below follow.
    view.update(|h, _, cx| {
        h.state.set_expanded(1, false, h.nodes.as_ref());
        h.state.set_expanded(1, true, h.nodes.as_ref());
        cx.notify();
    });
    let root_2 = view.bounds("files-row-2");
    let first = view.bounds("files-row-1");
    assert_eq!(root_2.top() - first.top(), px(20.0 + 20.0 + 60.0 + 20.0));
}

#[gpui::test]
fn a_full_width_row_is_its_content_alone(cx: &mut TestAppContext) {
    let mut view = open(cx, TreeState::new(20.0), |f| {
        f.full.insert(CHILD + 1);
    });
    let (row, label) = (
        view.bounds(&format!("files-row-{}", CHILD + 1)),
        view.bounds(&format!("files-label-{}", CHILD + 1)),
    );
    assert_eq!(label.left(), row.left(), "no indentation and no triangle");
    let child = view.bounds(&format!("files-label-{CHILD}"));
    assert_eq!(
        child.left() - row.left(),
        px(16.0 + 16.0),
        "its siblings keep theirs"
    );
}

#[gpui::test]
fn type_ahead_passes_over_skipped_rows(cx: &mut TestAppContext) {
    let mut view = open(cx, TreeState::new(20.0), |f| {
        f.skipped.insert(CHILD);
    });
    view.click("files-row-1");
    // The children are named "item 0", "item 1" and "item 2"; the first is skipped.
    view.type_text("i");
    assert_eq!(cursor(&view), Some(CHILD + 1));
}

#[gpui::test]
fn a_second_tree_shares_the_rows_with_a_list_of_its_own(cx: &mut TestAppContext) {
    let mut view = open(cx, TreeState::new(20.0), |_| {});
    view.update(|h, _, cx| {
        h.copy = Some(h.state.sharing_rows());
        cx.notify();
    });
    let copy_row = |key: RowKey| format!("copy-row-{key}");
    assert!(view.exists(&copy_row(CHILD)), "root 1 unfolded in both");
    // A fold through the first tree shows in the second at once; its scroll and cursor are
    // its own.
    view.click("files-row-2");
    view.press("right");
    assert!(
        view.exists(&copy_row(CHILD + 1000)),
        "root 2 unfolded in both"
    );
    view.press("end");
    let (live, copy) = view.read(|h, _| {
        let copy = h.copy.as_ref().map(|state| state.list().clone());
        (
            h.state.list().scroll_top(),
            copy.map(|list| list.scroll_top()),
        )
    });
    assert!(live > 0.0);
    assert_eq!(copy, Some(0.0));
    assert_eq!(
        view.read(|h, _| h.copy.as_ref().and_then(|state| state.list().cursor())),
        None
    );
    // A fold that moves the live tree's cursor is told to the live tree alone: the cursor
    // goes from a child of root 2 to root 2.
    view.press("home down down down down");
    assert_eq!(cursor(&view), Some(2));
    view.press("right");
    assert_eq!(cursor(&view), Some(CHILD + 1000));
    view.update(|h, _, cx| {
        h.state.set_expanded(2, false, h.nodes.as_ref());
        cx.notify();
    });
    assert_eq!(cursor(&view), Some(2));
    assert!(!view.exists(&copy_row(CHILD + 1000)));
}

#[gpui::test]
fn measured_rows_at_a_fractional_zoom_keep_only_the_rows_of_their_own_height(
    cx: &mut TestAppContext,
) {
    let mut view = open(cx, TreeState::measured(20.0), |f| {
        f.own.insert(CHILD + 1, 60.0);
    });
    for zoom in [1.1, 1.25, 1.5] {
        view.update_appearance(|appearance| appearance.zoom = zoom);
        let kept = view.read(|h, _| match &h.state.list().0.borrow().heights {
            crate::list::heights::Heights::Sparse { rows, .. } => rows.len(),
            _ => usize::MAX,
        });
        assert_eq!(kept, 1, "at {zoom}, the row of 60px alone");
        let tall = view.bounds(&format!("files-row-{}", CHILD + 1)).size.height;
        assert!(
            (f32::from(tall) - 60.0 * zoom).abs() < 1.0,
            "{tall:?} at {zoom}"
        );
    }
}
