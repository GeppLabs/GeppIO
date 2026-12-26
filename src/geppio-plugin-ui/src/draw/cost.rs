//! What a draw costs, and how much of that one may: an area shares the frame with the rest of the
//! window, and a plugin's tree holds what it wants.
//!
//! The unit is what a Latin letter in a long line takes, about 0.2 microseconds on the computer
//! that the numbers were measured on ([`Words::cost`]); what a node costs besides its texts is in
//! the same unit, by its kind. A draw spends in the order of the tree, on what is drawn, and last
//! on what is in view of lists and of what is laid flat. What it has no room for is not built: a
//! sign stands for all of it.
//!
//! **What this does not bound.** It is the price of one draw of one area. The field that the person is
//! in, which is drawn whole, the first drawing of a letter of an alphabet, the options in view of
//! an open menu, the names that are only announced, the draws that a tree needs until its heights
//! are known, and other areas in the same frame come on top.

use geppio_plugin_api::view::NodeKey;

use super::Pen;
use super::choice::BESIDE;
use crate::look::ROW;
use crate::prepared::{Choice, Piece, What, Worded};
use crate::words::{WIDTHS, Words, cost_of};

/// The most that one draw costs: about 6 milliseconds there. The measure has the middle and the
/// longest draw of trees of each kind (Issue #47).
pub(crate) const DRAW_COST: usize = 28_000;

/// The most draws, one after the other, that ask for the next one by what they paid ([`Purse::asks`]).
/// Two do that where all that is in view stays as it is.
const TURNS: u8 = 3;

/// What a draw has for all that it shows, and what it did with it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Purse {
    /// What it may still cost.
    pub(crate) left: usize,
    /// What is taken to be needed of that for what is in view and was not drawn yet: nothing out of
    /// view has it ([`super::flow`]).
    pub(crate) promised: usize,
    /// It is for what is in view alone, which was more than the draw before had.
    alone: bool,
    /// What it paid for rows of lists, which come after all the rest.
    in_rows: usize,
    /// What it paid for what is out of view.
    past: usize,
    /// Something in view was more than was left.
    spent: bool,
    /// Something out of view was more than was left for it.
    refused: bool,
    /// So many draws before it, one after the other, asked for the next one.
    asked: u8,
}

impl Purse {
    /// That of the next draw. It keeps for the rows of lists what this one paid for them, and all of
    /// it for what is in view when this one had too little for that.
    pub(crate) fn next(self) -> Purse {
        Purse {
            left: DRAW_COST,
            promised: self.in_rows,
            alone: self.spent,
            asked: if self.asks() { self.asked + 1 } else { 0 },
            ..Purse::default()
        }
    }

    /// Whether another draw is to come: one of what is in view alone, when something out of view had
    /// what that needed; or one with what was refused out of view, when that may have room now. It
    /// may when what is in view alone was not too much, and when rows did not need all that was kept
    /// for them.
    pub(crate) fn asks(&self) -> bool {
        let too_little = !self.alone && self.spent && self.past > 0;
        let room_again = !self.spent && self.refused && (self.alone || self.promised > 0);
        (too_little || room_again) && self.asked < TURNS
    }

    /// What something out of view may cost.
    pub(super) fn for_the_rest(&self) -> usize {
        if self.alone {
            0
        } else {
            self.left.saturating_sub(self.promised)
        }
    }

    /// Something out of view was not drawn, or only the way to it.
    pub(super) fn refuse_past(&mut self) {
        self.refused = true;
    }

    /// Something out of view was drawn for so much.
    pub(super) fn drew_past(&mut self, paid: usize) {
        self.past += paid;
    }

    /// Something in view was drawn, and was more than was left, or not.
    pub(super) fn drew_in_view(&mut self, spent: bool) {
        self.spent |= spent;
    }

    /// Rows of a list were drawn, for so much of what was kept for them, the same way.
    pub(crate) fn drew_rows(&mut self, paid: usize, spent: bool) {
        self.promised = self.promised.saturating_sub(paid);
        self.in_rows += paid;
        self.drew_in_view(spent);
    }
}

