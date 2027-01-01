//! What is laid flat ([`crate::flat`]), drawn by the library's flow: it asks for the parts in view,
//! and only for them, once it knows its place.
//!
//! **What comes first.** What is in view, from the part that the view stays at. A part that waits for
//! its turn is left to a later frame by the library too, which keeps its place. What is out of view is
//! the part where the focus is, of which there is the way to that alone when all of it is too much, and
//! what assistive technology may read past the edges, which is there only as a whole. Neither takes
//! what something in view needs ([`super::fill`]).

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::view::kind::Kind;
use geppui::{
    Accessible, AutomationId, Flow, FlowPart, FlowParts, GroupKey, PartKey, ScrollTarget, TabWay,
};
use gpui::{
    AnyElement, App, Axis, Div, FocusHandle, IntoElement, ParentElement, Role, SharedString,
    Stateful, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::fill::VIEW_COST;
use super::order::Within;
use super::turn::Turn;
use super::{BAR, Drawn, InView, Pen, Shows, cost, ends, id, place, shows, stack, tabs, written};
use crate::flat::{self, Laid};
use crate::kept::Bar;
use crate::prepared::{Piece, What, Worded};

/// Why a part is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// It is in view.
    Seen,
    /// The focus is in it.
    Held,
    /// It is past an edge of the view.
    Past,
}

/// One thing that is laid flat, in one draw.
pub(crate) struct Flowing {
    pub(crate) laid: Rc<Laid>,
    /// The id of what scrolls.
    within: SharedString,
    /// What is drawn of it, in the order of a frame.
    asks: Within,
    /// The part where the focus is.
    held: Option<usize>,
    /// Whether the view ended in it, and whether a sign says so.
    ended: Cell<(bool, bool)>,
}

/// The parts, as the library asks for them.
struct Parts {
    own: Flowing,
    area: Rc<dyn InView>,
    /// Whether Tab passes over all of them, built or not.
    locked: bool,
}

impl FlowParts for Parts {
    fn count(&self) -> usize {
        self.own.laid.count()
    }

    fn key(&self, index: usize) -> PartKey {
        self.own.laid.part(index).key()
    }

    fn height(&self, index: usize, width: f32) -> f32 {
        #[cfg(test)]
        self.own.laid.asked.update(|own| own + 1);
        self.own.laid.part(index).height(width)
    }

    fn render(&self, part: &FlowPart, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let why = if part.in_view {
            Why::Seen
        } else if self.own.held == Some(part.index) {
            Why::Held
        } else {
            Why::Past
        };
        self.area.part(&self.own, part.index, why, window, cx)
    }

    fn revision(&self) -> u64 {
        self.own.laid.revision
    }

    fn stop(&self, among: Range<usize>, way: TabWay) -> Option<usize> {
        let stop = self.own.laid.stop(among, way);
        stop.filter(|_| !self.locked)
    }

