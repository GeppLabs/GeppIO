//! What puts nodes in their places: columns, rows, scrolls and the lines between parts.
//!
//! **Room.** In a column that is lower than what it holds, a scroll or a list gives way and the rest
//! keeps its height. So that nothing is drawn over what comes after it, what holds one gives way
//! only down to the heights of the rest and [`least_of`] what scrolls; an area that has less room
//! than that scrolls by itself. The heights are known before the layout, but those that depend on a
//! width: the last draw saw them ([`crate::kept::Kept::height`]), and a draw that sees another asks
//! for one more.

use std::sync::Arc;

use geppio_plugin_api::view::Stack;
use geppio_plugin_api::view::kind::{Align, Justify, Kind};
use geppui::focus::ControlFocus;
use geppui::{part_ids, scroll_area};
use gpui::{
    AlignItems, AnyElement, Axis, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels,
    Role, Styled, div, prelude::FluentBuilder, px,
};

use super::width::Together;
use super::{BAR, Drawn, Pen, Scroller, flow, id, piece, placed, ring, width};
use crate::look::{RING, ROW};
use crate::prepared::Piece;

/// Something that scrolls has room for so many rows of a list, or for all that it holds.
const LEAST_ROWS: usize = 2;

/// What is drawn of the children that show.
pub(super) struct Children {
    pub(super) elements: Vec<AnyElement>,
    /// Whether any gives way: what they are in then does too.
    pub(super) yields: bool,
    /// The least height of each.
    leasts: Vec<Pixels>,
    /// How they stand beside others in a row.
    pub(super) breadths: Together,
}

impl Children {
    /// The least height of them all, one under the other.
    pub(super) fn under_each_other(&self, gap: Pixels) -> Pixels {
        let gaps = self.leasts.len().saturating_sub(1) as f32;
        self.leasts.iter().fold(gap * gaps, |sum, own| sum + *own)
    }

    /// The same, side by side.
    fn beside_each_other(&self) -> Pixels {
        self.leasts.iter().fold(px(0.0), |most, own| most.max(*own))
    }
}

/// The children of `own` that show, in a stack that goes `along`.
pub(super) fn children(own: &Piece, along: Axis, pen: &mut Pen<'_>) -> Children {
    let count = own.children().len();
    let mut all = Children {
        elements: Vec::with_capacity(count),
        yields: false,
        leasts: Vec::with_capacity(count),
        breadths: Together::NONE,
    };
    // What is a part where the column is laid flat has the ids of one here too: what the library keeps
    // by them, an open menu for one, is there still when that changes with the next tree.
    let parts = own.is_flat() || matches!(own.kind(), Kind::Scroll | Kind::Tab);
    for child in own.children() {
        if let Some(drawn) = piece(child, along, pen) {
            all.yields |= drawn.yields;
            all.leasts.push(drawn.least);
            all.breadths = all.breadths.and(drawn.breadth);
            all.elements.push(if parts && !child.is_flat() {
                part_ids(child.space(), drawn.element).into_any_element()
            } else {
                drawn.element
            });
        }
    }
    all
}

/// `column` and `row`: the children one after the other `direction`. It answers nothing and says
/// nothing, so it has no id; a test finds its box by that of the node.
pub(super) fn stack(
    own: &Arc<Piece>,
    style: &Stack,
    direction: Axis,
    along: Axis,
    pen: &mut Pen<'_>,
) -> Drawn {
    let m = pen.look.metrics;
    let gap = m.px(style.gap.pixels() as f32);
    let padding = m.px(style.padding.pixels() as f32);
    let children = children(own, direction, pen);
    let inside = match direction {
        Axis::Vertical => children.under_each_other(gap),
        Axis::Horizontal => children.beside_each_other(),
    };
    let (yields, mut least) = (children.yields, inside + padding * 2.0);
    let breadth = children.breadths.stack(style, direction, m.px(1.0));
    // How many lines there are depends on the width.
    let lines = (style.wrap && pen.beside).then(|| {
        let height = pen.kept.height(own.id(), least);
        least = height.get();
        (height, children.leasts)
    });
    let element = placed(div(), along, yields.then_some(least), style.grow);
    let element = breadth
        .holds(element, along)
        .debug_selector(|| own.id().to_string())
        .flex()
        .when(direction == Axis::Vertical, |el| el.flex_col())
        .when(style.wrap, |el| el.flex_wrap())
        .gap(gap)
        .p(padding)
        .when_some(lines, |el, (height, leasts)| {
            el.on_children_prepainted(move |bounds, window, _| {
                let now = in_lines(&bounds, &leasts, gap) + padding * 2.0;
                if height.replace(now) != now {
                    window.request_animation_frame();
                }
            })
        })
        .children(children.elements);
    let element = match style.justify {
        Justify::Start => element.justify_start(),
        Justify::Center => element.justify_center(),
        Justify::End => element.justify_end(),
        Justify::Between => element.justify_between(),
    };
    let mut element = element;
    element.style().align_items = Some(items(style.align));
    Drawn {
        yields,
        ..Drawn::whole(element, least).beside(breadth)
    }
}