/// What a part of what is laid flat costs besides what is in it: it is laid out by itself.
pub(crate) const PART: usize = 64;
/// What is drawn of a node besides its texts, by its kind.
pub(crate) const STACK: usize = 32;
pub(crate) const SCROLL: usize = 72;
pub(crate) const DIVIDER: usize = 16;
pub(crate) const TEXT: usize = 40;
pub(crate) const ICON: usize = 32;
pub(crate) const BADGE: usize = 72;
pub(crate) const EMPTY: usize = 160;
pub(crate) const BUTTON: usize = 104;
pub(crate) const FIELD: usize = 112;
pub(crate) const SWITCH: usize = 132;
pub(crate) const SELECT: usize = 128;
pub(crate) const SEGMENTED: usize = 160;
pub(crate) const LIST: usize = 112;
pub(crate) const TABS: usize = 200;
/// What a text that goes on in other lines costs besides, and half as much again for each letter:
/// the stacks that it is in try it at several widths.
pub(crate) const WRAP: usize = 40;
/// An option in a closed menu, one beside the others, and a title of `tabs`.
pub(crate) const OPTION: usize = 1;
pub(crate) const SEGMENT: usize = 150;
pub(crate) const TITLE: usize = 56;
/// The place of a row in view, which its list lays out though nothing is in it, and what the row
/// has besides when something is.
pub(crate) const PLACE: usize = 20;
pub(crate) const ROW_FILLED: usize = 16;

/// What `own` costs, with the texts that are drawn of it as they are now and without what is in it.
/// A name that is only announced costs nothing. Of a `text` it is the node alone: its text may be
/// cut.
pub(super) fn of(own: &Piece, pen: &Pen<'_>) -> usize {
    let words = |text: &Worded, cost: fn(&Words) -> usize| text.now(pen.values).map_or(0, cost);
    let maybe = |own: &Option<Worded>, cost: fn(&Words) -> usize| {
        own.as_ref().map_or(0, |text| words(text, cost))
    };
    match own.what() {
        What::Column(_) | What::Row(_) => STACK,
        What::Scroll => SCROLL,
        What::Divider => DIVIDER,
        What::Text { .. } => TEXT,
        What::Icon { .. } => ICON,
        What::Badge { text, .. } => BADGE + words(text, on_a_line),
        What::Empty { title, body, .. } => {
            EMPTY + words(title, on_many_lines) + maybe(body, on_many_lines)
        }
        What::Button {
            icon: Some(_),
            icon_only: true,
            ..
        } => BUTTON,
        What::Button { label, .. } => BUTTON + words(label, on_a_line),
        What::TextField { placeholder, .. } => {
            // It is drawn whole or not at all: nobody could write in a part of it. What the person
            // wrote is free, and so is all that is in the field they are in.
            let given = own.same().and_then(|same| pen.kept.given(same));
            let given = given.filter(|_| !pen.is_on_way(own));
            FIELD + maybe(placeholder, Words::cost) + given.map_or(0, |text| cost_of(text.raw()))
        }
        What::Toggle(own) | What::Checkbox(own) => SWITCH + words(&own.label, on_a_line),
        What::Select(choice) => {
            let chosen = own.same().and_then(|same| pen.kept.chosen(same));
            let chosen = text_of(choice, chosen);
            let chosen = chosen.map_or(0, |text| words(text, |own| on_a_line(own.in_a_line())));
            SELECT + chosen + choice.options.len() * OPTION
        }
        What::Segmented(choice) => {
            let each = |own: &Worded| SEGMENT + words(own, |own| own.within(BESIDE).cost());
            let options = choice.options.iter().map(|option| each(&option.label));
            SEGMENTED + options.sum::<usize>()
        }
        What::List { .. } => LIST + in_view(own.children().len(), pen) * PLACE,
        What::ListItem { .. } => ROW_FILLED,
        What::Tabs { .. } => {
            let tabs = own.children().iter().filter(|tab| tab.is_shown(pen.values));
            let titles = tabs.map(|tab| match tab.what() {
                What::Tab { label } => TITLE + words(label, |own| on_a_line(own.in_a_line())),
                _ => 0,
            });
            TABS + titles.sum::<usize>()
        }
        // Its `tabs` pays for it.
        What::Tab { .. } => 0,
    }
}

/// [`whole`], for a test.
#[cfg(test)]
pub(crate) fn price(piece: &Piece, most: usize, pen: &Pen<'_>) -> usize {
    whole(piece, most, pen)
}

