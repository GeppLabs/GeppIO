//! The primitives driven through the kit: pointer and keyboard by automation id.
use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{
    App, AppContext, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Stateful, Styled, TestAppContext, Window, div,
    prelude::FluentBuilder, px,
};

use super::ViewTest;
use crate::{
    AnchorHandle, Segment, TextField, anchor_probe, button, menu_item, popover, segmented, switch,
};

/// A host root: it holds the window's focus at first and moves it with Tab and Shift+Tab,
/// as hosts do.
fn host(focus: &FocusHandle) -> Stateful<Div> {
    div()
        .id("host")
        .track_focus(focus)
        .size_full()
        .p(px(20.0))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(12.0))
        .on_key_down(|e: &KeyDownEvent, window, cx| {
            if e.keystroke.key == "tab" {
                if e.keystroke.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            }
        })
}

fn root_focus(window: &mut Window, cx: &mut App) -> FocusHandle {
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    focus
}

struct Buttons {
    focus: FocusHandle,
    clicks: usize,
}

impl Render for Buttons {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        host(&self.focus).child(button("save").label("Save").on_click(cx.listener(
            |this, _, _, cx| {
                this.clicks += 1;
                cx.notify();
            },
        )))
    }
}

#[gpui::test]
fn a_button_runs_its_handler_on_click_and_on_enter_or_space(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |window, cx| Buttons {
        focus: root_focus(window, cx),
        clicks: 0,
    });
    view.click("save");
    assert_eq!(view.read(|v, _| v.clicks), 1);
    // From the host, Tab reaches the button; Enter and Space activate it.
    view.update(|v, window, cx| window.focus(&v.focus, cx));
    assert_eq!(view.focused_control(), None);
    view.press("tab");
    assert_eq!(view.focused_control().as_deref(), Some("save"));
    view.press("enter");
    view.press("space");
    assert_eq!(view.read(|v, _| v.clicks), 3);
}

struct Switches {
    focus: FocusHandle,
    on: bool,
}

impl Render for Switches {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        host(&self.focus).child(switch("sync", self.on).label("Sync").on_toggle(cx.listener(
            |this, on: &bool, _, cx| {
                this.on = *on;
                cx.notify();
            },
        )))
    }
}

#[gpui::test]
fn a_switch_toggles_by_pointer_and_by_space(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |window, cx| Switches {
        focus: root_focus(window, cx),
        on: false,
    });
    view.click("sync");
    assert!(view.read(|v, _| v.on));
    view.click("sync");
    assert!(!view.read(|v, _| v.on));
    // The click left the focus on the switch.
    view.press("space");
    assert!(view.read(|v, _| v.on));
}

struct Fields {
    focus: FocusHandle,
    field: Entity<TextField>,
}

impl Render for Fields {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        host(&self.focus).child(div().w(px(200.0)).child(self.field.clone()))
    }
}

#[gpui::test]
fn a_text_field_takes_typed_text_and_replaces_a_selection(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |window, cx| Fields {
        focus: root_focus(window, cx),
        field: cx.new(|cx| TextField::new("name", cx)),
    });
    let text = |view: &ViewTest<Fields>| view.read(|v, cx| v.field.read(cx).text().to_owned());
    view.click("name");
    view.type_text("abc");
    assert_eq!(text(&view), "abc");
    view.press("ctrl-a");
    view.type_text("xy");
    assert_eq!(text(&view), "xy");
    // The replacement is one undo step, the typing run after it another.
    view.press("ctrl-z");
    assert_eq!(text(&view), "x");
    view.press("ctrl-z");
    assert_eq!(text(&view), "abc");
}

struct Menu {
    focus: FocusHandle,
    anchor: AnchorHandle,
    open: bool,
    chosen: Option<&'static str>,
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            menu_item(id, label).on_click(cx.listener(move |this: &mut Self, _, _, cx| {
                this.chosen = Some(id);
                this.open = false;
                cx.notify();
            }))
        };
        let items = [
            item("menu-first", "First", cx),
            item("menu-second", "Second", cx),
            item("menu-third", "Third", cx),
        ];
        host(&self.focus)
            .child(
                div().relative().child(anchor_probe(&self.anchor)).child(
                    button("menu-open")
                        .label("Open")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open = !this.open;
                            cx.notify();
                        })),
                ),
            )
            .when(self.open, |el| {
                el.child(
                    popover("menu", &self.anchor)
                        .width(160.0)
                        .menu(vec![
                            "menu-first".into(),
                            "menu-second".into(),
                            "menu-third".into(),
                        ])
                        .children(items),
                )
            })
    }
}

#[gpui::test]
fn a_menu_opens_moves_with_the_arrows_and_activates_with_enter(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (480.0, 360.0), |window, cx| Menu {
        focus: root_focus(window, cx),
        anchor: AnchorHandle::default(),
        open: false,
        chosen: None,
    });
    assert!(!view.exists("menu"));
    view.click("menu-open");
    assert!(view.exists("menu") && view.exists("menu-third"));
    // The menu focuses its first item; the arrows move through the items and wrap.
    assert_eq!(view.focused_control().as_deref(), Some("menu-first"));
    view.press("down");
    assert_eq!(view.focused_control().as_deref(), Some("menu-second"));
    view.press("up up");
    assert_eq!(view.focused_control().as_deref(), Some("menu-third"));
    view.press("down down");
    view.press("enter");
    assert_eq!(view.read(|v, _| v.chosen), Some("menu-second"));
    assert!(!view.exists("menu"));
}

