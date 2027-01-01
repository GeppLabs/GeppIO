//! Where the focus goes with a draw of the area: where the plugin asked for, on into a row that was
//! not drawn yet, and away from what has it and does not show any more.
//!
//! What is laid flat ([`crate::flat`]) and the rows of lists are drawn after the rest, when they know
//! what is in view. So this has two halves: [`Area::settle`] once the rest is drawn, and
//! [`Area::settle_rows`] and [`Area::laid_out`] for what comes then.

use std::sync::Arc;

use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{NodeKey, Target};
use geppui::{ScrollTo, TabWay, focus, layers};
use gpui::{App, Context, FocusHandle, Pixels, Size, Window, px};

use super::Area;
use crate::draw::{Way, flow};
use crate::flat::{self, Laid, Now};
use crate::kept::Place;
use crate::prepared::{Piece, Prepared, Same, What};

/// The draws after the first one that may still show a node that the focus goes to: its list comes
/// into view in the first, and its row in the next one.
const DRAWS: u8 = 2;

/// A move of the focus that the plugin asked for.
pub(super) struct Asked {
    pub(super) target: Option<Target>,
    /// The act of the person that it answers.
    pub(super) act: u64,
    pub(super) number: u64,
    /// Whether the tree that it was asked for in is still to come.
    pub(super) waits: bool,
    /// Whether a draw since then left that tree waiting: it is not given up meanwhile.
    pub(super) is_held: bool,
}

/// Where the focus is going, or stays until what is in view is drawn.
#[derive(Default)]
pub(super) struct Going {
    /// The node of a row that it goes to once the row is drawn, and for how many more draws. Until
    /// then the list has it.
    to: Option<(Same, u8)>,
    /// What has it and was not drawn yet, though it may be.
    from: Option<Place>,
}

impl Area {
    /// Whether the answer to the act `act` may still move the focus here: the person did nothing
    /// since, the focus did not leave the area, which is not locked, and no layer that keeps the
    /// keyboard is open over it.
    pub(super) fn may_move(&self, act: u64, window: &Window, cx: &App) -> bool {
        let left = self.inside_at == Some(act) && !self.focus.contains_focused(window, cx);
        act == (self.application.last)(cx)
            && !left
            && !self.locked
            && !layers::behind_exclusive(&self.focus, window, cx)
    }

    /// What the draw goes by of where the person is and is to be ([`crate::draw::Way`]).
    pub(super) fn way(&self, window: &Window, cx: &App) -> Way {
        let mut way = Way::default();
        let Some(shown) = &self.shown else {
            return way;
        };
        if let Some(field) = self.kept.is_writing_in(window, cx) {
            way.nodes = shown.way_to(field);
            way.past_the_end = way.nodes.len();
        } else if let Some((same, _)) = self.kept.focused(window) {
            way.nodes = shown.way_to(same);
            if is_laid_flat(shown, &way.nodes) {
                way.past_the_end = way.nodes.len();
            }
        } else if let Some(control) = focus::focused(window, cx).filter(|_| self.inside) {
            // It may be a control of a written text, which is the library's own.
            if let Some(block) = self.kept.text_with(&control) {
                way = way_to_block(shown, block);
            }
        }
        // What is laid flat is built for the focus that comes to it ([`Area::bring`]).
        let asked = self.asked.as_ref().filter(|asked| !asked.waits);
        let asked = asked.and_then(|asked| shown.find(asked.target.as_ref()?)?.same());
        let goes = self.going.to.as_ref().map(|(same, _)| same);
        let goes = asked.or(goes).map(|same| shown.way_to(same));
        way.nodes.extend(goes.into_iter().flatten());
        way
    }

