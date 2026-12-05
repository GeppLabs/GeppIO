//! The elements of a board: a positioned frame box,
//! the edit chrome over a frame (the move heading, the eight resize zones and the grip), the
//! drag picture and its label, the origin placeholder, drop zones, alignment and spacing
//! guides, a stack's insertion line and the edit outline. Geometry arrives in window CSS
//! pixels; labels and content always come from the consumer.
use std::rc::Rc;

use geppui::outline::dashed_outline;
use geppui::{Accessible, AutomationId, Labels, Metrics, Rect, Theme, css_weight};
use geppui_board::{AlignmentGuide, Axis, Direction, GuideKind};
use gpui::{
    AnyElement, App, Div, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder,
};

use crate::drag::DragKind;
use crate::geometry::{CORNER, EDGE, ZONE_OUTSET, outset};
use crate::ids::BoardIds;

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
/// Receives an arrow step `(dx, dy)` in CSS px on a focused grip or resize zone (keyboard
/// move and resize), from the actions of `geppui::keymap::controls::board`.
pub type OnStep = Rc<dyn Fn(&Press, (f64, f64), &mut Window, &mut App)>;
/// A label per resize direction (tooltips and accessible names).
pub type ZoneLabel = Rc<dyn Fn(Direction) -> SharedString>;

/// Keyboard move and resize on a frame's chrome: the grip and the zones become focusable and
/// their arrow steps reach `on_step`.
#[derive(Clone)]
pub struct KeyboardChrome {
    /// Receives the arrow steps of the focused grip or zone.
    pub on_step: OnStep,
    /// The grip's accessible name (for example "Move Notes").
    pub grip_label: SharedString,
    /// Each zone's accessible name (for example "Resize Notes: top edge").
    pub zone_label: ZoneLabel,
    /// The sentence about the last completed gesture ([`crate::Announcement`]), in the
    /// consumer's language: assistive technology reads it as the description of the
    /// frame's focused grip or zone.
    pub announcement: Option<SharedString>,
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
    /// Keyboard move and resize, when the consumer offers it.
    pub keyboard: Option<KeyboardChrome>,
}

fn placed(m: Metrics, r: Rect) -> Div {
    let p = m.place(r);
    div()
        .absolute()
        .left(p.left)
        .top(p.top)
        .w(p.width)
        .h(p.height)
}

/// The positioned box of a frame at `rect` (content coordinates of its area): `group` is
/// its hover group, `entering` the opacity and downward offset of an entering frame, and a
/// `hidden` frame (held by a picture or a flight) keeps its place invisibly. The consumer
/// adds the widget frame and its own controls.
pub fn frame_box(
    m: Metrics,
    rect: Rect,
    group: SharedString,
    entering: Option<(f32, f32)>,
    hidden: bool,
) -> Div {
    let p = m.place(rect);
    div()
        .absolute()
        .left(p.left)
        .top(p.top + m.px(entering.map_or(0.0, |(_, dy)| dy)))
        .w(p.width)
        .h(p.height)
        .group(group)
        .when_some(entering, |el, (k, _)| el.opacity(k))
        .when(hidden, |el| el.opacity(0.0))
}

/// A press on the chrome; a focusable control (keyboard move and resize) takes the focus
/// first, like a clicked button.
fn press_listener(
    press: Press,
    on_press: OnPress,
    focus: Option<FocusHandle>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    move |e, window, cx| {
        if let Some(focus) = &focus {
            window.focus(focus, cx);
        }
        on_press(&press, e, window, cx);
        cx.stop_propagation();
    }
}

