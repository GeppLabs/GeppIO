//! The rings of controls that have a look of their own, as they are painted.
use geppui::AutomationId;
use geppui::testing::ViewTest;
use gpui::{
    Bounds, Context, IntoElement, Pixels, Render, Role, ScaledPixels, StatefulInteractiveElement,
    TestAppContext, point,
};

use super::*;

const NAMES: [&str; 2] = ["row", "button"];

/// A row as wide as its list, which hides what goes over its edge, and a button below them.
struct List;

impl Render for List {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [row, button] = NAMES.map(|id| geppui::focus::handle(id, window, cx));
        let own = div()
            .automation_id(NAMES[1])
            .w(px(90.0))
            .h(px(30.0))
            .on_click(|_, _, _| {});
        let (own, ring) = as_button(own.child("Done"), &button, "Done".into(), window, cx);
        div()
            .size_full()
            .p(px(20.0))
            .child(
                div()
                    .automation_id("list")
                    .w(px(200.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .automation_id(NAMES[0])
                            .track_focus(&row)
                            .w_full()
                            .h(px(30.0))
                            .children(ring_inside(&row, px(0.0), window, cx))
                            .child("notes.txt"),
                    ),
            )
            .child(ring.around(own))
    }
}

/// Puts the focus on `id` as the keyboard does, or as the pointer does.
fn come_to(view: &mut ViewTest<List>, id: &'static str, by_key: bool) {
    view.update(|_, window, cx| {
        let focus = geppui::focus::handle(id, window, cx);
        window.focus(&focus, cx);
        cx.notify();
    });
    if by_key {
        view.press("f12");
    } else {
        view.hover("list");
    }
    assert_eq!(view.focused_control().as_deref(), Some(id));
}

/// What is seen in the colour of the ring in the last frame.
fn ring(view: &mut ViewTest<List>) -> Vec<Bounds<ScaledPixels>> {
    view.update(|_, window, cx| {
        let color = geppui::theme(cx).ring;
        let quads = window.painted_quads().into_iter();
        let quads = quads.filter(|own| own.border_color == color || own.background == color.into());
        let seen = quads.map(|own| own.content_mask.bounds.intersect(&own.bounds));
        seen.collect()
    })
}

/// A line of two pixels with nothing inside, right within the edge of `outer`: its four sides, which
/// the framework paints one by one.
fn line(view: &mut ViewTest<List>, outer: Bounds<Pixels>) -> [Bounds<ScaledPixels>; 4] {
    let scale = view.update(|_, window, _| window.scale_factor());
    let (outer, inner) = (outer.scale(scale), outer.dilate(px(-2.0)).scale(scale));
    [
        Bounds::from_corners(outer.origin, point(outer.right(), inner.top())),
        Bounds::from_corners(point(outer.left(), inner.bottom()), outer.bottom_right()),
        Bounds::from_corners(point(outer.left(), inner.top()), inner.bottom_left()),
        Bounds::from_corners(inner.top_right(), point(outer.right(), inner.bottom())),
    ]
}

#[gpui::test]
fn the_ring_of_a_row_is_whole_inside_the_edges_that_hide_what_is_outside(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (300.0, 200.0), |_, _| List);
    assert!(ring(&mut view).is_empty(), "nothing has the focus");
    come_to(&mut view, NAMES[0], true);
    let row = view.bounds(NAMES[0]);
    let whole = line(&mut view, row);
    assert_eq!(ring(&mut view), whole, "none of it is cut");
    come_to(&mut view, NAMES[0], false);
    assert!(ring(&mut view).is_empty(), "the pointer moved");
}

#[gpui::test]
fn a_button_with_a_look_of_its_own_is_one_and_has_its_ring_around_it(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (300.0, 200.0), |_, _| List);
    let shown = view.elements().into_iter().find(|own| own.id == NAMES[1]);
    let shown = shown.expect("the button is drawn");
    assert_eq!(
        (shown.role, shown.name.as_deref()),
        (Some(Role::Button), Some("Done"))
    );
    come_to(&mut view, NAMES[1], true);
    let around = view.bounds(NAMES[1]).dilate(px(2.0));
    let whole = line(&mut view, around);
    assert_eq!(ring(&mut view), whole);
}
