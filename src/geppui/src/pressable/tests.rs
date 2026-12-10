//! Pressable elements by pointer, keyboard and focus, and as assistive technology sees them.
use std::{cell::Cell, rc::Rc};

use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Role, Styled, TestAppContext, Window, div, px,
};

use super::{ClickHandler, PressState, pressable};
use crate::keymap::controls::pressable::CONTEXT;
use crate::testing::ViewTest;
use crate::{Keymap, TextField};

/// A host holding the focus at first, moving it with Tab, with one pressable `go` (a toggle
/// when `toggle` is set) and, inside a second pressable `row`, a text field.
struct Host {
    focus: FocusHandle,
    clicks: Rc<Cell<usize>>,
    disabled: bool,
    field: Entity<TextField>,
    seen: Rc<Cell<PressState>>,
}

impl Host {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            focus,
            clicks: Rc::default(),
            disabled: false,
            field: cx.new(|cx| TextField::new("row-field", cx)),
            seen: Rc::default(),
        }
    }

    fn counter(&self) -> Option<ClickHandler> {
        let clicks = self.clicks.clone();
        Some(Rc::new(move |_, _, _| clicks.set(clicks.get() + 1)))
    }
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (go, state) = pressable("go")
            .name("Go")
            .toggled(Some(true))
            .disabled(self.disabled)
            .track_hover()
            .click_handler(self.counter())
            .build(window, cx);
        self.seen.set(state);
        let (row, _) = pressable("row")
            .role(Role::Row)
            .name("Row")
            .click_handler(self.counter())
            .build(window, cx);
        div()
            .id("host")
            .track_focus(&self.focus)
            .size_full()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .on_key_down(|e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "tab" {
                    window.focus_next(cx);
                }
            })
            .child(go.w(px(80.0)).h(px(24.0)).child("Go"))
            .child(row.w(px(200.0)).child(self.field.clone()))
            .child({
                let clicks = self.clicks.clone();
                pressable("plain")
                    .name("Plain")
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 10))
                    .w(px(60.0))
                    .h(px(20.0))
                    .child("Plain")
            })
    }
}

fn clicks(view: &ViewTest<Host>) -> usize {
    view.read(|host, _| host.clicks.get())
}

#[gpui::test]
fn a_click_and_the_keymaps_activate_run_the_handler(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), Host::new);
    view.click("go");
    assert_eq!(clicks(&view), 1);
    view.update(|host, window, cx| window.focus(&host.focus, cx));
    view.press("tab");
    assert_eq!(view.focused_control().as_deref(), Some("go"));
    view.press("enter");
    view.press("space");
    assert_eq!(clicks(&view), 3, "Enter and Space each activate once");
    view.press("shift-enter ctrl-space");
    assert_eq!(clicks(&view), 3, "modified keys are left to others");
}

#[gpui::test]
fn the_keys_are_the_keymaps_only(cx: &mut TestAppContext) {
    let mut keymap = Keymap::defaults();
    assert_eq!(keymap.unbind("enter", Some(CONTEXT)), 1);
    let mut view = ViewTest::open_with_keymap(cx, &keymap, (320.0, 200.0), Host::new);
    view.press("tab");
    assert_eq!(view.focused_control().as_deref(), Some("go"));
    view.press("enter");
    assert_eq!(
        clicks(&view),
        0,
        "the framework's own Enter click is ignored"
    );
    view.press("space");
    assert_eq!(clicks(&view), 1);
}

#[gpui::test]
fn a_disabled_pressable_takes_no_focus_and_no_click(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), Host::new);
    view.update(|host, _, cx| {
        host.disabled = true;
        cx.notify();
    });
    view.click("go");
    assert_eq!(clicks(&view), 0);
    view.press("tab");
    assert_eq!(
        view.focused_control().as_deref(),
        Some("row"),
        "Tab passes over the disabled element"
    );
    let shown = view.elements();
    let go = shown
        .iter()
        .find(|e| e.id == "go")
        .expect("go is on screen");
    assert_eq!(go.role, Some(Role::Button));
    assert_eq!(go.name.as_deref(), Some("Go"));
    assert_eq!(go.states, vec!["on", "disabled"]);
}

#[gpui::test]
fn keys_inside_a_pressable_reach_the_focused_control(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), Host::new);
    view.update(|host, window, cx| {
        let focus = host.field.focus_handle(cx);
        window.focus(&focus, cx);
    });
    view.type_text("a b");
    assert_eq!(
        view.read(|host, cx| host.field.read(cx).text().to_owned()),
        "a b"
    );
    view.press("enter");
    assert_eq!(
        clicks(&view),
        0,
        "Space and Enter in the field do not activate the row"
    );
    let row = view
        .elements()
        .into_iter()
        .find(|e| e.id == "row")
        .expect("row is on screen");
    assert_eq!(
        (row.role, row.name.as_deref()),
        (Some(Role::Row), Some("Row"))
    );
}