/// Where a stack puts what does not take all the room across it.
pub(super) fn items(align: Align) -> AlignItems {
    match align {
        Align::Start => AlignItems::FlexStart,
        Align::Center => AlignItems::Center,
        Align::End => AlignItems::FlexEnd,
        Align::Stretch => AlignItems::Stretch,
    }
}

/// The least height of what is laid out at `bounds`, in lines from start to end: the highest of
/// each line. One begins another line when it is under all of the line before, or left of the last
/// one.
fn in_lines(bounds: &[Bounds<Pixels>], leasts: &[Pixels], gap: Pixels) -> Pixels {
    let half = px(0.5);
    let (mut above, mut line) = (px(0.0), px(0.0));
    let mut before: Option<(Pixels, Pixels, Pixels)> = None;
    for (own, least) in std::iter::zip(bounds, leasts) {
        let (mut top, mut bottom) = (own.top(), own.bottom());
        if let Some((highest, lowest, left)) = before {
            // One without a height ends where it starts.
            let under = top > lowest + half || (top > lowest - half && lowest > highest + half);
            if under || own.left() < left {
                above += line + gap;
                line = px(0.0);
            } else {
                (top, bottom) = (top.min(highest), bottom.max(lowest));
            }
        }
        line = line.max(*least);
        before = Some((top, bottom, own.left()));
    }
    above + line
}

/// The least height of something that scrolls `inside`: two rows of a list, or all of it.
pub(super) fn least_of(inside: Pixels, pen: &Pen<'_>) -> Pixels {
    pen.look.metrics.px(ROW * LEAST_ROWS as f32).min(inside)
}

/// `scroll`: a column as high as what it holds, up to the room there is; past it, it scrolls. One that
/// holds much is laid flat ([`crate::flat`]). What scrolls reaches past its place at each side, by as
/// much as it keeps free inside: what it holds is where the place is, and nothing cuts the ring of a
/// control at its edge.
pub(super) fn scroll(own: &Arc<Piece>, along: Axis, pen: &mut Pen<'_>) -> Option<Drawn> {
    let same = own.same()?;
    let bar = pen.kept.scroll(same);
    let focus = pen.focus(same, None);
    let keys = focus.is_focused(pen.window) && pen.window.last_input_was_keyboard();
    let stop = ControlFocus::from(focus).tab_stop(!pen.aside);
    let name = pen.kind(Kind::Scroll);
    // The last draw saw how high all of it is; the bar goes by that draw too.
    let held = pen.kept.height(own.id(), px(0.0));
    let most = least_of(px(f32::MAX), pen);
    let free = pen.look.metrics.px(RING);
    let least = most.min(held.get());
    let (contents, area) = (pen.stay.0, pen.place.clone());
    let shows = bar.draw(pen.stay);
    let is_flat = own.is_long();
    let inside = if is_flat {
        let flow = flow::flow(Some(own), &bar, shows, pen)?;
        Scroller::Flat(flow.keyboard(stop, Role::ScrollView, name))
    } else {
        let beside = std::mem::replace(&mut pen.beside, false);
        let children = children(own, Axis::Vertical, pen);
        pen.beside = beside;
        let held = held.clone();
        let content = div()
            .flex()
            .flex_col()
            .p(free)
            .on_children_prepainted(move |bounds, _, _| held.set(from_first_to_last(&bounds)))
            .children(children.elements);
        let whole = scroll_area(id(own), bar.whole(pen.look.metrics.px(1.0)))
            .when(!shows, |scrolls| scrolls.auto_gutter())
            .gutter(BAR.0, BAR.1)
            .keyboard(stop, Role::ScrollView, name);
        Scroller::Whole(whole.child(content))
    };
    let scroller = div()
        .relative()
        .flex_auto()
        .min_h_0()
        .m(-free)
        .child(inside)
        .children(keys.then(|| ring(pen.look)));
    let element = placed(div(), along, Some(least), false)
        .flex()
        .flex_col()
        .on_children_prepainted(move |_, window, _| {
            let another_bar = bar.laid_out((contents, area.bounds().size)) != shows;
            if is_flat {
                held.set((bar.height() - free * 2.0).max(px(0.0)));
            }
            if another_bar || most.min(held.get()) != least {
                window.request_animation_frame();
            }
        })
        .child(scroller);
    Some(Drawn {
        yields: true,
        ..Drawn::whole(element, least)
    })
}

/// How high what is laid out at `bounds` is, one under the other.
fn from_first_to_last(bounds: &[Bounds<Pixels>]) -> Pixels {
    let ends = bounds.first().zip(bounds.last());
    ends.map_or(px(0.0), |(first, last)| last.bottom() - first.top())
}

/// `divider`: a line across the stack it is in.
pub(super) fn divider(own: &Piece, along: Axis, pen: &mut Pen<'_>) -> Drawn {
    let line = pen.look.metrics.border(1.0);
    let element = div().flex_none().bg(pen.look.theme.border);
    let drawn = match along {
        Axis::Vertical => Drawn::whole(element.h(line).w_full(), line),
        Axis::Horizontal => Drawn::whole(element.w(line).self_stretch(), px(0.0)),
    };
    drawn.beside(width::of(own, pen))
}