struct Segments {
    focus: FocusHandle,
    selected: usize,
}

impl Render for Segments {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        host(&self.focus).child(
            segmented(
                "layout",
                vec![
                    Segment::new("layout-list", "List"),
                    Segment::new("layout-grid", "Grid"),
                    Segment::new("layout-board", "Board"),
                ],
            )
            .label("Layout")
            .selected(Some(self.selected))
            .pressed(Some(self.selected))
            .on_select(move |index, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.selected = index;
                    cx.notify();
                });
            }),
        )
    }
}

#[gpui::test]
fn a_segmented_control_selects_by_click_and_by_arrows_then_enter(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (480.0, 200.0), |window, cx| Segments {
        focus: root_focus(window, cx),
        selected: 0,
    });
    assert!(view.exists("layout"));
    view.click("layout-grid");
    assert_eq!(view.read(|v, _| v.selected), 1);
    // The arrows move the focus between segments (wrapping); Enter or Space selects.
    view.press("right");
    assert_eq!(view.focused_control().as_deref(), Some("layout-board"));
    view.press("enter");
    assert_eq!(view.read(|v, _| v.selected), 2);
    view.press("right");
    assert_eq!(view.focused_control().as_deref(), Some("layout-list"));
    view.press("space");
    assert_eq!(view.read(|v, _| v.selected), 0);
}

#[gpui::test]
fn a_missing_id_fails_with_the_ids_on_screen(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |window, cx| Buttons {
        focus: root_focus(window, cx),
        clicks: 0,
    });
    assert!(view.ids().contains(&"save"));
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        view.bounds("absent");
    }));
    let message = failure
        .err()
        .and_then(|payload| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    assert!(message.contains("`absent`"), "{message}");
    assert!(message.contains("save"), "{message}");
}

/// What a target does once the pointer has moved over the window.
#[derive(Clone, Copy, PartialEq)]
enum Dodge {
    /// It stays where it is.
    Stays,
    /// It moves aside.
    Moves,
    /// It goes from the window.
    Goes,
    /// It stays, in a box that gives it no room.
    TakesNoRoom,
}

/// A button that does what `dodge` says once the pointer moves over the window, and counts
/// its clicks.
struct Dodging {
    dodge: Dodge,
    pointed: bool,
    clicks: usize,
}

impl Dodging {
    fn open(cx: &mut TestAppContext, dodge: Dodge) -> ViewTest<Self> {
        ViewTest::open(cx, (320.0, 200.0), move |_, _| Self {
            dodge,
            pointed: false,
            clicks: 0,
        })
    }
}

impl Render for Dodging {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dodged = self.pointed.then_some(self.dodge);
        let target = button("save")
            .label("Save")
            .on_click(cx.listener(|this, _, _, cx| {
                this.clicks += 1;
                cx.notify();
            }));
        div()
            .id("host")
            .size_full()
            .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _, cx| {
                if !this.pointed {
                    this.pointed = true;
                    cx.notify();
                }
            }))
            .when(dodged != Some(Dodge::Goes), |host| {
                host.child(
                    div()
                        .ml(px(if dodged == Some(Dodge::Moves) {
                            200.0
                        } else {
                            20.0
                        }))
                        .when(self.dodge == Dodge::TakesNoRoom, |b| {
                            b.w(px(0.0)).overflow_hidden()
                        })
                        .child(target),
                )
            })
    }
}

/// The message of the press `act` makes on `view`, which must fail, and the view's clicks
/// after it.
fn failed_press(
    view: &mut ViewTest<Dodging>,
    act: impl FnOnce(&mut ViewTest<Dodging>),
) -> (String, usize) {
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(view)));
    let message = failure
        .err()
        .and_then(|payload| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default();
    (message, view.read(|v, _| v.clicks))
}

const MISSED: &str = "`save` is not under the pointer for the press";

#[gpui::test]
fn a_click_whose_target_moves_aside_fails_naming_it_and_clicks_nothing(cx: &mut TestAppContext) {
    // The same target, when it stays, counts the click.
    let mut stays = Dodging::open(cx, Dodge::Stays);
    stays.click("save");
    assert_eq!(stays.read(|v, _| v.clicks), 1);
    let mut moves = Dodging::open(cx, Dodge::Moves);
    let (message, clicks) = failed_press(&mut moves, |v| v.click("save"));
    assert!(message.contains(MISSED), "{message}");
    assert!(message.contains("it is at"), "{message}");
    assert_eq!(clicks, 0);
}