#[gpui::test]
fn a_tracked_hover_reports_its_state_and_quiets_after_a_press(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), Host::new);
    let seen = view.read(|host, _| host.seen.clone());
    assert!(!seen.get().hovered);
    view.hover("go");
    assert!(seen.get().hovered);
    assert_eq!(seen.get().progress, 1.0, "reduced motion: no easing");
    view.click("go");
    assert!(
        seen.get().pressed,
        "a press quiets the tooltip until the pointer leaves"
    );
    view.hover("row");
    assert!(!seen.get().hovered && !seen.get().pressed);
}

#[gpui::test]
fn the_element_form_is_styled_and_activated_as_built(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), Host::new);
    assert_eq!(view.bounds("plain").size.width, px(60.0));
    view.click("plain");
    assert_eq!(clicks(&view), 10);
    view.update(|_, window, cx| {
        let plain = crate::focus::handle("plain", window, cx);
        window.focus(&plain, cx);
    });
    view.press("enter");
    assert_eq!(clicks(&view), 20);
    let plain = view
        .elements()
        .into_iter()
        .find(|e| e.id == "plain")
        .expect("plain is on screen");
    assert_eq!(
        (plain.role, plain.name.as_deref()),
        (Some(Role::Button), Some("Plain"))
    );
}

#[gpui::test]
fn holding_enter_or_space_activates_once(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), Host::new);
    view.press("tab");
    assert_eq!(view.focused_control().as_deref(), Some("go"));
    view.press_held("enter", 5);
    assert_eq!(clicks(&view), 1, "one press of Enter, one activation");
    view.press_held("space", 5);
    assert_eq!(clicks(&view), 2, "one press of Space, one activation");
    view.press("enter");
    assert_eq!(clicks(&view), 3, "a new press acts again");
}

/// A "delete" button whose activation moves the focus to a "confirm" button, as a
/// confirmation does.
struct Confirm {
    deleted: usize,
    confirmed: usize,
}

impl Render for Confirm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .gap(px(12.0))
            .child(
                pressable("delete")
                    .name("Delete")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.deleted += 1;
                        let confirm = crate::focus::handle("confirm", window, cx);
                        window.focus(&confirm, cx);
                        cx.notify();
                    }))
                    .w(px(80.0))
                    .h(px(24.0)),
            )
            .child(
                pressable("confirm")
                    .name("Confirm")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirmed += 1;
                        cx.notify();
                    }))
                    .w(px(80.0))
                    .h(px(24.0)),
            )
    }
}

#[gpui::test]
fn a_held_key_does_not_activate_the_element_its_press_focused(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |_, _| Confirm {
        deleted: 0,
        confirmed: 0,
    });
    view.update(|_, window, cx| {
        let delete = crate::focus::handle("delete", window, cx);
        window.focus(&delete, cx);
    });
    view.press_held("enter", 4);
    assert_eq!(view.focused_control().as_deref(), Some("confirm"));
    assert_eq!(
        view.read(|v, _| (v.deleted, v.confirmed)),
        (1, 0),
        "the held Enter's repeats do not confirm"
    );
    view.press_held("space", 4);
    assert_eq!(view.read(|v, _| (v.deleted, v.confirmed)), (1, 1));
}

/// One element with a tooltip whose hover is still ([`crate::button::Titled::still`]).
struct Still;

impl Render for Still {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p(px(10.0)).child(
            crate::button::titled(
                crate::AutomationId::automation_id(div(), "still")
                    .w(px(60.0))
                    .h(px(20.0)),
                "still",
                Some("A tooltip".into()),
            )
            .still(),
        )
    }
}

#[gpui::test]
fn a_still_hover_asks_for_no_frame_as_the_pointer_comes(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (200.0, 100.0), |_, _| Still);
    view.update_appearance(|appearance| appearance.reduced_motion = false);
    view.update(|_, _, cx| crate::button::probe_hover("still", cx));
    view.hover("still");
    let now = view.read(|_, cx| crate::appearance(cx).clock.now());
    let probed = view.read(|_, cx| crate::button::probed_hover("still", now, cx));
    assert_eq!(probed, Some((1.0, false)), "hovered at once, nothing eases");
    let frames = view
        .cx()
        .update(|window, cx| window.simulate_next_frame(cx));
    assert_eq!(frames, 0, "no frame asked for while the pointer rests");
}
