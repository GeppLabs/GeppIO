//! A plugin asks for a widget of its own to come into view, as the answer to a press in another one.

use geppio_app_core::toasts::TOAST_MS;
use geppio_core::layout::Region;
use geppui::Rect;
use gpui::{ScrollDelta, ScrollEvent, size};

use super::*;
use crate::bars::RailDrag;
use crate::i18n::Msg;

/// The widget that is asked for, of the plugin of [`WIDGET`].
const OTHER: &str = "two";

/// A plugin that draws in what comes into view, and answers each press in [`WIDGET`] with
/// [`OTHER`], where the keyboard goes.
fn brings_the_other() -> Script {
    let own = drawn();
    answering(move |event, guest| match &event.what {
        UiHappened::Visible { shown: true } => {
            guest.request(render(event.surface.as_str(), &own));
        }
        UiHappened::Activate { .. } => {
            let to = surface(OTHER);
            guest.request(MethodCall::UiShow {
                surface: to.clone(),
            });
            guest.request(MethodCall::UiFocus {
                surface: to,
                target: node("send"),
            });
        }
        _ => {}
    })()
}

impl Desk {
    /// A window whose layout has each widget of `places` in its region, and the plugin that answers.
    fn answers_with(cx: &mut TestAppContext, places: &[(&str, &str)]) -> Desk {
        let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, brings_the_other));
        // The Bottom is lower than the widgets of the other tests.
        desk.updates(|manifest| {
            let least = json!({"width": 200, "height": 110});
            for widget in manifest["contributes"]["widgets"]
                .as_array_mut()
                .expect("a list")
            {
                widget["sizes"] = json!({"min": least, "default": least});
                widget["regions"] = json!(["main", "sidebar", "bottom"]);
            }
        });
        desk.app.click("edit-layout");
        for (widget, area) in places {
            desk.puts(widget, area);
        }
        desk.app.click("edit-conclude");
        desk.follow();
        desk
    }

    /// Whether the regions beside Main are open, as the window has them and as the layout keeps it.
    fn open(&self) -> [bool; 2] {
        self.app.read(|wb, _| {
            let kept = wb.session.draft().organization.chrome;
            let open = [
                !wb.regions.sidebar_hidden(),
                wb.regions.shown_bottom() > 0.0,
            ];
            assert_eq!(open, [kept.sidebar.visible, kept.bottom.visible]);
            open
        })
    }

    /// Closes the regions beside Main that are open.
    fn closes(&mut self) {
        let [sidebar, bottom] = self.open();
        self.app.update(|wb, _, cx| {
            if sidebar {
                wb.toggle_sidebar(cx);
            }
            if bottom {
                wb.toggle_bottom(cx);
            }
        });
        self.follow();
        assert_eq!(self.open(), [false, false]);
    }

    /// The place of `widget` in what its region scrolls, the same in the window, and what shows of
    /// that region.
    fn places_of(&self, widget: &str) -> [Rect; 3] {
        let type_id = type_of(widget);
        self.app.read(|wb, _| {
            let draft = wb.session.draft();
            let (_, frames, _) = wb.scene();
            let own = frames
                .iter()
                .find(|own| draft.type_of(&own.id) == Some(&*type_id));
            let own = own.unwrap_or_else(|| panic!("{widget} has no place"));
            [own.rect, wb.window_rect(own), wb.ports.port(own.region)]
        })
    }

    /// Whether the frame of `widget` is whole in its region, from side to side and from top to
    /// bottom.
    fn whole(&self, widget: &str) -> [bool; 2] {
        let [_, at, port] = self.places_of(widget);
        [
            at.x >= port.x - 0.5 && at.right() <= port.right() + 0.5,
            at.y >= port.y - 0.5 && at.bottom() <= port.bottom() + 0.5,
        ]
    }

    /// How far `region` is scrolled.
    fn scrolled(&self, region: Region) -> (f32, f32) {
        self.app.read(|wb, _| wb.scroll(region))
    }

    /// The person turns the wheel over [`WIDGET`].
    fn turns_the_wheel(&mut self) {
        let position = self.frame().center();
        self.app.cx().simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-1.0))),
            ..Default::default()
        });
        self.app.settle();
    }

    /// Time passes in the window.
    fn waits(&mut self, ms: f64) {
        self.app.advance(Duration::from_millis(ms as u64));
    }

    /// What the toast says.
    fn toast(&self) -> Option<String> {
        self.app.read(|wb, cx| {
            let text = wb.toasts.text(geppui::now(cx), false);
            text.map(|text| i18n::text(text).to_string())
        })
    }

    /// The window is told that the plugin asks for `widget`, for its answer to the last thing that
    /// the person did but for `since` more, within `left_ms`.
    fn asked_for(&mut self, widget: &str, since: u64, left_ms: u64) {
        let (installation, surface) = at(widget);
        self.app.update(|wb, window, cx| {
            let show = InterfaceChange::Show {
                installation,
                surface,
                act: acts::last(cx) - since,
                left_ms,
            };
            let report = Report {
                interface: vec![show],
                ..Report::default()
            };
            let areas = wb.plugins.areas.clone().expect("it shows plugins");
            areas.update(cx, |areas, cx| areas.follow(report, window, cx));
        });
        self.follow();
    }
}

