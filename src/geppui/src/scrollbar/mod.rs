//! The shared scrollbar: one model of a bar's geometry and input, and the element that
//! draws it over any scroll container.
//!
//! A bar runs along one edge of its container's box: a track between two optional arrow
//! buttons, a thumb whose length is the visible share of the content (never shorter than
//! [`ScrollbarStyle::min_thumb`]) and whose place is the scrolled share. Its input:
//! - dragging the thumb keeps the point grabbed under the pointer, also outside the window
//!   (the pointer is captured until the button comes up);
//! - a press on the track before or after the thumb scrolls one page that way (seven
//!   eighths of the viewport, as the keyboard's Page Up and Page Down);
//! - a press on an arrow scrolls one step (40 CSS pixels, as the keyboard's arrows);
//! - the keyboard scrolls through the scroll area's actions
//!   ([`crate::keymap::controls::scroll_area`], [`crate::scroll::on_scroll_keys`]); the bar
//!   itself never takes the focus.
//!
//! What it moves is a [`ScrollTarget`]: the framework's scroll handle, or a host's own
//! scroll state. Offsets follow the framework: zero at the start and negative as the content
//! scrolls. The arithmetic is public ([`thumb_geometry`], [`press_at`], [`drag_offset`]) so a
//! component that draws its own bar (the code editor, with its overview ruler) keeps the
//! same rules.
use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, Axis, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathBuilder, Pixels, Point, ScrollHandle, Style, Window, point, px, size,
};

use crate::{Metrics, Theme, metrics};

#[cfg(test)]
mod tests;

/// What a scrollbar reads and moves.
pub trait ScrollTarget {
    /// The current offset: zero at the start, negative as the content scrolls.
    fn offset(&self) -> Point<Pixels>;
    /// How far the content scrolls on each axis (zero or positive).
    fn max_offset(&self) -> Point<Pixels>;
    /// The viewport's bounds in window coordinates.
    fn viewport(&self) -> Bounds<Pixels>;
    /// Moves the content to `offset` (already clamped by the caller).
    fn set_offset(&self, offset: Point<Pixels>);
}

impl ScrollTarget for ScrollHandle {
    fn offset(&self) -> Point<Pixels> {
        ScrollHandle::offset(self)
    }
    fn max_offset(&self) -> Point<Pixels> {
        ScrollHandle::max_offset(self)
    }
    fn viewport(&self) -> Bounds<Pixels> {
        self.bounds()
    }
    fn set_offset(&self, offset: Point<Pixels>) {
        ScrollHandle::set_offset(self, offset)
    }
}

/// The thickness of the custom bar ([`ScrollbarStyle::classic`]), the gutter a list leaves for
/// it, CSS pixels.
pub const CLASSIC_GUTTER: f32 = 15.0;

/// The look of a bar: sizes in CSS pixels, colours from the theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarStyle {
    /// The bar's thickness: the gutter the container leaves for it.
    pub gutter: f32,
    /// The visible thumb's thickness, centred in the gutter.
    pub thumb: f32,
    /// The shortest thumb.
    pub min_thumb: f32,
    /// The length of each arrow button; none without arrows.
    pub arrows: Option<f32>,
    /// The track's fill; none leaves it clear.
    pub track: Option<Hsla>,
    /// The thumb at rest.
    pub thumb_color: Hsla,
    /// The thumb under the pointer.
    pub thumb_hover: Hsla,
    /// The thumb while it is dragged.
    pub thumb_active: Hsla,
    /// An arrow that can scroll.
    pub arrow: Hsla,
    /// An arrow at its end.
    pub arrow_disabled: Hsla,
    /// Draws nothing (and takes no input) while the content fits; otherwise the track and
    /// its arrows stay, as a stable gutter does.
    pub only_when_scrollable: bool,
    /// One arrow press, CSS pixels.
    pub step: f32,
}