/// The keyboard chrome's key context and its arrow steps, each sent to `on_step` with
/// `press`.
fn steps(el: Stateful<Div>, press: &Press, on_step: &OnStep) -> Stateful<Div> {
    use crate::keyboard::{Arrow, step};
    use geppui::keymap::controls::board as keys;
    let at = |arrow: Arrow, far: bool| {
        let (press, on_step) = (press.clone(), on_step.clone());
        move |window: &mut Window, cx: &mut App| on_step(&press, step(arrow, far), window, cx)
    };
    let (l, r, u, d) = (Arrow::Left, Arrow::Right, Arrow::Up, Arrow::Down);
    let (sl, sr, su, sd) = (at(l, false), at(r, false), at(u, false), at(d, false));
    let (fl, fr, fu, fd) = (at(l, true), at(r, true), at(u, true), at(d, true));
    el.key_context(keys::CONTEXT)
        .on_action(move |_: &keys::StepLeft, w, cx| sl(w, cx))
        .on_action(move |_: &keys::StepRight, w, cx| sr(w, cx))
        .on_action(move |_: &keys::StepUp, w, cx| su(w, cx))
        .on_action(move |_: &keys::StepDown, w, cx| sd(w, cx))
        .on_action(move |_: &keys::FarLeft, w, cx| fl(w, cx))
        .on_action(move |_: &keys::FarRight, w, cx| fr(w, cx))
        .on_action(move |_: &keys::FarUp, w, cx| fu(w, cx))
        .on_action(move |_: &keys::FarDown, w, cx| fd(w, cx))
}

/// The edit chrome of a frame, in paint order: the move heading, the resize zones and the
/// grip. Each press reaches [`Chrome::on_press`]; with [`Chrome::keyboard`] the grip and the
/// zones take the focus and arrow keys. Its element ids are those of the only board of a
/// window ([`BoardIds::sole`]): `heading-{id}`, `resize-{id}-{dir}` and `grip-{id}`
/// ([`chrome_in`] serves several boards).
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
                press_listener(heading, c.on_press.clone(), None),
            )
            .into_any_element(),
    );
    let ring = t.ring;
    for d in c.zones.iter().copied() {
        let key = ids.resize(&id, d);
        let mut zone = div().automation_id(key.clone()).absolute();
        zone = match d {
            Direction::N => zone
                .top_0()
                .left(m.px(CORNER))
                .right(m.px(CORNER))
                .h(m.px(EDGE))
                .cursor_ns_resize(),
            Direction::S => zone
                .bottom_0()
                .left(m.px(CORNER))
                .right(m.px(CORNER))
                .h(m.px(EDGE))
                .cursor_ns_resize(),
            Direction::E => zone
                .right_0()
                .top(m.px(CORNER))
                .bottom(m.px(CORNER))
                .w(m.px(EDGE))
                .cursor_ew_resize(),
            Direction::W => zone
                .left_0()
                .top(m.px(CORNER))
                .bottom(m.px(CORNER))
                .w(m.px(EDGE))
                .cursor_ew_resize(),
            Direction::Ne => zone
                .top_0()
                .right_0()
                .size(m.px(CORNER))
                .cursor_nesw_resize(),
            Direction::Nw => zone
                .top_0()
                .left_0()
                .size(m.px(CORNER))
                .cursor_nwse_resize(),
            Direction::Se => zone
                .bottom_0()
                .right_0()
                .size(m.px(CORNER))
                .cursor_nwse_resize(),
            Direction::Sw => zone
                .bottom_0()
                .left_0()
                .size(m.px(CORNER))
                .cursor_nesw_resize(),
        };
        let press = Press {
            id: id.clone(),
            kind: DragKind::Resize(d),
            handle: false,
        };
        let focus = c
            .keyboard
            .as_ref()
            .map(|_| geppui::focus::handle(key.clone(), window, cx));
        let mut zone = zone.on_mouse_down(
            MouseButton::Left,
            press_listener(press.clone(), c.on_press.clone(), focus.clone()),
        );
        if let (Some(k), Some(focus)) = (&c.keyboard, focus) {
            zone = zone
                .track_focus(&focus)
                .accessible_role(gpui::Role::Button)
                .accessible_name((k.zone_label)(d))
                .when_some(k.announcement.clone(), |el, text| el.aria_description(text))
                // A zone has no background, so its focus ring is a border.
                .focus_visible(move |s| s.border_2().border_color(ring).rounded(gpui::px(2.0)));
            zone = steps(zone, &press, &k.on_step);
        }
        out.push(geppui::button::titled(zone, key, Some((c.zone_title)(d))).into_any_element());
    }
    if let Some(Grip { group, icon }) = c.grip {
        let press = Press {
            id: id.clone(),
            kind: DragKind::Move,
            handle: true,
        };
        let key = ids.grip(&id);
        let focus = c
            .keyboard
            .as_ref()
            .map(|_| geppui::focus::handle(key.clone(), window, cx));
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
            .on_mouse_down(
                MouseButton::Left,
                press_listener(press.clone(), c.on_press.clone(), focus.clone()),
            );
        if let (Some(k), Some(focus)) = (&c.keyboard, focus) {
            // A focused grip stays visible (its icon included) without hover.
            let focused = focus.is_focused(window);
            grip = grip
                .when(focused, |el| el.opacity(1.0))
                .track_focus(&focus)
                .accessible_role(gpui::Role::Button)
                .accessible_name(k.grip_label.clone())
                .when_some(k.announcement.clone(), |el, text| el.aria_description(text))
                .focus_visible(move |s| {
                    s.shadow(vec![
                        gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                            .spread_radius(gpui::px(2.0)),
                    ])
                });
            grip = steps(grip, &press, &k.on_step);
        }
        out.push(
            grip.child(geppui::icon(&icon, m).size(14.0).color(t.text_muted))
                .into_any_element(),
        );
    }
    out
}