    /// Puts the focus where it belongs once the nodes are drawn, but for what is drawn in view.
    pub(super) fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.going.from = None;
        let shown = self.shown.clone();
        let asked = self.asked.take_if(|asked| !asked.waits);
        if let Some(asked) = asked.filter(|asked| self.may_move(asked.act, window, cx)) {
            self.going.to = None;
            let way = asked.target.zip(shown.as_ref());
            let way = way.and_then(|(target, shown)| self.way_to(&target, shown, window, cx));
            window.focus(&way.unwrap_or_else(|| self.focus.clone()), cx);
            // The nodes were drawn as if the focus were where it was. A frame is asked for: to
            // notify the area while it is drawn would wait for the next thing that happens. One
            // that goes on into a row draws the area by that.
            if self.going.to.is_none() {
                window.request_animation_frame();
            }
            return;
        }
        let Some(shown) = shown else {
            self.going.to = None;
            return;
        };
        self.go_on(&shown, window);
        let Some(lost) = self.kept.lost(window).cloned() else {
            if self.inside && self.kept.focused(window).is_none() {
                self.look_after(window, cx);
            }
            return;
        };
        // Whether it is in view is known when what it is in has its place.
        let list = lost.0.1.list();
        let waits = list.is_some_and(|list| self.kept.way_into_list(list).is_some())
            || is_laid_flat(&shown, &shown.way_to(&lost.0));
        if waits && shown.answers(&lost.0, &self.values) {
            self.going.from = Some(lost);
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// The focus is in the area, on something that is no node: a menu, or a control that Tab came to
    /// and that was to be built. When the frame has it no more, the area takes the focus.
    fn look_after(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (was, area) = (window.focused(cx), self.focus.clone());
        window.defer(cx, move |window, cx| {
            let is_nowhere = window.focused(cx) == was && !area.contains_focused(window, cx);
            if is_nowhere && !layers::behind_exclusive(&area, window, cx) {
                window.focus(&area, cx);
            }
        });
    }

    /// Another draw may show the row that the focus goes into, while its list has it.
    fn go_on(&mut self, shown: &Prepared, window: &Window) {
        let Some((same, left)) = self.going.to.take() else {
            return;
        };
        let waits = self
            .kept
            .focused(window)
            .is_some_and(|(has, _)| has.0 == Kind::List && Some(has.1.key()) == same.1.list());
        if left > 0 && waits && shown.answers(&same, &self.values) {
            self.going.to = Some((same, left - 1));
        }
    }

    /// The focus that a person finds in the node `target`: none when nobody can act on it now, nor on
    /// a control that copies, for the next Enter of a person who writes would put the plugin's text on
    /// the clipboard. For what is in a list it is that of the list, until the row is drawn.
    fn way_to(
        &mut self,
        target: &Target,
        shown: &Arc<Prepared>,
        window: &Window,
        cx: &mut App,
    ) -> Option<FocusHandle> {
        let piece = shown.find(target)?;
        let same = piece.same()?;
        if !shown.answers(same, &self.values) || piece.kind() == Kind::CopyButton {
            return None;
        }
        self.bring(shown, same, window, cx);
        let Some(list) = target.list() else {
            return self.kept.way_in(piece);
        };
        let way = self.kept.way_into_list(list)?;
        match target.row() {
            None => self.kept.go_to_row(list, target.key()),
            Some(row) => {
                self.kept.bring_row(list, row);
                self.going.to = Some((same.clone(), DRAWS));
            }
        }
        Some(way)
    }

    /// Brings the part of something laid flat into view that `same` is in, if it is in one, and
    /// builds it for its focus.
    fn bring(
        &mut self,
        shown: &Prepared,
        same: &Same,
        window: &Window,
        cx: &mut App,
    ) -> Option<()> {
        let way = shown.way_to(same);
        let (bar, inside) = if shown.is_flat() {
            (self.bar.clone(), &way[..])
        } else {
            let at = way.iter().position(|own| own.is_long())?;
            let scroll = way[at].same()?;
            // One that the draw did not come to shows nothing.
            if !self.kept.is_drawn(&(scroll.clone(), None)) {
                return None;
            }
            (self.kept.scroll(scroll), &way[at + 1..])
        };
        let (state, laid) = bar.as_flat()?;
        let index = laid.index_of(inside)?;
        state.scroll_to(index, ScrollTo::Nearest);
        self.build((&laid, index), way, window, cx);
        Some(())
    }

    /// Tab comes to part `index` of what is laid flat, going this way, which was not drawn yet: the
    /// focus that it stops at.
    pub(super) fn stop_in(
        &mut self,
        laid: &Laid,
        index: usize,
        way: TabWay,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<FocusHandle> {
        let stop = self.by_the_tree(|now| laid.stop_in(index, way, now))?;
        if matches!(stop.what(), What::Written { .. }) {
            let text = self.kept.text_of(&stop, &self.values)?.drawn;
            let part = match laid.block(index) {
                Some(part) => part,
                None => text.stop(0..text.count(), way)?,
            };
            self.way = way_to_block(self.shown.as_ref()?, (stop.same()?.clone(), part));
            return text.focus(part, way, window, cx);
        }
        let around = self.shown.as_ref()?.way_to(stop.same()?);
        self.build((laid, index), around, window, cx);
        let focus = self.kept.stop_of(&stop, way)?;
        if way == TabWay::Backward {
            self.go_to_the_end_of(&stop);
        }
        Some(focus)
    }

    /// What `look` finds in the tree as it is now.
    fn by_the_tree<R>(&self, look: impl FnOnce(Now<'_>) -> R) -> R {
        self.kept.now(self.shown.as_deref(), &self.values, look)
    }

    /// Builds, of a part that is drawn later, the `way` to the node in it that the focus goes to: for
    /// that focus, which it has by then. The draw under way draws that much of the part whatever is
    /// left for it, and this takes nothing from that.
    fn build(
        &mut self,
        (laid, index): (&Laid, usize),
        way: Vec<Arc<Piece>>,
        window: &Window,
        cx: &mut App,
    ) {
        self.way = Way {
            past_the_end: way.len(),
            nodes: way,
            block: None,
        };
        let own = std::mem::take(&mut self.fill);
        self.draw(false, window, cx, |pen| flow::build(laid, index, pen));
        self.fill = own;
    }

    /// Coming back to a list, Tab stops first at the last control of the row that its keys are on:
    /// the focus goes there once the row is drawn.
    fn go_to_the_end_of(&mut self, list: &Piece) -> Option<()> {
        if list.kind() != Kind::List {
            return None;
        }
        let chosen = self.kept.chosen(list.same()?)?;
        let mut rows = list.children().iter();
        let row = rows.find(|row| row.key() == Some(chosen))?;
        let last = self.by_the_tree(|now| flat::stop_in(row, TabWay::Backward, now))?;
        self.kept.bring_row(list.key()?, row.key()?);
        self.going.to = Some((last.same()?.clone(), DRAWS));
        Some(())
    }

    /// Puts the focus where it belongs once rows of `list` are drawn, those that `are_there`: a node
    /// that was waited for takes it, and one that is out of view now leaves it to the list.
    pub(super) fn settle_rows(
        &mut self,
        list: &NodeKey,
        are_there: impl Fn(&NodeKey) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let of_list = |same: &Same| same.1.list() == Some(list);
        let arrives = self.going.to.as_ref().filter(|(same, _)| of_list(same));
        let arrives = arrives.and_then(|(same, _)| {
            let shown = self.shown.as_ref()?;
            self.kept.way_in(shown.find(&same.1)?)
        });
        let leaves = self.going.from.take_if(|place| of_list(&place.0));
        let next = arrives.or_else(|| {
            leaves.filter(|place| self.kept.has_left(place, window))?;
            self.kept.way_into_list(list)
        });
        if let Some((same, left)) = &mut self.going.to
            && of_list(same)
            && same.1.row().is_some_and(are_there)
        {
            // Its row came and had no room for it: no other draw has.
            *left = 0;
        }
        if let Some(next) = next {
            self.going.to = None;
            self.hand_over(next, window, cx);
        }
    }

    /// All of the area has its place, and it is of this `size`: the bar goes by that, and what has
    /// the focus and was not drawn, though it could be, gives it to its list or to the area. The
    /// draw went by whether the bar shows and whether there is more than the area has room for.
    pub(super) fn laid_out(
        &mut self,
        size: Size<Pixels>,
        (shows, higher): (bool, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(test)]
        self.told.push(self.fill.told().clone());
        self.lets_go_of_texts(cx);
        if std::mem::replace(&mut self.size, size) != size {
            self.fill.moved();
        }
        if !self.fill.waits() {
            self.next.is_done();
        }
        // Whether it is higher says whether Tab comes to the area, with the bar or without.
        let now = self.bar.laid_out((self.contents, size));
        let mut changes = now != shows || self.bar.is_higher() != higher;
        // The control that copies a text was drawn before it was known where the view ends.
        if self.kept.has_another_end() {
            self.ends += 1;
            changes = true;
        }
        // The row that the focus was to go into was not drawn: its list keeps it, and shows it.
        if changes || self.going.to.is_some() || self.fill.asks() || self.next.is_there() {
            window.request_animation_frame();
        }
        // In a place without room nothing is drawn, and nobody is anywhere.
        let has_room = size.width > px(0.0) && size.height > px(0.0);
        let left = self.going.from.take().filter(|_| has_room);
        if let Some(place) = left.filter(|place| self.kept.has_left(place, window)) {
            let list = place.0.1.list();
            let list = list.and_then(|list| self.kept.way_into_list(list));
            self.hand_over(list.unwrap_or_else(|| self.focus.clone()), window, cx);
        }
    }

    /// The focus goes to `next` after the frame. What had it said so by now, and in one frame only one
    /// thing may. Something else of the frame may take the keyboard until then, as a dialog that
    /// opens does, and keeps it.
    fn hand_over(&self, next: FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
        let (was, area) = (window.focused(cx), self.focus.clone());
        window.defer(cx, move |window, cx| {
            let stays = window.focused(cx) == was;
            if stays && !layers::behind_exclusive(&area, window, cx) {
                window.focus(&next, cx);
            }
        });
    }
}

/// The way to a part of a written text of `shown`, where a control of the library is.
fn way_to_block(shown: &Prepared, block: (Same, usize)) -> Way {
    let nodes = shown.way_to(&block.0);
    Way {
        past_the_end: nodes.len(),
        nodes,
        block: Some(block),
    }
}

/// Whether something in the `way` of a node of `shown` is laid flat.
fn is_laid_flat(shown: &Prepared, way: &[Arc<Piece>]) -> bool {
    !way.is_empty() && (shown.is_flat() || way.iter().any(|own| own.is_long()))
}
