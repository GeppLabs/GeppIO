//! Vertical scroll area with a custom scrollbar: a stable gutter (15px by
//! default), a 5px pill thumb (text at 18%; minimum 28px) and end arrow buttons (15×9px
//! with a 5×3px triangle; 14%, cannot scroll 8%).
//! [`ScrollArea::thin`] gives the thin Windows scrollbar used by widget
//! contents: a 10px track that takes space only while the content overflows, a 6px thumb
//! and end arrows; [`ScrollArea::auto_gutter`] gives the custom bar the same behaviour
//! (`overflow: auto`). [`ScrollArea::both_axes`] scrolls horizontally too, with the same thin
//! bars on the right and bottom edges.
//!
//! The bars are the shared [`crate::scrollbar`](mod@crate::scrollbar): a thumb can be dragged, a press on the track
//! scrolls a page and a press on an arrow a step.
use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, point,
    prelude::FluentBuilder, px,
};

use crate::keymap::controls::scroll_area as scroll_keys;
pub use crate::scrollbar::thumb_geometry;
use crate::scrollbar::{ScrollTarget, ScrollbarStyle, scrollbar};
use crate::{Accessible, metrics};

/// A scroll area with a custom scrollbar; build it with [`scroll_area`].
#[derive(IntoElement)]
pub struct ScrollArea {
    id: SharedString,
    handle: ScrollHandle,
    gutter: f32,
    thumb: f32,
    arrows: bool,
    thin: bool,
    /// The classic bar takes its gutter only while the content overflows (`overflow: auto`).
    auto: bool,
    both: bool,
    /// Sized by its content up to this height (a dialog) instead of filling its parent.
    max_height: Option<Pixels>,
    /// Bars decided from known sizes (vertical, horizontal); otherwise from the last frame.
    bars: Option<(bool, bool)>,
    /// Keeps the offset but takes no wheel or drag (inert content while editing).
    locked: bool,
    /// A focusable scroller (`tabIndex=0`) that scrolls by keyboard, with its role and name.
    keyboard: Option<(FocusHandle, gpui::Role, SharedString)>,
    children: Vec<AnyElement>,
}

/// A scroll area; keep `handle` in the owning view so the offset survives frames.
pub fn scroll_area(id: impl Into<SharedString>, handle: &ScrollHandle) -> ScrollArea {
    ScrollArea {
        id: id.into(),
        handle: handle.clone(),
        gutter: 15.0,
        thumb: 5.0,
        arrows: true,
        thin: false,
        auto: false,
        both: false,
        max_height: None,
        bars: None,
        locked: false,
        keyboard: None,
        children: Vec::new(),
    }
}

/// One keyboard scroll of a focused scroller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollKey {
    /// One step up.
    Up,
    /// One step down.
    Down,
    /// One step left.
    Left,
    /// One step right.
    Right,
    /// One page up.
    PageUp,
    /// One page down.
    PageDown,
    /// To the top.
    Top,
    /// To the bottom.
    Bottom,
}

/// Keyboard scrolling of a focused scroller: a step moves `step` pixels, a page 87.5% of
/// the viewport, the ends go to the ends. Returns the new offset (`ScrollHandle` offsets
/// are zero or negative).
pub fn keyboard_offset(
    key: ScrollKey,
    offset: (f32, f32),
    max: (f32, f32),
    viewport: (f32, f32),
    step: f32,
) -> (f32, f32) {
    let page = (viewport.1 * 0.875).max(1.0);
    let (x, y) = offset;
    let next = match key {
        ScrollKey::Up => (x, y + step),
        ScrollKey::Down => (x, y - step),
        ScrollKey::Left => (x + step, y),
        ScrollKey::Right => (x - step, y),
        ScrollKey::PageUp => (x, y + page),
        ScrollKey::PageDown => (x, y - page),
        ScrollKey::Top => (x, 0.0),
        ScrollKey::Bottom => (x, -max.1),
    };
    (next.0.clamp(-max.0, 0.0), next.1.clamp(-max.1, 0.0))
}

