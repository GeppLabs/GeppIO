//! The edit chrome over a frame: the move heading across its top, the resize zones the frame
//! offers and the grip at its top-left corner. A press on any of them reaches the consumer
//! ([`Chrome::on_press`]). With [`Chrome::keyboard`] the grip is also the widget's keyboard
//! handle: a tab stop named for assistive technology, which sends the board's key actions
//! (`geppui::keymap::controls::board`) to the consumer as [`KeyInput`]s.
use std::{cell::RefCell, rc::Rc};

use geppui::{Accessible, AutomationId, Metrics, Theme};
use geppui_board::Direction;
use gpui::{
    AnyElement, App, Div, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, KeyUpEvent,
    MouseButton, MouseDownEvent, ParentElement, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Subscription, Window, div, prelude::FluentBuilder,
};

use crate::drag::DragKind;
use crate::geometry::{CORNER, EDGE};
use crate::ids::BoardIds;
use crate::keyboard::KeyInput;

/// A press on a frame's chrome: the widget, what the press starts and whether it was the grip.
#[derive(Clone, Debug, PartialEq)]
pub struct Press {
    /// The pressed widget.
    pub id: String,
    /// A move (heading or grip) or a resize (a zone).
    pub kind: DragKind,
    /// Pressed on the grip (a short click there is a click).
    pub handle: bool,
}

/// Receives a left-button press on the chrome; the component stops its propagation after.
pub type OnPress = Rc<dyn Fn(&Press, &MouseDownEvent, &mut Window, &mut App)>;
/// Receives a key of a frame's focused grip with the gesture it makes (a move, or a resize
/// by the edge the frame offers); returns whether the board took it (an Escape with nothing
/// to cancel is passed on).
pub type OnKey = Rc<dyn Fn(&Press, KeyInput, &mut Window, &mut App) -> bool>;
/// A label per resize direction (tooltips).
pub type ZoneLabel = Rc<dyn Fn(Direction) -> SharedString>;

/// The grip as the widget's keyboard handle.
#[derive(Clone)]
pub struct KeyboardChrome {
    /// Receives the grip's keys.
    pub on_key: OnKey,
    /// The grip's accessible name (for example "Move Notes").
    pub grip_label: SharedString,
    /// The grip's accessible description, in the consumer's language: the sentence about
    /// the last completed gesture of this widget ([`crate::Announcement`]), or a hint
    /// naming the keys.
    pub description: Option<SharedString>,
}

/// The grip at a frame's top-left corner: a move handle shown while the frame is hovered
/// (or the grip is focused); a short click on it is a click.
#[derive(Clone)]
pub struct Grip {
    /// The frame's hover group.
    pub group: SharedString,
    /// The grip's icon, by a name the host's assets serve.
    pub icon: SharedString,
}

/// The edit chrome of one frame.
#[derive(Clone)]
pub struct Chrome {
    /// The widget (element ids derive from it: [`BoardIds::heading`], [`BoardIds::resize`]
    /// and [`BoardIds::grip`]).
    pub id: String,
    /// Height of the move heading across the top of the frame.
    pub heading: f32,
    /// The resize zones the frame offers (see [`crate::geometry::resize_zones`]).
    pub zones: Vec<Direction>,
    /// The grip at the frame's top-left corner, if it shows one.
    pub grip: Option<Grip>,
    /// The tooltip of each resize zone.
    pub zone_title: ZoneLabel,
    /// Receives presses.
    pub on_press: OnPress,
    /// The grip as the widget's keyboard handle, when the consumer offers one.
    pub keyboard: Option<KeyboardChrome>,
}

/// Where a board keeps the focus-out watch of the grip whose keys make a gesture: the
/// gesture ends when that grip loses the focus.
pub(crate) type KeyWatch = Rc<RefCell<Option<Subscription>>>;

/// A press on the chrome. A press never moves the focus.
fn press_listener(
    press: Press,
    on_press: OnPress,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    move |e, window, cx| {
        on_press(&press, e, window, cx);
        cx.stop_propagation();
    }
}

/// The edit chrome of a frame, in paint order: the move heading, the resize zones and the
/// grip. Each press reaches [`Chrome::on_press`]; with [`Chrome::keyboard`] the grip takes
/// the focus and the keys. Its element ids are those of the only board of a window
/// ([`BoardIds::sole`]): `heading-{id}`, `resize-{id}-{dir}` and `grip-{id}` ([`chrome_in`]
/// serves several boards). A keyboard gesture drawn this way ends when its key comes up or
/// another key goes down; [`crate::BoardView::frame_element`] also ends it when the grip
/// loses the focus.
pub fn chrome(
    c: Chrome,
    m: Metrics,
    t: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    chrome_with(&BoardIds::sole(), c, m, t, window, cx)
}

