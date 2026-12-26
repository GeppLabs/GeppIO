//! What is laid flat ([`crate::flat`]), drawn by the library's flow: it asks for the parts in view,
//! and only for them, once it knows its place.
//!
//! **Who pays first.** What is in view, from the part that the view stays at. What is out of view is
//! the part where the focus is, of which there is the way to that alone when there is no more left,
//! and what assistive technology may read past the edges, which is there only when it is paid for as
//! a whole. Neither takes what something in view needs, here or in what is drawn after it: that has
//! what it paid in the last draw, and where that turns out to be too little another draw has nothing
//! out of view ([`cost::Purse::asks`]).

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

use super::{BAR, InView, Pen, cost, id, paid, piece, stack, tabs};
use crate::flat::{self, Laid, Now};
use crate::kept::Bar;
use crate::prepared::{Piece, Same, What, Worded};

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
    /// The part where the focus is.
    held: Option<usize>,
    /// What is in view of it was more than was left, and a sign says so.
    spent: Cell<bool>,
    /// What the last draw paid for what was in view of it: this one sees to it that there is as much
    /// left for it.
    promised: Cell<usize>,
    /// What this draw pays for that, for the next one.
    paid: Rc<Cell<usize>>,
}

/// The parts, as the library asks for them.
struct Parts {
    own: Flowing,
    area: Rc<dyn InView>,
}

impl FlowParts for Parts {
    fn count(&self) -> usize {
        self.own.laid.count()
    }

    fn key(&self, index: usize) -> PartKey {
        self.own.laid.part(index).key()
    }

    fn height(&self, index: usize, width: f32) -> f32 {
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
        self.own.laid.contents
    }

    fn stop(&self, among: Range<usize>, way: TabWay) -> Option<usize> {
        self.own.laid.stop(among, way)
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
    let (state, laid) = bar.flat(css, pen.stay.0, || {
        let chosen = |same: &Same| pen.kept.chosen(same).cloned();
        let now = Now {
            values: pen.values,
            chosen: &chosen,
        };
        Laid::new(tree, scroll.map(|own| &**own), now, pen.stay.0)
    });
    // What the focus is in, from what is laid flat on.
    let inside = match scroll {
        Some(scroll) => {
            let mut way = pen.way.iter();
            let at = way.position(|own| Arc::ptr_eq(own, scroll));
            at.map_or(&[][..], |at| &pen.way[at + 1..])
        }
        None => pen.way,
    };
    let within = scroll.map_or_else(|| pen.within.clone(), |own| id(own));
    let last = bar.paid();
    let promised = last.replace(0);
    pen.purse.promised += promised;
    let own = Flowing {
        held: laid.index_of(inside),
        laid,
        within: within.clone(),
        spent: Cell::new(false),
        promised: Cell::new(promised),
        paid: last,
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
    };
    let flow = geppui::flow(within, &state, Rc::new(parts))
        .gutter(BAR.0, BAR.1)
        .when(!shows, |flow| flow.auto_gutter())
        .holds(held)
        .overscan(overscan);
    Some(flow)
}

/// What is drawn of part `index` of `own`, with the space around it; none when there is nothing left
/// for it, or its tree is gone.
pub(crate) fn part(own: &Flowing, index: usize, why: Why, pen: &mut Pen<'_>) -> Option<AnyElement> {
    let part = own.laid.part(index);
    let node = own.laid.node(part)?;
    pen.within = own.within.clone();
    // Its turn came: what was kept for it is its own now.
    pen.purse.promised = pen.purse.promised.saturating_sub(own.promised.take());
    let mut spent = own.spent.get();
    if why != Why::Seen {
        let most = pen.purse.for_the_rest();
        if price(&node, most, pen) > most {
            pen.purse.refuse_past();
            spent = true;
        }
    }
    if spent && (why == Why::Past || !pen.is_on_way(&node)) {
        return None;
    }
    (pen.spent, pen.said_more) = (spent, spent);
    let before = pen.purse.left;
    pen.pay(cost::PART);
    let drawn = content(&node, pen);
    let paid = before - pen.purse.left;
    if why == Why::Seen {
        own.spent.set(pen.spent);
        own.paid.update(|all| all + paid);
        pen.purse.drew_in_view(pen.spent);
    } else {
        pen.purse.drew_past(paid);
    }
    // The sign that stands for the titles stands for this too.
    let empty = own.laid.empty_tab(part).filter(|_| !pen.spent);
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

/// What `node` costs as a part, as far as it is no more than `most`.
fn price(node: &Piece, most: usize, pen: &Pen<'_>) -> usize {
    let own = match titles_of(node) {
        Some(_) => cost::of(node, pen),
        None => cost::whole(node, most, pen),
    };
    cost::PART + own
}

/// What is drawn of `node` as a part.
fn content(node: &Arc<Piece>, pen: &mut Pen<'_>) -> Option<AnyElement> {
    let Some(label) = titles_of(node) else {
        return piece(node, Axis::Vertical, pen).map(|own| own.element);
    };
    match paid(node, pen) {
        Ok(()) => tabs::titles(node, label, pen).map(|own| own.element),
        Err(instead) => instead.map(|own| own.element),
    }
}

/// Builds part `index` of `laid` for its focuses alone, before it is drawn.
pub(crate) fn build(laid: &Laid, index: usize, pen: &mut Pen<'_>) {
    if let Some(node) = laid.node(laid.part(index)) {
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