impl ScrollbarStyle {
    /// The custom bar: a 15px gutter, a 5px pill thumb, 9px arrows.
    pub fn classic(t: &Theme) -> Self {
        Self {
            gutter: CLASSIC_GUTTER,
            thumb: 5.0,
            min_thumb: 28.0,
            arrows: Some(9.0),
            track: None,
            thumb_color: t.scroll_thumb,
            thumb_hover: t.scroll_thumb,
            thumb_active: t.scroll_thumb,
            arrow: t.scroll_arrow,
            arrow_disabled: t.scroll_arrow_disabled,
            only_when_scrollable: false,
            step: 40.0,
        }
    }

    /// The thin platform bar of embedded content: a 10px filled track, a 6px thumb, 10px
    /// arrows, shown only while the content overflows.
    pub fn thin(t: &Theme) -> Self {
        Self {
            gutter: 10.0,
            thumb: 6.0,
            min_thumb: 28.0,
            arrows: Some(10.0),
            track: Some(t.thin_track),
            thumb_color: t.thin_thumb,
            thumb_hover: t.thin_thumb,
            thumb_active: t.thin_thumb,
            arrow: t.thin_thumb,
            arrow_disabled: t.thin_thumb.opacity(0.5),
            only_when_scrollable: true,
            step: 40.0,
        }
    }
}

/// Thumb rectangle (start, length) inside a track, from scroll metrics in any unit; none
/// while the content fits.
pub fn thumb_geometry(
    track: f32,
    viewport: f32,
    content: f32,
    offset: f32,
    min_thumb: f32,
) -> Option<(f32, f32)> {
    if content <= viewport + 0.5 || track <= 0.0 {
        return None;
    }
    let height = (track * viewport / content).max(min_thumb).min(track);
    let max_offset = content - viewport;
    let top = (track - height) * (offset / max_offset).clamp(0.0, 1.0);
    Some((top, height))
}

/// One bar laid out along its axis, in window pixels from the bar's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarLayout {
    /// The bar's whole length, arrows included.
    pub length: f32,
    /// Each arrow's length (zero without arrows).
    pub arrow: f32,
    /// The thumb (start, length) from the bar's start; none while the content fits.
    pub thumb: Option<(f32, f32)>,
    /// How far the content scrolls.
    pub max: f32,
    /// How far it has scrolled (zero or positive).
    pub scrolled: f32,
}

impl BarLayout {
    /// A bar `length` long with `arrow`-long arrows, for a viewport `viewport` long over
    /// `content`, scrolled by `scrolled`; `min_thumb` is the shortest thumb.
    pub fn new(
        length: f32,
        arrow: f32,
        viewport: f32,
        content: f32,
        scrolled: f32,
        min_thumb: f32,
    ) -> Self {
        let track = length - 2.0 * arrow;
        let thumb = thumb_geometry(track, viewport, content, scrolled, min_thumb)
            .map(|(start, len)| (arrow + start, len));
        Self {
            length,
            arrow,
            thumb,
            max: (content - viewport).max(0.0),
            scrolled,
        }
    }

    /// The track between the arrows: (start, length).
    pub fn track(&self) -> (f32, f32) {
        (self.arrow, (self.length - 2.0 * self.arrow).max(0.0))
    }
}

/// What a press on a bar does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    /// Grabs the thumb this far from its start.
    Thumb(f32),
    /// One page towards the start.
    PageBack,
    /// One page towards the end.
    PageForward,
    /// One step towards the start (the first arrow).
    StepBack,
    /// One step towards the end (the second arrow).
    StepForward,
}

/// What a press `at` pixels from the bar's start does; none outside the bar or on a bar
/// whose content fits.
pub fn press_at(bar: &BarLayout, at: f32) -> Option<Press> {
    if at < 0.0 || at > bar.length || bar.max <= 0.5 {
        return None;
    }
    if at < bar.arrow {
        return Some(Press::StepBack);
    }
    if at > bar.length - bar.arrow {
        return Some(Press::StepForward);
    }
    let (start, length) = bar.thumb?;
    Some(if at < start {
        Press::PageBack
    } else if at > start + length {
        Press::PageForward
    } else {
        Press::Thumb(at - start)
    })
}