/// [`chrome`] on the board `scope`: the element ids start with `{scope}-`, so two boards
/// in one window can show the same widget.
pub fn chrome_in(
    scope: &str,
    c: Chrome,
    m: Metrics,
    t: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    chrome_with(&BoardIds::from(scope), c, m, t, window, cx)
}

/// [`chrome`] with the element ids of `ids`.
pub fn chrome_with(
    ids: &BoardIds,
    c: Chrome,
    m: Metrics,
    t: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    build(ids, c, None, m, t, window, cx)
}

/// The chrome; `watch` keeps the focus-out watch of a keyboard gesture.
pub(crate) fn build(
    ids: &BoardIds,
    c: Chrome,
    watch: Option<&KeyWatch>,
    m: Metrics,
    t: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let id = c.id.clone();
    let mut out = Vec::with_capacity(c.zones.len() + 2);
    let heading = Press {
        id: id.clone(),
        kind: DragKind::Move,
        handle: false,
    };
    out.push(
        div()
            .automation_id(ids.heading(&id))
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(m.px(c.heading))
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                press_listener(heading, c.on_press.clone()),
            )
            .into_any_element(),
    );
    for d in c.zones.iter().copied() {
        let key = ids.resize(&id, d);
        let press = Press {
            id: id.clone(),
            kind: DragKind::Resize(d),
            handle: false,
        };
        let zone = zone(div().automation_id(key.clone()).absolute(), d, m)
            .on_mouse_down(MouseButton::Left, press_listener(press, c.on_press.clone()));
        out.push(geppui::button::titled(zone, key, Some((c.zone_title)(d))).into_any_element());
    }
    if let Some(Grip { group, icon }) = c.grip {
        let press = Press {
            id: id.clone(),
            kind: DragKind::Move,
            handle: true,
        };
        let key = ids.grip(&id);
        let mut grip = div()
            .automation_id(key.clone())
            .absolute()
            .top(m.px(9.0))
            .left(m.px(9.0))
            .size(m.px(24.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(m.px(8.0))
            .bg(t.surface)
            .opacity(0.0)
            .group_hover(group, |s| s.opacity(1.0))
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, press_listener(press, c.on_press.clone()));
        if let Some(k) = &c.keyboard {
            let focus = geppui::focus::handle(key, window, cx);
            // A focused grip stays visible (its icon included) without hover.
            let focused = focus.is_focused(window);
            let ring = t.ring;
            grip = grip
                .when(focused, |el| el.opacity(1.0))
                .track_focus(&focus)
                .accessible_role(gpui::Role::Button)
                .accessible_name(k.grip_label.clone())
                .when_some(k.description.clone(), |el, text| el.aria_description(text))
                .focus_visible(move |s| {
                    s.shadow(vec![
                        gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                            .spread_radius(gpui::px(2.0)),
                    ])
                });
            grip = keys(grip, &id, &c.zones, k.on_key.clone(), focus, watch.cloned());
        }
        out.push(
            grip.child(geppui::icon(&icon, m).size(14.0).color(t.text_muted))
                .into_any_element(),
        );
    }
    out
}

/// A resize zone's place in its frame: edges [`EDGE`] thick stopping [`CORNER`] short of the
/// corners, corners [`CORNER`] square.
fn zone(el: Stateful<Div>, d: Direction, m: Metrics) -> Stateful<Div> {
    match d {
        Direction::N => el
            .top_0()
            .left(m.px(CORNER))
            .right(m.px(CORNER))
            .h(m.px(EDGE))
            .cursor_ns_resize(),
        Direction::S => el
            .bottom_0()
            .left(m.px(CORNER))
            .right(m.px(CORNER))
            .h(m.px(EDGE))
            .cursor_ns_resize(),
        Direction::E => el
            .right_0()
            .top(m.px(CORNER))
            .bottom(m.px(CORNER))
            .w(m.px(EDGE))
            .cursor_ew_resize(),
        Direction::W => el
            .left_0()
            .top(m.px(CORNER))
            .bottom(m.px(CORNER))
            .w(m.px(EDGE))
            .cursor_ew_resize(),
        Direction::Ne => el.top_0().right_0().size(m.px(CORNER)).cursor_nesw_resize(),
        Direction::Nw => el.top_0().left_0().size(m.px(CORNER)).cursor_nwse_resize(),
        Direction::Se => el
            .bottom_0()
            .right_0()
            .size(m.px(CORNER))
            .cursor_nwse_resize(),
        Direction::Sw => el
            .bottom_0()
            .left_0()
            .size(m.px(CORNER))
            .cursor_nesw_resize(),
    }
}

/// The edge a keyboard resize along one axis moves and the sign that makes the widget
/// larger: the right (bottom) edge when the frame offers it, otherwise the left (top) one.
fn resize_edge(id: &str, zones: &[Direction], horizontal: bool) -> Option<(Press, f64)> {
    let (far, near) = if horizontal {
        (Direction::E, Direction::W)
    } else {
        (Direction::S, Direction::N)
    };
    let (d, sign) = if zones.contains(&far) {
        (far, 1.0)
    } else if zones.contains(&near) {
        (near, -1.0)
    } else {
        return None;
    };
    Some((
        Press {
            id: id.to_owned(),
            kind: DragKind::Resize(d),
            handle: false,
        },
        sign,
    ))
}