#[gpui::test]
fn a_drag_whose_target_moves_aside_fails_naming_it(cx: &mut TestAppContext) {
    let mut moves = Dodging::open(cx, Dodge::Moves);
    let (message, clicks) = failed_press(&mut moves, |v| v.drag("save", &[(4.0, 0.0)]));
    assert!(message.contains(MISSED), "{message}");
    assert_eq!(clicks, 0);
}

#[gpui::test]
fn a_click_whose_target_goes_fails_naming_it(cx: &mut TestAppContext) {
    let mut goes = Dodging::open(cx, Dodge::Goes);
    let (message, clicks) = failed_press(&mut goes, |v| v.click("save"));
    assert!(message.contains(MISSED), "{message}");
    assert!(message.contains("it is no longer on screen"), "{message}");
    assert_eq!(clicks, 0);
}

#[gpui::test]
fn a_click_on_a_target_that_takes_no_room_fails_naming_it(cx: &mut TestAppContext) {
    let mut roomless = Dodging::open(cx, Dodge::TakesNoRoom);
    assert_eq!(roomless.bounds("save").size.width, px(0.0));
    let (message, clicks) = failed_press(&mut roomless, |v| v.click("save"));
    assert!(message.contains(MISSED), "{message}");
    assert_eq!(clicks, 0);
}

#[gpui::test]
fn advancing_moves_timers_and_the_motion_clock_together(cx: &mut TestAppContext) {
    let mut view = ViewTest::open(cx, (320.0, 200.0), |window, cx| Buttons {
        focus: root_focus(window, cx),
        clicks: 0,
    });
    let fired = Rc::new(Cell::new(false));
    let flag = fired.clone();
    view.update(|_, _, cx| {
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            flag.set(true);
        })
        .detach();
    });
    view.advance(Duration::from_millis(299));
    assert!(!fired.get());
    assert_eq!(view.read(|_, cx| crate::now(cx)), 299.0);
    view.advance(Duration::from_millis(1));
    assert!(fired.get());
    assert_eq!(view.read(|_, cx| crate::now(cx)), 300.0);
}

#[gpui::test]
fn a_window_is_active_from_activate_until_deactivate_or_another_is(cx: &mut TestAppContext) {
    let buttons = |window: &mut Window, cx: &mut Context<Buttons>| Buttons {
        focus: root_focus(window, cx),
        clicks: 0,
    };
    let active = |view: &mut ViewTest<Buttons>| view.cx().update(|w, _| w.is_window_active());
    let mut first = ViewTest::open(cx, (320.0, 200.0), buttons);
    assert!(!active(&mut first), "a window opens not active");
    let mut second = ViewTest::open(cx, (320.0, 200.0), buttons);
    assert!(
        !active(&mut first) && !active(&mut second),
        "opening another window activates neither"
    );
    first.activate();
    assert!(active(&mut first) && !active(&mut second));
    second.activate();
    assert!(!active(&mut first) && active(&mut second));
    // Deactivating a window that is not the active one changes nothing.
    first.deactivate();
    assert!(active(&mut second));
    second.deactivate();
    assert!(!active(&mut first) && !active(&mut second));
}

/// Primitives drawn before any setup: no appearance and no labels installed.
struct Bare {
    field: Entity<TextField>,
    editor: Entity<crate::CodeEditor>,
}

impl Render for Bare {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(button("plain").label("Plain"))
            .child(switch("toggle", true).label("Toggle"))
            .child(crate::checkbox("check", true))
            .child(segmented(
                "modes",
                vec![Segment::new("mode-a", "A"), Segment::new("mode-b", "B")],
            ))
            .child(div().w(px(200.0)).child(self.field.clone()))
            .child(div().w(px(400.0)).h(px(200.0)).child(self.editor.clone()))
            .child(crate::toast("note", "Saved", 0.0))
            .child(crate::dialog("about", "About"))
    }
}

#[gpui::test]
fn primitives_draw_with_their_defaults_before_any_setup(cx: &mut TestAppContext) {
    let window = cx.open_window(gpui::size(px(800.0), px(600.0)), |_, cx| Bare {
        field: cx.new(|cx| TextField::new("name", cx)),
        editor: cx.new(|cx| crate::CodeEditor::new("notes", cx)),
    });
    let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
    cx.simulate_scale_factor_change(1.0);
    cx.run_until_parked();
    for _ in 0..4 {
        if cx.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            break;
        }
        cx.run_until_parked();
    }
    let (installed, shown) = cx.update(|window, cx| {
        let installed = cx.has_global::<crate::Appearance>() || cx.has_global::<crate::Labels>();
        (installed, crate::automation::elements(window))
    });
    assert!(!installed, "nothing was set up");
    let name = |id: &str| {
        shown
            .iter()
            .find(|element| element.id.as_ref() == id)
            .and_then(|element| element.name.clone())
    };
    // The dialog's close button takes the English default label.
    assert_eq!(name("about-close").as_deref(), Some("Close"));
    for id in [
        "plain", "toggle", "check", "mode-a", "name", "notes", "about",
    ] {
        assert!(shown.iter().any(|e| e.id.as_ref() == id), "{id} is drawn");
    }
}