/// The grab of a press `at` on a thumb at (`start`, `length`): the distance from its start
/// when the press is on it, none otherwise.
pub fn grab_at(at: f32, start: f32, length: f32) -> Option<f32> {
    (at >= start && at <= start + length).then_some(at - start)
}

/// The scroll distance (zero to `max`) that puts a thumb grabbed `grab` from its start under
/// a pointer `at`, on a track starting at `track_start`, `track_length` long, with a thumb
/// `thumb_length` long.
pub fn drag_offset(
    at: f32,
    grab: f32,
    track_start: f32,
    track_length: f32,
    thumb_length: f32,
    max: f32,
) -> f32 {
    let room = (track_length - thumb_length).max(1.0);
    ((at - grab - track_start) / room).clamp(0.0, 1.0) * max
}

/// The bar's state across frames: the grab of a thumb being dragged and whether the pointer
/// is over the thumb.
#[derive(Default)]
struct BarState {
    grab: Option<f32>,
    over_thumb: bool,
}

/// A bar over its container's box; build it with [`scrollbar`].
pub struct Scrollbar {
    id: ElementId,
    target: Rc<dyn ScrollTarget>,
    axis: Axis,
    corner: f32,
    style: ScrollbarStyle,
}

/// The `axis` bar of `target`, drawn along the right (vertical) or bottom (horizontal) edge
/// of the element's box. Place it as the last child of the container, absolutely positioned
/// over its whole box.
pub fn scrollbar(
    id: impl Into<ElementId>,
    target: Rc<dyn ScrollTarget>,
    axis: Axis,
    style: ScrollbarStyle,
) -> Scrollbar {
    Scrollbar {
        id: id.into(),
        target,
        axis,
        corner: 0.0,
        style,
    }
}

impl Scrollbar {
    /// Shortens the bar by `corner` window pixels at its end, where the other axis' bar
    /// also shows.
    pub fn corner(mut self, corner: f32) -> Self {
        self.corner = corner;
        self
    }
}

/// What prepaint hands to paint.
pub struct BarFrame {
    hitbox: Option<Hitbox>,
    bar: Option<BarLayout>,
    /// The bar's rectangle in window pixels.
    bounds: Bounds<Pixels>,
    state: Rc<RefCell<BarState>>,
    m: Metrics,
}