/// The lifted picture: square 1px accent-border outline and the flight shadow, no radius.
/// `content` is the widget frame rendered at the picture size; a `flying` picture has no
/// outline.
pub fn picture(m: Metrics, t: &Theme, r: Rect, content: AnyElement, flying: bool) -> Div {
    placed(m, r)
        .when(!flying, |el| {
            el.border(m.border(1.0)).border_color(t.accent_border)
        })
        .shadow(vec![m.shadow(t.shadow_flight)])
        .overflow_hidden()
        .child(content)
}

/// The drag label beside the pointer (`.layout-drag-label`), clamped to the window and
/// above the picture.
pub fn label(m: Metrics, t: &Theme, pointer: (f32, f32), viewport: (f32, f32), text: &str) -> Div {
    let width = 11.0 * 0.55 * text.chars().count() as f32 + 20.0;
    let left = (pointer.0 + 12.0).clamp(8.0, (viewport.0 - width - 8.0).max(8.0));
    let top = (pointer.1 - 28.0 - 12.0).max(8.0);
    div()
        .absolute()
        .left(m.px(left))
        .top(m.px(top))
        .px(m.px(10.0))
        .py(m.px(6.0))
        .rounded(m.px(8.0))
        .border(m.border(1.0))
        .border_color(t.accent_border)
        .bg(t.surface)
        .shadow(vec![m.shadow(t.shadow_side)])
        .text_size(m.px(11.0))
        .line_height(m.px(16.0))
        .font_weight(css_weight(600.0))
        .text_color(t.text)
        .whitespace_nowrap()
        .child(SharedString::from(text.to_owned()))
}

/// The dashed placeholder left at the origin of a frame move.
pub fn origin(m: Metrics, t: &Theme, r: Rect) -> Div {
    placed(m, r)
        .rounded(m.px(12.0))
        .border(m.border(1.0))
        .border_dashed()
        .border_color(t.accent.opacity(0.35))
        .bg(t.accent.opacity(0.02))
}

/// A drop zone: the area's port grown by [`ZONE_OUTSET`], 12px radius, accent fill 3% (7%
/// under the pointer) and the dashed outline at 50% (65%). `over` is the eased 0→1 hover
/// highlight.
pub fn drop_zone(m: Metrics, t: &Theme, port: Rect, over: f32) -> Div {
    let r = outset(port, ZONE_OUTSET);
    let fill = 0.03 + 0.04 * over;
    let stroke = 0.5 + 0.15 * over;
    placed(m, r)
        .rounded(m.px(12.0))
        .bg(t.accent.opacity(fill))
        .child(dashed_outline(
            r.w as f64,
            r.h as f64,
            m,
            t.accent.opacity(stroke),
        ))
}

/// An alignment (1px line) or spacing (gap rectangle labelled with its gap) guide, in
/// window CSS pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Guide {
    /// A line shared by edges or centres.
    Alignment {
        /// A vertical line (an x coordinate).
        vertical: bool,
        /// The line's coordinate.
        line: f32,
        /// Its start along the other axis.
        from: f32,
        /// Its end along the other axis.
        to: f32,
    },
    /// A gap equal to the area's spacing.
    Spacing {
        /// A vertical band (spacing along x).
        vertical: bool,
        /// The band's far edge.
        line: f32,
        /// The gap.
        gap: f32,
        /// Its start along the other axis.
        from: f32,
        /// Its end along the other axis.
        to: f32,
    },
}