/// What `piece` costs with all that is in it, a list with as many rows as it may have in view.
/// Nothing for one that is hidden. Past `most` it is not worked out: some of it is more already.
pub(super) fn whole(piece: &Piece, most: usize, pen: &Pen<'_>) -> usize {
    if !piece.is_shown(pen.values) {
        return 0;
    }
    let mut cost = of(piece, pen);
    let children = piece.children();
    let inside = match piece.what() {
        What::Text { text, wrap, .. } => {
            let on_its_lines = if *wrap { on_many_lines } else { on_a_line };
            cost += text.now(pen.values).map_or(0, on_its_lines);
            children
        }
        What::List { .. } => &children[..in_view(children.len(), pen)],
        What::Tabs { .. } => {
            let open = piece.same().and_then(|same| pen.kept.chosen(same));
            let open = children.iter().find(|tab| tab.key() == open);
            open.map_or(&[][..], std::slice::from_ref)
        }
        _ => children,
    };
    for child in inside {
        if cost > most {
            break;
        }
        cost += whole(child, most - cost, pen);
    }
    cost
}

/// What a text costs in a place of one line. Whether it fits there comes out of the layout, after
/// the price: so it pays for being cut, also when it is not.
pub(super) fn on_a_line(own: &Words) -> usize {
    own.cost() + own.cost_of_a_cut()
}

/// What it costs where it goes on in other lines.
pub(super) fn on_many_lines(own: &Words) -> usize {
    own.cost() + WRAP + own.size() / 2 + own.cost_of_its_lines()
}

/// The most that a text costs, in times what its letters and its lines do ([`Words::cost`]): twice,
/// and once more for each width at which its lines are made.
pub(super) fn times(own: &Words, wrap: bool) -> usize {
    if wrap && own.cost_of_its_lines() > 0 {
        2 + WIDTHS
    } else {
        2
    }
}

/// The most of `count` rows that a list may have in view, in the whole height of the window: how
/// high the list is comes after what it costs.
fn in_view(count: usize, pen: &Pen<'_>) -> usize {
    let rows = pen.window.viewport_size().height / pen.look.metrics.px(ROW);
    // One more is in part in view at an end, and the list lays some out past both.
    count.min(rows.ceil() as usize + 1 + 2 * geppui::list::OVERSCAN)
}

/// The text of the option `chosen`.
fn text_of<'a>(choice: &'a Choice, chosen: Option<&NodeKey>) -> Option<&'a Worded> {
    let mut options = choice.options.iter();
    let chosen = options.find(|option| Some(&*option.key) == chosen)?;
    Some(&chosen.label)
}

#[cfg(test)]
mod tests {
    use super::{DRAW_COST, Purse, TURNS};

    /// What is in view has all of a draw where it needs that, and what is out of view what it leaves.
    /// Where it never is as it was in the draw before, the draws that ask for others end all the same.
    #[test]
    fn draws_ask_for_no_more_than_so_many_others() {
        let mut purse = Purse::default().next();
        purse.left = 100;
        purse.promised = 40;
        assert_eq!((purse.alone, purse.for_the_rest()), (false, 60));
        let mut draws = 0;
        loop {
            draws += 1;
            // With something out of view there is too little, and alone there is not.
            if purse.for_the_rest() > 0 {
                purse.drew_past(1);
                purse.drew_in_view(true);
            } else {
                purse.refuse_past();
            }
            let (asks, was_alone) = (purse.asks(), purse.alone);
            purse = purse.next();
            assert_eq!((purse.left, purse.alone), (DRAW_COST, !was_alone));
            if !asks {
                break;
            }
        }
        assert_eq!(draws, usize::from(TURNS) + 1);
        assert_eq!(purse.asked, 0);
    }

    /// What was kept for rows that were not drawn goes to what is out of view, in another draw. Where
    /// they were, there is no more for that.
    #[test]
    fn what_rows_did_not_need_is_for_the_rest() {
        let before = Purse {
            in_rows: DRAW_COST,
            ..Purse::default()
        };
        let mut gone = before.next();
        assert_eq!(gone.for_the_rest(), 0);
        gone.refuse_past();
        assert!(gone.asks());
        assert_eq!(gone.next().for_the_rest(), DRAW_COST);
        let mut drawn = before.next();
        drawn.drew_rows(DRAW_COST, false);
        drawn.refuse_past();
        assert!(!drawn.asks());
    }

    /// Where what is in view is too much alone, no draw asks for another, and none has the rest again.
    #[test]
    fn too_much_in_view_is_at_rest() {
        let mut purse = Purse::default().next();
        purse.drew_past(1);
        purse.drew_in_view(true);
        assert!(purse.asks());
        for _ in 0..3 {
            purse = purse.next();
            assert_eq!(purse.for_the_rest(), 0);
            purse.drew_in_view(true);
            assert!(!purse.asks());
        }
    }
}