impl Element for Scrollbar {
    type RequestLayoutState = ();
    type PrepaintState = BarFrame;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        style.inset.top = px(0.0).into();
        style.inset.left = px(0.0).into();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = gpui::relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> BarFrame {
        let m = metrics(window, cx);
        let state = match id {
            Some(id) => window.with_element_state(id, |state: Option<Rc<RefCell<BarState>>>, _| {
                let state = state.unwrap_or_default();
                (state.clone(), state)
            }),
            None => Rc::default(),
        };
        let (bar, bar_bounds) = self.layout(bounds, m);
        let hitbox = bar
            .filter(|bar| bar.max > 0.5)
            .map(|_| window.insert_hitbox(bar_bounds, HitboxBehavior::Normal));
        BarFrame {
            hitbox,
            bar,
            bounds: bar_bounds,
            state,
            m,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        frame: &mut BarFrame,
        window: &mut Window,
        _: &mut App,
    ) {
        let Some(bar) = frame.bar else {
            return;
        };
        self.paint_bar(&bar, frame, window);
        if let Some(hitbox) = frame.hitbox.clone() {
            self.listen(bar, frame, hitbox, window);
        }
    }
}

impl Scrollbar {
    /// The bar's layout and rectangle inside the container's `bounds`; none when nothing is
    /// drawn.
    fn layout(&self, bounds: Bounds<Pixels>, m: Metrics) -> (Option<BarLayout>, Bounds<Pixels>) {
        let vertical = self.axis == Axis::Vertical;
        let viewport = self.target.viewport().size;
        let (view, max, offset) = if vertical {
            (
                viewport.height,
                self.target.max_offset().y,
                self.target.offset().y,
            )
        } else {
            (
                viewport.width,
                self.target.max_offset().x,
                self.target.offset().x,
            )
        };
        let (view, max, scrolled) = (f32::from(view), f32::from(max), -f32::from(offset));
        let gutter = f32::from(m.px(self.style.gutter));
        let rect = if vertical {
            Bounds {
                origin: point(bounds.right() - px(gutter), bounds.origin.y),
                size: size(px(gutter), px(view - self.corner)),
            }
        } else {
            Bounds {
                origin: point(bounds.origin.x, bounds.bottom() - px(gutter)),
                size: size(px(view - self.corner), px(gutter)),
            }
        };
        if self.style.only_when_scrollable && max <= 0.5 {
            return (None, rect);
        }
        let arrow = self
            .style
            .arrows
            .map_or(0.0, |length| f32::from(m.px(length)));
        let bar = BarLayout::new(
            view - self.corner,
            arrow,
            view - self.corner,
            view + max - self.corner,
            scrolled,
            f32::from(m.px(self.style.min_thumb)),
        );
        (Some(bar), rect)
    }

    /// `(along, across)` in the bar's coordinates as a window point.
    fn at(&self, rect: Bounds<Pixels>, along: f32, across: f32) -> Point<Pixels> {
        match self.axis {
            Axis::Vertical => point(rect.origin.x + px(across), rect.origin.y + px(along)),
            Axis::Horizontal => point(rect.origin.x + px(along), rect.origin.y + px(across)),
        }
    }

    fn paint_bar(&self, bar: &BarLayout, frame: &BarFrame, window: &mut Window) {
        let style = &self.style;
        let rect = frame.bounds;
        let gutter = f32::from(frame.m.px(style.gutter));
        if let Some(track) = style.track {
            window.paint_quad(gpui::fill(rect, track));
        }
        if let Some((start, length)) = bar.thumb {
            let width = f32::from(frame.m.px(style.thumb));
            let state = frame.state.borrow();
            let color = if state.grab.is_some() {
                style.thumb_active
            } else if state.over_thumb {
                style.thumb_hover
            } else {
                style.thumb_color
            };
            let origin = self.at(rect, start, (gutter - width) / 2.0);
            let extent = match self.axis {
                Axis::Vertical => size(px(width), px(length)),
                Axis::Horizontal => size(px(length), px(width)),
            };
            let thumb = Bounds {
                origin,
                size: extent,
            };
            window.paint_quad(gpui::fill(thumb, color).corner_radii(px(width / 2.0)));
        }
        if bar.arrow > 0.0 && bar.max > 0.5 {
            let (w, h) = (f32::from(frame.m.px(5.0)), f32::from(frame.m.px(3.0)));
            let mid = gutter / 2.0;
            for (back, centre) in [
                (true, bar.arrow / 2.0),
                (false, bar.length - bar.arrow / 2.0),
            ] {
                let enabled = if back {
                    bar.scrolled > 0.5
                } else {
                    bar.scrolled < bar.max - 0.5
                };
                let (tip, base) = if back {
                    (centre - h / 2.0, centre + h / 2.0)
                } else {
                    (centre + h / 2.0, centre - h / 2.0)
                };
                let mut path = PathBuilder::fill();
                path.move_to(self.at(rect, tip, mid));
                path.line_to(self.at(rect, base, mid + w / 2.0));
                path.line_to(self.at(rect, base, mid - w / 2.0));
                path.close();
                if let Ok(path) = path.build() {
                    let color = if enabled {
                        style.arrow
                    } else {
                        style.arrow_disabled
                    };
                    window.paint_path(path, color);
                }
            }
        }
    }