impl ScrollArea {
    /// Gutter width and visible thumb width in CSS pixels.
    pub fn gutter(mut self, gutter: f32, thumb: f32) -> Self {
        self.gutter = gutter;
        self.thumb = thumb;
        self
    }
    /// Whether the bar has its end arrow buttons (on by default).
    pub fn arrows(mut self, arrows: bool) -> Self {
        self.arrows = arrows;
        self
    }
    /// The custom bar of an `overflow: auto` box: no gutter and no bar until the content
    /// overflows (read from the previous frame).
    pub fn auto_gutter(mut self) -> Self {
        self.auto = true;
        self
    }
    /// Takes its content's height up to `height` (CSS px are the caller's: pass device
    /// pixels already scaled) and scrolls beyond it, as a `max-height` box does.
    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = Some(height);
        self
    }
    /// The thin platform scrollbar (widget contents).
    pub fn thin(mut self) -> Self {
        self.thin = true;
        self.gutter = 10.0;
        self.thumb = 6.0;
        self
    }
    /// Keeps the current offset and bars but ignores the wheel (`inert` content).
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }
    /// Makes the scroller a tab stop that scrolls by keyboard (`tabIndex=0` on a scrolling
    /// element), exposed with `role` and `label`.
    pub fn keyboard(
        mut self,
        focus: &FocusHandle,
        role: gpui::Role,
        label: impl Into<SharedString>,
    ) -> Self {
        self.keyboard = Some((focus.clone(), role, label.into()));
        self
    }
    /// Thin bars on both axes for `content` inside a `viewport` (CSS pixels, width and
    /// height). The bars follow [`bars_needed`], so content that fits exactly never shows one.
    pub fn both_axes(mut self, content: (f32, f32), viewport: (f32, f32)) -> Self {
        self = self.thin();
        self.both = true;
        self.bars = Some(bars_needed(content, viewport, self.gutter));
        self
    }
}

/// Which classic scrollbars a box shows (vertical, horizontal): an
/// axis overflows the full viewport, or overflows what is left once the other bar takes
/// its gutter.
pub fn bars_needed(content: (f32, f32), viewport: (f32, f32), gutter: f32) -> (bool, bool) {
    const EPSILON: f32 = 0.5;
    let (mut vertical, mut horizontal) = (
        content.1 > viewport.1 + EPSILON,
        content.0 > viewport.0 + EPSILON,
    );
    for _ in 0..2 {
        horizontal |= vertical && content.0 > viewport.0 - gutter + EPSILON;
        vertical |= horizontal && content.1 > viewport.1 - gutter + EPSILON;
    }
    (vertical, horizontal)
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        // The thin platform scrollbar takes space only while the content overflows (read from the
        // previous frame); the sidebar gutter is stable.
        let (reserve, reserve_x) = self.bars.unwrap_or((
            !(self.thin || self.auto) || f32::from(self.handle.max_offset().y) > 0.5,
            false,
        ));
        let mut style = if self.thin {
            ScrollbarStyle::thin(&t)
        } else {
            ScrollbarStyle::classic(&t)
        };
        style.gutter = self.gutter;
        style.thumb = self.thumb;
        style.only_when_scrollable = self.thin || self.auto;
        if !self.arrows {
            style.arrows = None;
        }
        let target: Rc<dyn ScrollTarget> = Rc::new(self.handle.clone());
        // Decided bars draw only where a gutter was reserved; the corner is the other bar's.
        let gutter = f32::from(m.px(self.gutter));
        let (vertical, horizontal) = match self.bars {
            Some((v, h)) => (v, self.both && h),
            None => (true, false),
        };
        let corner = |shown: bool| if shown { gutter } else { 0.0 };
        let bars = [
            vertical.then(|| {
                scrollbar(
                    format!("{}-scrollbar-y", self.id),
                    target.clone(),
                    Axis::Vertical,
                    style,
                )
                .corner(corner(horizontal))
            }),
            horizontal.then(|| {
                scrollbar(
                    format!("{}-scrollbar-x", self.id),
                    target.clone(),
                    Axis::Horizontal,
                    style,
                )
                .corner(corner(vertical))
            }),
        ];
        // The scrolling element is named; its wrapper, which does not scroll, records the
        // bounds.
        let base = crate::automation::name_only(div().id(self.id.clone()), &self.id)
            .when_some(self.keyboard.clone(), |el, (focus, role, label)| {
                let step = f32::from(m.px(40.0));
                let scroller = el
                    .track_focus(&focus.clone().tab_stop(true))
                    .accessible_role(role)
                    .accessible_name(label);
                on_scroll_keys(scroller, &focus, target.clone(), step)
            })
            .when_some(self.max_height, |el, h| el.w_full().max_h(h))
            .when(self.max_height.is_none(), |el| el.size_full())
            .pr(if reserve { m.px(self.gutter) } else { px(0.0) })
            .pb(if reserve_x {
                m.px(self.gutter)
            } else {
                px(0.0)
            });
        let scroller = if self.locked {
            let offset = self.handle.offset();
            base.overflow_hidden().child(
                div()
                    .relative()
                    .left(offset.x)
                    .top(offset.y)
                    .children(self.children),
            )
        } else if self.both {
            base.track_scroll(&self.handle)
                .children(self.children)
                .overflow_scroll()
        } else {
            base.track_scroll(&self.handle)
                .children(self.children)
                .overflow_y_scroll()
        };
        let fit = self.max_height.is_some();
        div()
            .relative()
            .when(fit, |el| el.w_full())
            .when(!fit, |el| el.size_full())
            .child(scroller)
            .children(crate::automation::bounds_probe(self.id.clone()))
            .children(bars.into_iter().flatten())
    }
}