/// The toast that says that `widget` has no place.
fn no_place(desk: &Desk) -> Option<String> {
    let called = desk.app.read(|wb, _| {
        let own = wb.surfaces.of_type(&type_of(OTHER)).expect("it is listed");
        own.called()
    });
    let says = i18n::Text::new(Msg::WidgetsNoPlace).arg(called);
    Some(i18n::text(&says).to_string())
}

/// Each region beside Main opens, stays open and is saved so, as by its own button; the keyboard
/// goes there with what the plugin drew.
#[gpui::test]
fn a_closed_region_opens_for_the_widget_that_is_asked_for(cx: &mut TestAppContext) {
    for (area, open) in [("sidebar", [true, false]), ("bottom", [false, true])] {
        let mut desk = Desk::answers_with(cx, &[(WIDGET, "main"), (OTHER, area)]);
        desk.closes();
        assert_eq!(desk.told_of(OTHER), Placement::Hidden, "{area}");
        desk.click("send");
        assert_eq!(desk.open(), open, "{area}");
        assert_eq!(desk.told_of(OTHER), Placement::Shown, "{area}");
        assert!(desk.is_in(OTHER), "{area}");
        assert_ne!(desk.toast(), no_place(&desk), "{area}");
        // It is there: another press closes nothing.
        desk.click("send");
        assert_eq!(desk.open(), open, "{area}");
    }
}

/// A Sidebar that only floats over Main is docked: it would go with the pointer.
#[gpui::test]
fn a_sidebar_that_floats_is_docked_for_it(cx: &mut TestAppContext) {
    let mut desk = Desk::answers_with(cx, &[(WIDGET, "main"), (OTHER, "sidebar")]);
    desk.closes();
    desk.app.update(|wb, _, cx| {
        wb.regions.floating = true;
        wb.regions.peek = true;
        cx.notify();
    });
    desk.follow();
    assert_eq!(desk.told_of(OTHER), Placement::Shown);
    // It is over the other widget, and the pointer is in it.
    desk.presses(OTHER);
    assert_eq!(desk.open(), [true, false]);
    assert!(desk.app.read(|wb, _| !wb.regions.peek));
}

/// What is over all of Main goes back to its place, also when it is the widget that was pressed; the
/// one that is asked for stays where it is.
#[gpui::test]
fn what_is_over_main_goes_back_for_it(cx: &mut TestAppContext) {
    let mut desk = Desk::answers_with(cx, &[(WIDGET, "main"), (OTHER, "main")]);
    let over = |desk: &Desk| {
        desk.app
            .read(|wb, _| wb.maximized_surface().map(kebab))
            .unwrap_or_default()
    };
    let (own, other) = (desk.view(), desk.view_of(OTHER));
    desk.app.click(&format!("maximize-{own}"));
    desk.follow();
    assert_eq!(over(&desk), own);
    assert_eq!(desk.told_of(OTHER), Placement::Hidden);
    desk.click("send");
    assert_eq!(over(&desk), "");
    assert_eq!(desk.told_of(OTHER), Placement::Shown);
    desk.app.click(&format!("maximize-{other}"));
    desk.follow();
    desk.asked_for(OTHER, 0, 2_000);
    assert_eq!(over(&desk), other);
}