    fn focus(
        &self,
        index: usize,
        way: TabWay,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<FocusHandle> {
        self.area.stop(&self.own.laid, index, way, window, cx)
    }

    fn groups(&self, index: usize) -> Vec<GroupKey> {
        self.own.laid.tabs_of(index)
    }

    fn group(&self, group: GroupKey, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.area.tab(&self.own.laid, group, window, cx)
    }
}

/// What scrolls by `bar`, the `scroll` that is given or the whole area, laid flat: as high as the
/// place that it is in, and with no keys yet. Its bar `shows` or not.
pub(crate) fn flow(
    scroll: Option<&Arc<Piece>>,
    bar: &Bar,
    shows: bool,
    pen: &mut Pen<'_>,
) -> Option<Flow> {
    let tree = pen.tree?;
    let css = pen.look.metrics.px(1.0);
    let (kept, scrolls) = (&*pen.kept, scroll.map(|own| &**own));
    let is_new = Cell::new(false);
    let (state, laid) = bar.flat(css, pen.laid, || {
        is_new.set(true);
        kept.now(Some(tree), pen.values, |now| {
            Laid::new(tree, scrolls, now, pen.laid)
        })
    });
    if is_new.get() {
        // The view ends in none of these: a person comes to all of each by scrolling.
        laid.written().for_each(|own| pen.text_ends(&own, false));
    }
    pen.fill.takes(pen.kept.blocks_given());
    if bar.moves(state.scroll_top()) {
        pen.fill.moved();
    }
    // What the focus is in, from what is laid flat on.
    let way = &pen.way.nodes[..];
    let inside = match scroll {
        Some(scroll) => {
            let at = way.iter().position(|own| Arc::ptr_eq(own, scroll));
            at.map_or(&[][..], |at| &way[at + 1..])
        }
        None => way,
    };
    let within = scroll.map_or_else(|| pen.within.clone(), |own| id(own));
    let block = pen.way.block.as_ref().map_or(0, |(_, part)| *part);
    let own = Flowing {
        asks: scroll.map_or_else(Within::default, |own| Within::of(tree, own)),
        held: laid.index_of(inside).map(|at| match laid.block(at) {
            Some(_) => (at + block).min(laid.count() - 1),
            None => at,
        }),
        laid,
        within: within.clone(),
        ended: Cell::default(),
    };
    // A reading goes on over the edge of the view, as far as it is high.
    let overscan = if pen.window.is_a11y_active() {
        let seen = state.viewport().size.height;
        let window = pen.window.viewport_size().height;
        // It has no place before its first draw.
        (if seen > px(0.0) { seen } else { window }) / css
    } else {
        0.0
    };
    let held = own.held;
    let parts = Parts {
        own,
        area: pen.area.clone(),
        locked: pen.locked,
    };
    let flow = geppui::flow(within, &state, Rc::new(parts))
        .gutter(BAR.0, BAR.1)
        .when(!shows, |flow| flow.auto_gutter())
        .holds(held)
        .overscan(overscan);
    Some(flow)
}

/// What is drawn of part `index` of `own`, with the space around it; none when it waits for a later
/// frame, when the view ends before it, or when its tree is gone.
pub(crate) fn part(own: &Flowing, index: usize, why: Why, pen: &mut Pen<'_>) -> Option<AnyElement> {
    let part = own.laid.part(index);
    let node = own.laid.node(part)?;
    let text = match own.laid.block(index) {
        Some(part) => Some((pen.kept.text_of(&node, pen.values)?, part)),
        None => None,
    };
    let text = text.as_ref().map(|(text, part)| (text, *part));
    let is_on_way = match text {
        Some((_, part)) => pen.is_in(&node) == Some(part),
        None => pen.is_on_way(&node),
    };
    pen.within = own.within.clone();
    pen.fill.goes_into(own.asks);
    let (mut over, mut said) = own.ended.get();
    let (again, new) = match (why, text) {
        (Why::Seen, _) => (0, 0),
        (_, Some(text)) => written::price(&node, text, pen).both(),
        (_, None) => price(&node, pen),
    };
    if why != Why::Seen {
        over |= !pen.fill.is_paid_past(again, new);
        // The sign is in view, or nowhere.
        said |= over;
    }
    (pen.over, pen.said_more) = (over, said);
    let is_end = over && !said;
    if over && !is_end && (why == Why::Past || !is_on_way) {
        return None;
    }
    pen.in_view = why == Why::Seen;
    pen.fill.goes_past(!pen.in_view);
    let drawn = match text {
        Some(text) => written::block(&node, text, pen),
        None => {
            pen.part = cost::PART;
            content(&node, pen)
        }
    };
    pen.fill.goes_past(false);
    if why == Why::Seen {
        // Nothing is there of a part that waits: the next one says that the view ends.
        let waits = matches!(drawn, Shows::Waits);
        own.ended.set((pen.over, pen.said_more && !waits));
    } else if !over {
        pen.fill.drew_past(again);
    }
    let drawn = match drawn {
        Shows::This(drawn) => Some(drawn.element),
        Shows::Nothing => None,
        Shows::Waits => return None,
    };
    // The sign that stands for the titles stands for this too.
    let empty = own.laid.empty_tab(part).filter(|_| !pen.over);
    let empty = empty.map(|tab| panel(&tab, pen));
    let m = pen.look.metrics;
    let mut around = div()
        .w_full()
        .flex()
        .flex_col()
        .pt(m.px(part.above))
        .pb(m.px(part.below))
        .px(m.px(part.side))
        .children(drawn)
        .children(empty);
    if is_end {
        // The sign alone is there, and what scrolls is as long as with all of it.
        around = around.min_h(m.px(part.height(pen.width())));
    }
    around.style().align_items = Some(stack::items(part.align));
    Some(around.into_any_element())
}

/// The titles of `node`, when it is a `tabs`: what is in the open one is parts of its own.
fn titles_of(node: &Piece) -> Option<&Worded> {
    match node.what() {
        What::Tabs { label, .. } if flat::is_titles(node) => Some(label),
        _ => None,
    }
}

/// What `node` costs as a part, drawn again and of what is for what is new ([`cost::whole`]).
fn price(node: &Arc<Piece>, pen: &Pen<'_>) -> (usize, usize) {
    let (again, new) = match titles_of(node) {
        Some(_) => cost::alone(node, pen),
        None => cost::whole(node, VIEW_COST, pen),
    };
    let place = if new > 0 { cost::PART } else { 0 };
    (cost::PART + again, new + place)
}

/// What is drawn of `node` as a part.
fn content(node: &Arc<Piece>, pen: &mut Pen<'_>) -> Shows {
    let Some(label) = titles_of(node) else {
        return shows(node, Axis::Vertical, pen);
    };
    match pen.turn(node) {
        Turn::Drawn | Turn::Bare => {
            let titles = tabs::titles(node, label, pen);
            titles.map_or(Shows::Nothing, |own| {
                Shows::This(Drawn::whole(own.element, px(0.0)))
            })
        }
        Turn::Letters => Shows::This(place::letters(node, Axis::Vertical, pen)),
        Turn::Waits => Shows::Waits,
        Turn::Over => ends(pen),
    }
}

/// Builds part `index` of `laid` for its focuses alone, before it is drawn. A block of a written text has
/// none of a node.
pub(crate) fn build(laid: &Laid, index: usize, pen: &mut Pen<'_>) {
    pen.in_view = false;
    let is_block = laid.block(index).is_some();
    if let Some(node) = laid.node(laid.part(index)).filter(|_| !is_block) {
        drop(content(&node, pen));
    }
}

/// What an open tab holds, for assistive technology: a panel with the name of the tab.
pub(crate) fn panel(tab: &Piece, pen: &Pen<'_>) -> Stateful<Div> {
    let name = match tab.what() {
        What::Tab { label } => pen.name(label, Kind::Tab),
        _ => SharedString::default(),
    };
    div()
        .automation_id(id(tab))
        .accessible(Role::TabPanel, name)
}