    /// The pointer on the bar: presses, the thumb's drag and its hover.
    fn listen(&self, bar: BarLayout, frame: &BarFrame, hitbox: Hitbox, window: &mut Window) {
        let vertical = self.axis == Axis::Vertical;
        let origin = frame.bounds.origin;
        let along = move |p: Point<Pixels>| {
            f32::from(if vertical {
                p.y - origin.y
            } else {
                p.x - origin.x
            })
        };
        let step = f32::from(frame.m.px(self.style.step));
        let hover_matters = self.style.thumb_hover != self.style.thumb_color;
        let target = self.target.clone();
        let state = frame.state.clone();
        let down_hitbox = hitbox.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || e.button != MouseButton::Left
                || !down_hitbox.is_hovered(window)
            {
                return;
            }
            let Some(press) = press_at(&bar, along(e.position)) else {
                return;
            };
            cx.stop_propagation();
            match press {
                Press::Thumb(grab) => {
                    state.borrow_mut().grab = Some(grab);
                    window.capture_pointer(down_hitbox.id);
                }
                Press::PageBack | Press::PageForward | Press::StepBack | Press::StepForward => {
                    scroll_by(target.as_ref(), vertical, press, step);
                }
            }
            window.refresh();
        });
        let target = self.target.clone();
        let state = frame.state.clone();
        let move_hitbox = hitbox.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, _| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let grab = state.borrow().grab;
            if let Some(grab) = grab {
                if e.pressed_button != Some(MouseButton::Left) {
                    state.borrow_mut().grab = None;
                    window.refresh();
                    return;
                }
                if let Some((_, thumb)) = bar.thumb {
                    let (track_start, track_length) = bar.track();
                    let to = drag_offset(
                        along(e.position),
                        grab,
                        track_start,
                        track_length,
                        thumb,
                        bar.max,
                    );
                    set_scrolled(target.as_ref(), vertical, to);
                    window.refresh();
                }
                return;
            }
            if hover_matters {
                let over = move_hitbox.is_hovered(window)
                    && matches!(press_at(&bar, along(e.position)), Some(Press::Thumb(_)));
                let changed = state.borrow().over_thumb != over;
                if changed {
                    state.borrow_mut().over_thumb = over;
                    window.refresh();
                }
            }
        });
        let state = frame.state.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble
                && e.button == MouseButton::Left
                && state.borrow_mut().grab.take().is_some()
            {
                window.refresh();
            }
        });
    }
}

/// Scrolls `target` along one axis to `scrolled` (zero or positive), keeping the other.
fn set_scrolled(target: &dyn ScrollTarget, vertical: bool, scrolled: f32) {
    let offset = target.offset();
    let to = px(-scrolled);
    target.set_offset(if vertical {
        point(offset.x, to)
    } else {
        point(to, offset.y)
    });
}

/// One page (seven eighths of the viewport) or one `step` of `press` along one axis of
/// `target`, within its range.
fn scroll_by(target: &dyn ScrollTarget, vertical: bool, press: Press, step: f32) {
    let (offset, max, view) = (target.offset(), target.max_offset(), target.viewport().size);
    let (offset, max, view) = if vertical {
        (offset.y, max.y, view.height)
    } else {
        (offset.x, max.x, view.width)
    };
    let page = (f32::from(view) * 0.875).max(1.0);
    let delta = match press {
        Press::PageBack => -page,
        Press::PageForward => page,
        Press::StepBack => -step,
        Press::StepForward => step,
        Press::Thumb(_) => return,
    };
    let scrolled = (-f32::from(offset) + delta).clamp(0.0, f32::from(max).max(0.0));
    set_scrolled(target, vertical, scrolled);
}