/// Makes `element` scroll `target` with the scroll area's keys
/// ([`crate::keymap::controls::scroll_area`]) while it holds the focus through `focus`: a
/// step moves `step` window pixels, a page seven eighths of the viewport, the ends go to the
/// ends. With the focus on a control inside, the keys go on.
pub fn on_scroll_keys<E: InteractiveElement>(
    element: E,
    focus: &FocusHandle,
    target: Rc<dyn ScrollTarget>,
    step: f32,
) -> E {
    let key = |key: ScrollKey| (focus.clone(), target.clone(), step, key);
    element
        .key_context(scroll_keys::CONTEXT)
        .on_action(scrolls::<scroll_keys::ScrollUp>(key(ScrollKey::Up)))
        .on_action(scrolls::<scroll_keys::ScrollDown>(key(ScrollKey::Down)))
        .on_action(scrolls::<scroll_keys::ScrollLeft>(key(ScrollKey::Left)))
        .on_action(scrolls::<scroll_keys::ScrollRight>(key(ScrollKey::Right)))
        .on_action(scrolls::<scroll_keys::PageUp>(key(ScrollKey::PageUp)))
        .on_action(scrolls::<scroll_keys::PageDown>(key(ScrollKey::PageDown)))
        .on_action(scrolls::<scroll_keys::Top>(key(ScrollKey::Top)))
        .on_action(scrolls::<scroll_keys::Bottom>(key(ScrollKey::Bottom)))
}

/// A scroll key of the scroller focused through `own`: scrolls the target and redraws.
/// With the focus elsewhere (a control inside) the key goes on.
fn scrolls<A: gpui::Action>(
    (own, target, step, key): (FocusHandle, Rc<dyn ScrollTarget>, f32, ScrollKey),
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        if !own.is_focused(window) {
            cx.propagate();
            return;
        }
        let (o, max, view) = (target.offset(), target.max_offset(), target.viewport().size);
        let (x, y) = keyboard_offset(
            key,
            (f32::from(o.x), f32::from(o.y)),
            (f32::from(max.x), f32::from(max.y)),
            (f32::from(view.width), f32::from(view.height)),
            step,
        );
        target.set_offset(point(px(x), px(y)));
        window.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::{ScrollKey, bars_needed, keyboard_offset};

    #[test]
    fn keyboard_scrolls_like_a_focused_scroller() {
        let at = |key, y| keyboard_offset(key, (0.0, y), (0.0, 600.0), (300.0, 400.0), 40.0);
        assert_eq!(at(ScrollKey::Down, 0.0), (0.0, -40.0));
        assert_eq!(at(ScrollKey::Up, 0.0), (0.0, 0.0));
        assert_eq!(at(ScrollKey::PageDown, 0.0), (0.0, -350.0));
        assert_eq!(at(ScrollKey::PageDown, -350.0), (0.0, -600.0));
        assert_eq!(at(ScrollKey::PageUp, -350.0), (0.0, 0.0));
        assert_eq!(at(ScrollKey::Bottom, 0.0), (0.0, -600.0));
        assert_eq!(at(ScrollKey::Top, -600.0), (0.0, 0.0));
    }

    #[test]
    fn bars_appear_only_for_real_overflow() {
        // Exactly fitting content shows nothing (no self-sustaining gutter).
        assert_eq!(
            bars_needed((949.0, 512.0), (949.0, 512.0), 10.0),
            (false, false)
        );
        assert_eq!(
            bars_needed((949.0, 600.0), (949.0, 512.0), 10.0),
            (true, true)
        );
        assert_eq!(
            bars_needed((930.0, 600.0), (949.0, 512.0), 10.0),
            (true, false)
        );
        assert_eq!(
            bars_needed((1200.0, 505.0), (949.0, 512.0), 10.0),
            (true, true)
        );
        assert_eq!(
            bars_needed((1200.0, 400.0), (949.0, 512.0), 10.0),
            (false, true)
        );
    }
}
