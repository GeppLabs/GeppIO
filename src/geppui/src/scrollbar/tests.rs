//! The bar's arithmetic, and a scroll area's bar driven by the pointer and the keyboard.
use gpui::{
    Context, FocusHandle, IntoElement, Modifiers, MouseButton, ParentElement, Pixels, Point,
    Render, Role, ScrollHandle, Styled, TestAppContext, Window, div, point, px,
};

use super::{BarLayout, Press, drag_offset, grab_at, press_at, thumb_geometry};
use crate::scroll_area;
use crate::testing::ViewTest;

#[test]
fn thumb_tracks_offset_and_respects_minimum() {
    assert_eq!(thumb_geometry(100.0, 100.0, 100.0, 0.0, 28.0), None);
    assert_eq!(
        thumb_geometry(100.0, 100.0, 400.0, 0.0, 28.0),
        Some((0.0, 28.0))
    );
    assert_eq!(
        thumb_geometry(100.0, 100.0, 400.0, 300.0, 28.0).map(|t| t.0),
        Some(72.0)
    );
    assert_eq!(
        thumb_geometry(100.0, 100.0, 200.0, 0.0, 28.0).map(|t| t.1),
        Some(50.0)
    );
}

#[test]
fn a_press_finds_its_part_of_the_bar() {
    // 218px bar with 9px arrows over 200px of 800px content, scrolled to the middle.
    let bar = BarLayout::new(218.0, 9.0, 200.0, 800.0, 300.0, 28.0);
    let (start, length) = bar.thumb.expect("the content overflows");
    assert_eq!((start, length), (9.0 + 75.0, 50.0));
    assert_eq!(press_at(&bar, 4.0), Some(Press::StepBack));
    assert_eq!(press_at(&bar, 214.0), Some(Press::StepForward));
    assert_eq!(press_at(&bar, 20.0), Some(Press::PageBack));
    assert_eq!(press_at(&bar, 200.0), Some(Press::PageForward));
    assert_eq!(press_at(&bar, start + 10.0), Some(Press::Thumb(10.0)));
    assert_eq!(press_at(&bar, -1.0), None);
    let fits = BarLayout::new(218.0, 9.0, 200.0, 200.0, 0.0, 28.0);
    assert_eq!(
        press_at(&fits, 100.0),
        None,
        "nothing to scroll, nothing to press"
    );
}

#[test]
fn a_drag_keeps_the_grabbed_point_under_the_pointer() {
    // Track 9..209 (200px), thumb 50px, 600px to scroll: 150px of room.
    let to = |at| drag_offset(at, 10.0, 9.0, 200.0, 50.0, 600.0);
    assert_eq!(to(19.0), 0.0);
    assert_eq!(to(94.0), 300.0);
    assert_eq!(to(169.0), 600.0);
    assert_eq!(to(500.0), 600.0, "clamped at the end");
    assert_eq!(to(-50.0), 0.0, "clamped at the start");
    assert_eq!(grab_at(30.0, 20.0, 50.0), Some(10.0));
    assert_eq!(grab_at(80.0, 20.0, 50.0), None);
}

/// A 200px-tall keyboard scroll area over 1000px of content.
struct Tall {
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl Render for Tall {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div().w(px(200.0)).h(px(200.0)).child(
                scroll_area("tall", &self.scroll)
                    .keyboard(&self.focus, Role::ScrollView, "Tall")
                    .child(div().h(px(1000.0)).w_full()),
            ),
        )
    }
}

fn open(cx: &mut TestAppContext) -> ViewTest<Tall> {
    ViewTest::open(cx, (300.0, 300.0), |_, cx| Tall {
        scroll: ScrollHandle::new(),
        focus: cx.focus_handle(),
    })
}

fn scrolled(view: &ViewTest<Tall>) -> f32 {
    -f32::from(view.read(|v, _| v.scroll.offset().y))
}

/// A point on the bar `along` pixels from its top: the bar is the scroll area's right
/// 15px, found from the area's bounds.
fn on_bar(view: &mut ViewTest<Tall>, along: f32) -> Point<Pixels> {
    let area = view.bounds("tall");
    point(area.right() - px(7.5), area.top() + px(along))
}

fn press(view: &mut ViewTest<Tall>, at: Point<Pixels>) {
    let cx = view.cx();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    view.settle();
}

#[gpui::test]
fn the_thumb_drags_also_beyond_the_window(cx: &mut TestAppContext) {
    let mut view = open(cx);
    // 200px viewport over 1000px: a 36.4px thumb on a 182px track below the 9px arrow.
    let grab = on_bar(&mut view, 9.0 + 10.0);
    let cx = view.cx();
    cx.simulate_mouse_move(grab, None, Modifiers::none());
    cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::none());
    let half = point(grab.x, grab.y + px((182.0 - 36.4) / 2.0));
    cx.simulate_mouse_move(half, Some(MouseButton::Left), Modifiers::none());
    view.settle();
    assert!((scrolled(&view) - 400.0).abs() < 1.0, "{}", scrolled(&view));
    // Far below and outside the window: the drag goes on, clamped at the end.
    let outside = point(px(900.0), px(900.0));
    let cx = view.cx();
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    view.settle();
    assert_eq!(scrolled(&view), 800.0);
}

#[gpui::test]
fn the_track_pages_and_the_arrows_step(cx: &mut TestAppContext) {
    let mut view = open(cx);
    let below_thumb = on_bar(&mut view, 150.0);
    press(&mut view, below_thumb);
    assert_eq!(scrolled(&view), 175.0, "seven eighths of the viewport");
    let down = on_bar(&mut view, 195.0);
    press(&mut view, down);
    assert_eq!(scrolled(&view), 215.0, "one 40px step");
    let up = on_bar(&mut view, 4.0);
    press(&mut view, up);
    assert_eq!(scrolled(&view), 175.0);
    let above_thumb = on_bar(&mut view, 20.0);
    press(&mut view, above_thumb);
    assert_eq!(scrolled(&view), 0.0);
}

#[gpui::test]
fn the_keyboard_scrolls_through_the_scroll_areas_actions(cx: &mut TestAppContext) {
    let mut view = open(cx);
    view.update(|v, window, cx| window.focus(&v.focus, cx));
    view.press("down");
    assert_eq!(scrolled(&view), 40.0);
    view.press("pagedown");
    assert_eq!(scrolled(&view), 215.0);
    view.press("end");
    assert_eq!(scrolled(&view), 800.0);
    view.press("home");
    assert_eq!(scrolled(&view), 0.0);
    let area = view
        .elements()
        .into_iter()
        .find(|e| e.id == "tall")
        .expect("the scroll area is on screen");
    assert_eq!(
        (area.role, area.name.as_deref()),
        (Some(Role::ScrollView), Some("Tall"))
    );
}