/// The region scrolls to it, and no further than it needs.
#[gpui::test]
fn its_region_scrolls_to_it(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, brings_the_other));
    desk.app.click("edit-layout");
    for widget in [WIDGET, "three", "five", OTHER] {
        desk.puts(widget, "sidebar");
    }
    desk.app.click("edit-conclude");
    desk.follow();
    desk.app.update(|wb, _, cx| {
        wb.sidebar_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    });
    desk.follow();
    assert_eq!(desk.whole(WIDGET), [true, true]);
    assert_eq!(desk.whole(OTHER), [true, false]);
    desk.click("send");
    assert_eq!(desk.whole(OTHER), [true, true]);
    assert_eq!(desk.whole(WIDGET), [true, false]);
    let at = desk.scrolled(Region::Sidebar);
    desk.asked_for(OTHER, 0, 2_000);
    assert_eq!(desk.scrolled(Region::Sidebar), at, "it is in view");
}

/// A Sidebar that was closed opens with it whole in view, scrolled no further than that needs.
#[gpui::test]
fn a_closed_sidebar_opens_scrolled_to_it(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, brings_the_other));
    desk.app.click("edit-layout");
    desk.puts(WIDGET, "main");
    for widget in ["three", "five", "four", OTHER] {
        desk.puts(widget, "sidebar");
    }
    desk.app.click("edit-conclude");
    desk.follow();
    desk.app.update(|wb, _, cx| {
        wb.sidebar_scroll.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    });
    desk.closes();
    desk.click("send");
    assert_eq!(desk.open(), [true, false]);
    assert_eq!(desk.whole(OTHER), [true, true]);
    let [own, _, port] = desk.places_of(OTHER);
    let (_, at) = desk.scrolled(Region::Sidebar);
    assert!(
        at > 0.0 && (at - (own.bottom() - port.h)).abs() < 0.5,
        "{at}"
    );
}

/// Main scrolls to both sides, so what is asked for comes into view on both.
#[gpui::test]
fn main_scrolls_to_it_from_side_to_side_too(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.app.click("edit-layout");
    for widget in [WIDGET, "three", "four", "five"] {
        desk.puts(widget, "main");
    }
    desk.app.click("edit-conclude");
    desk.follow();
    desk.app.cx().simulate_resize(size(px(600.0), px(520.0)));
    desk.follow();
    let [_, _, port] = desk.places_of(WIDGET);
    let (wide, high) = desk.app.read(|wb, _| wb.main_world());
    let (right, down) = (wide - port.w, high - port.h);
    assert!(right > 100.0 && down > 100.0, "{right} {down}");
    // These two stand beside each other, half way down: one goes past the right edge, and the other
    // is at the left one.
    for (from, widget) in [((0.0, 0.0), "three"), ((right, down), "four")] {
        desk.app.update(|wb, _, cx| {
            let m = wb.metrics;
            wb.main_scroll
                .set_offset(point(-m.px(from.0), -m.px(from.1)));
            cx.notify();
        });
        desk.follow();
        let places = desk.places_of(widget);
        assert_eq!(desk.whole(widget), [false, false], "{widget} {places:?}");
        desk.asked_for(widget, 0, 2_000);
        let places = desk.places_of(widget);
        assert_eq!(desk.whole(widget), [true, true], "{widget} {places:?}");
    }
}

/// The layout is the person's: what has no place in it opens nothing, and GeppIO says where to add
/// it, once for as long as it says so.
#[gpui::test]
fn a_widget_without_a_place_opens_nothing_and_geppio_says_so(cx: &mut TestAppContext) {
    let mut desk = Desk::answers_with(cx, &[(WIDGET, "main")]);
    desk.closes();
    let before = desk.app.read(|wb, _| wb.session.draft().clone());
    desk.click("send");
    let says = no_place(&desk);
    assert_eq!(desk.toast(), says);
    assert_eq!(desk.open(), [false, false]);
    assert!(desk.app.read(|wb, _| *wb.session.draft() == before));
    assert!(desk.is_in(WIDGET), "the keyboard stays");
    // In the language that the window has by then, the name of the widget too.
    desk.app.update(|_, _, cx| speaks(Preference::En, cx));
    desk.click("send");
    assert_eq!(desk.toast(), no_place(&desk));
    assert_ne!(desk.toast(), says);
    // What the plugin declares nowhere is no widget to add.
    desk.waits(TOAST_MS);
    assert_eq!(desk.toast(), None);
    desk.asked_for(GONE, 0, 2_000);
    assert_eq!(desk.toast(), None);
}