/// The window guides of an area at `port` from the solver's guides (content coordinates).
pub fn guides_in(port: Rect, guides: &[AlignmentGuide]) -> Vec<Guide> {
    guides
        .iter()
        .map(|guide| {
            let vertical = guide.axis == Axis::X;
            let (ox, oy) = (port.x, port.y);
            let line = guide.line as f32 + if vertical { ox } else { oy };
            let (from, to) = (
                guide.from as f32 + if vertical { oy } else { ox },
                guide.to as f32 + if vertical { oy } else { ox },
            );
            match guide.kind {
                GuideKind::Alignment => Guide::Alignment {
                    vertical,
                    line,
                    from,
                    to,
                },
                GuideKind::Spacing => Guide::Spacing {
                    vertical,
                    line,
                    gap: guide.gap as f32,
                    from,
                    to,
                },
            }
        })
        .collect()
}

/// One guide; a spacing guide shows its gap in `labels`' words ([`Labels::spacing`]).
pub fn guide(m: Metrics, t: &Theme, labels: &Labels, g: &Guide) -> Div {
    match *g {
        Guide::Alignment {
            vertical,
            line,
            from,
            to,
        } => {
            let r = if vertical {
                Rect::new(line, from, 1.0, to - from)
            } else {
                Rect::new(from, line, to - from, 1.0)
            };
            placed(m, r).bg(t.accent).shadow(vec![
                gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.accent_soft).spread_radius(m.px(1.0)),
            ])
        }
        Guide::Spacing {
            vertical,
            line,
            gap,
            from,
            to,
        } => {
            let r = if vertical {
                Rect::new(line - gap, from, gap, to - from)
            } else {
                Rect::new(from, line - gap, to - from, gap)
            };
            placed(m, r)
                .flex()
                .items_center()
                .justify_center()
                .bg(t.accent_soft)
                .border(m.border(1.0))
                .border_dashed()
                .border_color(t.accent)
                .child(
                    div()
                        .px(m.px(4.0))
                        .py(m.px(2.0))
                        .rounded(m.px(3.0))
                        .bg(t.surface)
                        .text_size(m.px(10.0))
                        .line_height(m.px(13.0))
                        .text_color(t.accent)
                        .child(labels.spacing(gap)),
                )
        }
    }
}

/// A vertical stack's insertion line at content y `line` of an area at `port` scrolled by
/// `scroll_y` (`.sidebar-insertion`): 3px, accent, clamped to the port.
pub fn insertion_line(m: Metrics, t: &Theme, port: Rect, line: f32, scroll_y: f32) -> Div {
    let y = port.y + (line - scroll_y).clamp(0.0, port.h) - 5.0;
    div()
        .absolute()
        .left(m.px(port.x))
        .top(m.px(y))
        .w(m.px(port.w))
        .h(m.px(3.0))
        .rounded(m.px(2.0))
        .bg(t.accent)
}

/// The 2px accent outline around a surface being edited (75% accent, no hit testing); it
/// fills its positioned parent.
pub fn edit_outline(t: &Theme, m: Metrics) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .border(m.border(2.0))
        .border_color(t.accent.opacity(0.75))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_move_into_window_coordinates() {
        let port = Rect::new(100.0, 50.0, 400.0, 300.0);
        let g = |axis, kind| AlignmentGuide {
            axis,
            line: 40.0,
            from: 10.0,
            to: 90.0,
            peer: "p".into(),
            kind,
            peer_line: 40.0,
            gap: 10.0,
        };
        assert_eq!(
            guides_in(port, &[g(Axis::X, GuideKind::Alignment)]),
            vec![Guide::Alignment {
                vertical: true,
                line: 140.0,
                from: 60.0,
                to: 140.0
            }]
        );
        assert_eq!(
            guides_in(port, &[g(Axis::Y, GuideKind::Spacing)]),
            vec![Guide::Spacing {
                vertical: false,
                line: 90.0,
                gap: 10.0,
                from: 110.0,
                to: 190.0
            }]
        );
    }
}
