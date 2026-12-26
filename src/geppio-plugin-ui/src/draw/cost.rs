//! What a draw costs, and how much of that one may: an area shares the frame with the rest of the
//! window, and a plugin's tree holds what it wants.
//!
//! The unit is what a Latin letter in a long line takes, about 0.2 microseconds on the computer
//! that the numbers were measured on ([`Words::cost`]); what a node costs besides its texts is in
//! the same unit, by its kind. A draw spends in the order of the tree, on what is drawn, and on
//! what is in the rows of lists last. What it has no room for is not built: a sign stands for all
//! of it.
//!
//! **What this does not bound.** It is the price of one draw of one area. The field that the person is
//! in, which is drawn whole, the first drawing of a letter of an alphabet, the options in view of
//! an open menu, the names that are only announced, the draws that a tree needs until its heights
//! are known, and other areas in the same frame come on top.

use geppio_plugin_api::view::NodeKey;

use super::Pen;
use super::choice::BESIDE;
use crate::kept::ROW;
use crate::prepared::{Choice, Piece, What, Worded};
use crate::words::{Words, cost_of};

/// The most that one draw costs: about 6 milliseconds there. The measure has the middle and the
/// longest draw of trees of each kind (Issue #47).
pub(crate) const DRAW_COST: usize = 28_000;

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

/// What a text costs in a place of one line. Whether it fits there comes out of the layout, after
/// the price: so it pays for being cut, also when it is not.
pub(super) fn on_a_line(own: &Words) -> usize {
    own.cost() + own.cost_of_a_cut()
}

/// What it costs where it goes on in other lines.
pub(super) fn on_many_lines(own: &Words) -> usize {
    own.cost() + WRAP + own.size() / 2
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