/// A press while the message shows changes nothing of it, and it goes when it would have gone; the
/// first press after that has it there again, as the first of all did.
#[gpui::test]
fn the_message_that_is_over_comes_again(cx: &mut TestAppContext) {
    let mut desk = Desk::answers_with(cx, &[(WIDGET, "main")]);
    desk.closes();
    desk.waits(TOAST_MS);
    let says = no_place(&desk);
    for round in 0..2 {
        assert_eq!(desk.toast(), None, "{round}");
        desk.click("send");
        assert_eq!(desk.toast(), says, "{round}");
        desk.waits(TOAST_MS / 2.0);
        desk.click("send");
        assert_eq!(desk.toast(), says, "{round}");
        desk.waits(TOAST_MS / 2.0);
    }
    assert_eq!(desk.toast(), None);
}

/// A widget has its place in the bars that have it. In another one it has none: that one stays in
/// use, and nothing opens.
#[gpui::test]
fn a_widget_of_another_bar_has_no_place_in_the_one_in_use(cx: &mut TestAppContext) {
    let mut desk = Desk::answers_with(cx, &[(WIDGET, "main"), (OTHER, "sidebar")]);
    desk.app.click("edit-layout");
    desk.makes_bar("without", Vec::new());
    desk.app.click("edit-conclude");
    desk.follow();
    desk.closes();
    let bar = |desk: &Desk| {
        let of = |wb: &Workbench| wb.session.draft().organization.active_bar.clone();
        desk.app.read(|wb, _| of(wb))
    };
    assert_eq!(bar(&desk), "bar:without");
    desk.click("send");
    assert_eq!(desk.toast(), no_place(&desk));
    assert_eq!(desk.open(), [false, false]);
    assert_eq!(bar(&desk), "bar:without");
}

/// An answer that comes when the person does something else, or late, takes them nowhere, and says
/// nothing.
#[gpui::test]
fn a_request_that_comes_too_late_opens_nothing(cx: &mut TestAppContext) {
    let mut desk = Desk::answers_with(cx, &[(WIDGET, "main"), (OTHER, "sidebar")]);
    desk.closes();
    desk.app.press("f9");
    desk.app.press("escape");
    // It is an answer to what they did before that, and its time is over.
    for (since, left_ms) in [(1, 2_000), (0, 0)] {
        desk.asked_for(OTHER, since, left_ms);
        assert_eq!(desk.open(), [false, false], "{since} {left_ms}");
    }
    // They scrolled since, and an answer takes back nothing of that.
    desk.turns_the_wheel();
    desk.asked_for(OTHER, 0, 2_000);
    assert_eq!(desk.open(), [false, false], "the wheel turned");
    desk.app.press("escape");
    desk.asked_for(OTHER, 0, 1);
    assert_eq!(desk.open(), [true, false], "it was the last thing, in time");
}

/// Nothing opens and nothing is said while the person edits the layout, drags something or is in
/// GeppIO Code, whether or not the widget has a place.
#[gpui::test]
fn nothing_opens_in_edit_nor_during_a_drag_nor_behind_geppio_code(cx: &mut TestAppContext) {
    type Way = fn(&mut Desk);
    let ways: [(&str, Way); 3] = [
        ("in Edit", |desk| desk.app.click("edit-layout")),
        ("during a drag", |desk| {
            desk.app.update(|wb, _, cx| {
                wb.bars.reorder = Some(RailDrag {
                    id: "bar".into(),
                    origin_y: 0.0,
                    pointer_x: 0.0,
                    pointer_y: 0.0,
                    started: false,
                    offset: 0.0,
                    order: vec!["bar".into()],
                });
                cx.notify();
            });
        }),
        ("behind GeppIO Code", |desk| {
            desk.app.click("app-geppio-code");
            desk.app.advance(Duration::from_millis(SWITCH_DEFER_MS));
        }),
    ];
    for (way, begins) in ways {
        let places = [(WIDGET, "main"), (OTHER, "sidebar")];
        for places in [&places[..], &places[..1]] {
            let mut desk = Desk::answers_with(cx, places);
            desk.closes();
            begins(&mut desk);
            desk.follow();
            let regions = |desk: &Desk| {
                desk.app.read(|wb, _| {
                    let regions = &wb.regions;
                    (regions.sidebar_hidden(), regions.shown_bottom())
                })
            };
            let (before, toast) = (regions(&desk), desk.toast());
            desk.asked_for(OTHER, 0, 2_000);
            assert_eq!(regions(&desk), before, "{way}");
            assert_eq!(desk.toast(), toast, "{way}");
        }
    }
}