/// The grip's key context and actions: each step goes to `on_key` (and, with `watch`, the
/// grip's focus-out is watched so the gesture ends with it), Escape cancels or passes the
/// key on, and a key coming up or any other key going down ends the gesture.
fn keys(
    el: Stateful<Div>,
    id: &str,
    zones: &[Direction],
    on_key: OnKey,
    focus: FocusHandle,
    watch: Option<KeyWatch>,
) -> Stateful<Div> {
    use geppui::keymap::controls::board as k;
    let moving = Press {
        id: id.to_owned(),
        kind: DragKind::Move,
        handle: true,
    };
    let across = resize_edge(id, zones, true);
    let along = resize_edge(id, zones, false);
    let step = |press: Option<(Press, f64)>, x: f64, y: f64, far: bool| {
        let (on_key, focus, watch) = (on_key.clone(), focus.clone(), watch.clone());
        move |window: &mut Window, cx: &mut App| {
            // A resize along an axis the frame does not offer changes nothing.
            let Some((press, sign)) = &press else {
                return;
            };
            if let Some(watch) = &watch {
                let (press, on_key) = (press.clone(), on_key.clone());
                let out = window.on_focus_out(&focus, cx, move |_, window, cx| {
                    on_key(&press, KeyInput::End, window, cx);
                });
                *watch.borrow_mut() = Some(out);
            }
            let input = KeyInput::Step {
                x: x * sign,
                y: y * sign,
                far,
            };
            on_key(press, input, window, cx);
        }
    };
    let mv = Some((moving.clone(), 1.0));
    let (ml, mr, mu, md) = (
        step(mv.clone(), -1.0, 0.0, false),
        step(mv.clone(), 1.0, 0.0, false),
        step(mv.clone(), 0.0, -1.0, false),
        step(mv.clone(), 0.0, 1.0, false),
    );
    let (fl, fr, fu, fd) = (
        step(mv.clone(), -1.0, 0.0, true),
        step(mv.clone(), 1.0, 0.0, true),
        step(mv.clone(), 0.0, -1.0, true),
        step(mv, 0.0, 1.0, true),
    );
    let (rl, rr, ru, rd) = (
        step(across.clone(), -1.0, 0.0, false),
        step(across.clone(), 1.0, 0.0, false),
        step(along.clone(), 0.0, -1.0, false),
        step(along.clone(), 0.0, 1.0, false),
    );
    let (gl, gr, gu, gd) = (
        step(across.clone(), -1.0, 0.0, true),
        step(across, 1.0, 0.0, true),
        step(along.clone(), 0.0, -1.0, true),
        step(along, 0.0, 1.0, true),
    );
    let (cancel, up, down) = (on_key.clone(), on_key.clone(), on_key);
    let (p1, p2, p3) = (moving.clone(), moving.clone(), moving);
    el.key_context(k::CONTEXT)
        .on_action(move |_: &k::StepLeft, w, cx| ml(w, cx))
        .on_action(move |_: &k::StepRight, w, cx| mr(w, cx))
        .on_action(move |_: &k::StepUp, w, cx| mu(w, cx))
        .on_action(move |_: &k::StepDown, w, cx| md(w, cx))
        .on_action(move |_: &k::FarLeft, w, cx| fl(w, cx))
        .on_action(move |_: &k::FarRight, w, cx| fr(w, cx))
        .on_action(move |_: &k::FarUp, w, cx| fu(w, cx))
        .on_action(move |_: &k::FarDown, w, cx| fd(w, cx))
        .on_action(move |_: &k::ResizeLeft, w, cx| rl(w, cx))
        .on_action(move |_: &k::ResizeRight, w, cx| rr(w, cx))
        .on_action(move |_: &k::ResizeUp, w, cx| ru(w, cx))
        .on_action(move |_: &k::ResizeDown, w, cx| rd(w, cx))
        .on_action(move |_: &k::ResizeFarLeft, w, cx| gl(w, cx))
        .on_action(move |_: &k::ResizeFarRight, w, cx| gr(w, cx))
        .on_action(move |_: &k::ResizeFarUp, w, cx| gu(w, cx))
        .on_action(move |_: &k::ResizeFarDown, w, cx| gd(w, cx))
        .on_action(move |_: &k::Cancel, w, cx| {
            if !cancel(&p1, KeyInput::Cancel, w, cx) {
                cx.propagate();
            }
        })
        .on_key_up(move |_: &KeyUpEvent, w, cx| {
            up(&p2, KeyInput::End, w, cx);
        })
        .on_key_down(move |_: &KeyDownEvent, w, cx| {
            down(&p3, KeyInput::End, w, cx);
        })
}
