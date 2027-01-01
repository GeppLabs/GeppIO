//! What each thing that an area draws costs, new and drawn again.
//!
//! The unit is what a Latin letter in a long line takes, about 0.2 microseconds on the computer
//! that the numbers were measured on ([`crate::words::far`]); what a node costs besides its texts is in
//! the same unit, by its kind. What a frame has of it, and who has it first, is [`super::fill`]'s.
//!
//! **What this does not bound.** It is the price of one frame of one area. The field that the person is
//! in, which is drawn whole, the options in view of an open menu, the names that are only announced,
//! the draws that a tree needs until its heights are known, and other areas in the same frame come on
//! top.

use std::borrow::Cow;
use std::collections::HashSet;

use geppio_plugin_api::view::NodeKey;

use super::choice::BESIDE;
use super::known::{Drew, Face, Text};
use super::{Pen, written};
use crate::look::ROW;
use crate::prepared::{Choice, Piece, What, Worded};
use crate::words::{CUT, IN_A_LINE, Laying, Words, far, size};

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
/// What a text of a node costs once it was drawn, what for each of its lines after the first, and what
/// for each hundred of its letters: what draws it holds its lines.
pub(crate) const TEXT_AGAIN: usize = 30;
pub(crate) const LINE_AGAIN: usize = 20;
pub(crate) const LETTERS_AGAIN: usize = 60;
/// A quotation or an item of a list that a block is in, and what a code has besides its lines: the
/// controls that copy it and show the rest of it.
pub(crate) const LEVEL: usize = 32;
pub(crate) const OF_CODE: usize = 200;
/// An option in a closed menu, one beside the others, and a title of `tabs`.
pub(crate) const OPTION: usize = 1;
pub(crate) const SEGMENT: usize = 150;
pub(crate) const TITLE: usize = 56;
/// The place of a row in view, which its list lays out though nothing is in it, and what the row
/// has besides when something is.
pub(crate) const PLACE: usize = 20;
pub(crate) const ROW_FILLED: usize = 16;

/// What something costs.
#[derive(Default)]
pub(super) struct Price {
    /// When all that is in it was drawn before.
    pub(super) again: usize,
    /// So much more for signs that were not drawn yet, and those.
    pub(super) of_signs: usize,
    pub(super) signs: HashSet<char>,
}

/// What `own` costs, with the texts that are drawn of it as they are now and without what is in it.
/// A name that is only announced costs nothing. Of a `text` it is nothing: it goes as far as it is
/// paid for ([`super::turn`]).
pub(super) fn of(own: &Piece, pen: &Pen<'_>) -> Price {
    let (again, texts) = with_texts(own, pen);
    let mut price = Price {
        again,
        ..Price::default()
    };
    let face = Face::On(own.kind());
    let knows = |sign: char| pen.fill.known.knows(face, sign);
    for (text, laying) in texts {
        let far = match text {
            Said::Words(own) => own.far(laying, usize::MAX, knows, &mut price.signs),
            Said::Raw(own) => far(own, (laying, false), usize::MAX, knows, &mut price.signs),
        };
        price.again += far.cost - far.of_signs;
        price.of_signs += far.of_signs;
    }
    price
}

/// A text that is drawn on a node.
pub(super) enum Said<'a> {
    Words(Cow<'a, Words>),
    /// What is written in a field.
    Raw(&'a str),
}

impl Said<'_> {
    pub(super) fn text(&self) -> &str {
        match self {
            Said::Words(own) => own.text(),
            Said::Raw(own) => own,
        }
    }
}

/// What a node costs besides its texts, and those.
pub(super) fn with_texts<'a>(own: &'a Piece, pen: &'a Pen<'_>) -> (usize, Vec<(Said<'a>, Laying)>) {
    let mut texts = Vec::new();
    let mut says = |text: &'a Worded, laying: Laying| {
        let words = text.now(pen.values).map(Cow::Borrowed);
        texts.extend(words.map(|own| (Said::Words(own), laying)));
    };
    let base = match own.what() {
        What::Column(_) | What::Row(_) => STACK,
        What::Scroll => SCROLL,
        What::Divider => DIVIDER,
        What::Text { .. } => 0,
        // Each of its blocks is paid for by itself ([`super::written`]).
        What::Written { .. } => STACK,
        What::Icon { .. } => ICON,
        What::Badge { text, .. } => {
            says(text, Laying::Cut);
            BADGE
        }
        What::Empty { title, body, .. } => {
            says(title, Laying::Wraps);
            if let Some(body) = body {
                says(body, Laying::Wraps);
            }
            EMPTY
        }
        What::Button {
            label,
            icon,
            icon_only,
            ..
        } => {
            if !(*icon_only && icon.is_some()) {
                says(label, Laying::Cut);
            }
            BUTTON
        }
        What::Copy { .. } => BUTTON,
        What::TextField { placeholder, .. } => {
            if let Some(placeholder) = placeholder {
                says(placeholder, Laying::Once);
            }
            // It is drawn whole or not at all: nobody could write in a part of it. What the person
            // wrote is free, and so is all that is in the field they are in.
            let given = own.same().and_then(|same| pen.kept.given(same));
            let given = given.filter(|_| !pen.is_on_way(own));
            texts.extend(given.map(|text| (Said::Raw(text.raw()), Laying::Once)));
            FIELD
        }
        What::Toggle(own) | What::Checkbox(own) => {
            says(&own.label, Laying::Cut);
            SWITCH
        }
        What::Select(choice) => {
            let chosen = own.same().and_then(|same| pen.kept.chosen(same));
            let chosen = text_of(choice, chosen).and_then(|text| text.now(pen.values));
            let chosen = chosen.map(|own| Said::Words(Cow::Borrowed(own.in_a_line())));
            texts.extend(chosen.map(|own| (own, Laying::Cut)));
            SELECT + choice.options.len() * OPTION
        }
        What::Segmented(choice) => {
            let options = choice.options.iter();
            let shown = options.filter_map(|option| option.label.now(pen.values));
            let shown = shown.map(|own| Said::Words(Cow::Owned(own.within(BESIDE))));
            texts.extend(shown.map(|own| (own, Laying::Once)));
            SEGMENTED + choice.options.len() * SEGMENT
        }
        What::List { .. } => LIST + in_view(own.children().len(), pen) * PLACE,
        What::ListItem { .. } => ROW_FILLED,
        What::Tabs { .. } => {
            let tabs = own.children().iter().filter(|tab| tab.is_shown(pen.values));
            let mut count = 0;
            for tab in tabs {
                let What::Tab { label } = tab.what() else {
                    continue;
                };
                count += 1;
                let title = label.now(pen.values).map(Words::in_a_line);
                let title = title.map(|own| Said::Words(Cow::Borrowed(own)));
                texts.extend(title.map(|own| (own, Laying::Cut)));
            }
            TABS + count * TITLE
        }
        // Its `tabs` pays for it.
        What::Tab { .. } => 0,
    };
    (base, texts)
}

/// What a text that was drawn costs, once each frame draws it: its lines go on in others or not.
pub(super) fn again(words: &Words, wraps: bool) -> usize {
    again_of(words.lines(), words.drawn(wraps))
}

/// The same of so many `lines`, never none, with so many UTF-16 `units` in them.
pub(crate) fn again_of(lines: usize, units: usize) -> usize {
    TEXT_AGAIN + (lines - 1) * LINE_AGAIN + units * LETTERS_AGAIN / 100
}

/// As much of a text as is drawn again for `left`, with the sign that there is more.
pub(super) fn held_to(words: &Words, wraps: bool, left: usize) -> Words {
    let in_a_line = if wraps { usize::MAX } else { IN_A_LINE };
    let sign = size(CUT);
    let (mut lines, mut letters, mut line, mut end) = (0, sign, sign, 0);
    for (at, character) in words.text().char_indices() {
        if character == '\n' {
            (lines, line) = (lines + 1, 0);
        } else {
            let more = size(character).min(in_a_line - line);
            (letters, line) = (letters + more, line + more);
        }
        if TEXT_AGAIN + lines * LINE_AGAIN + letters * LETTERS_AGAIN / 100 > left {
            break;
        }
        end = at + character.len_utf8();
    }
    words.beginning(end, true)
}

/// What `piece`, which is no `text`, costs without what is in it: when it was drawn before, and of what
/// is for what is new.
pub(super) fn alone(piece: &Piece, pen: &Pen<'_>) -> (usize, usize) {
    let own = of(piece, pen);
    let is_known = pen.fill.known.has(piece);
    let again = if is_known { 0 } else { own.again };
    (own.again, own.of_signs + again)
}

/// What `piece` costs when it was drawn before, with all that is in it, a list with as many rows as it
/// may have in view; and what of what is for what is new it costs now. Nothing for one that is
/// hidden. Past `most` of the first it is not worked out: some of it is more already.
pub(crate) fn whole(piece: &Piece, most: usize, pen: &Pen<'_>) -> (usize, usize) {
    both(piece, most, pen, true)
}

/// The first of the two alone: no letter of a `text` is looked at for it.
pub(crate) fn whole_again(piece: &Piece, most: usize, pen: &Pen<'_>) -> usize {
    both(piece, most, pen, false).0
}

fn both(piece: &Piece, most: usize, pen: &Pen<'_>, with_new: bool) -> (usize, usize) {
    if !piece.is_shown(pen.values) {
        return (0, 0);
    }
    let known = &pen.fill.known;
    if let What::Text {
        text,
        variant,
        wrap,
        ..
    } = piece.what()
    {
        let words = text.now(pen.values).cloned().unwrap_or_default();
        if !with_new {
            return (again(&words, *wrap), 0);
        }
        let own = Text::of(&words, *variant, *wrap);
        let new = match known.drew(&own) {
            Some(Drew::Whole | Drew::Cut(_)) => 0,
            Some(Drew::UpTo(_)) | None => {
                let knows = |sign: char| known.knows(own.face(), sign);
                let left = pen.fill.left();
                let far = words.far(own.laying(&words), left, knows, &mut HashSet::new());
                // One that goes no further than that is more than there is.
                let is_whole = far.end == words.text().len();
                TEXT + if is_whole { far.cost } else { left }
            }
        };
        return (again(&words, *wrap), new);
    }
    let mut all = alone(piece, pen);
    if let Some(text) = pen.kept.text_of(piece, pen.values) {
        for part in 0..text.drawn.count() {
            if all.0 > most {
                break;
            }
            let (again, new) = written::price(piece, (&text, part), pen).both();
            all = (all.0 + again, all.1 + new);
        }
        return all;
    }
    let children = piece.children();
    let inside = match piece.what() {
        What::List { .. } => &children[..in_view(children.len(), pen)],
        What::Tabs { .. } => {
            let open = piece.same().and_then(|same| pen.kept.chosen(same));
            let open = children.iter().find(|tab| tab.key() == open);
            open.map_or(&[][..], std::slice::from_ref)
        }
        _ => children,
    };
    for child in inside {
        if all.0 > most {
            break;
        }
        let (again, new) = both(child, most - all.0, pen, with_new);
        all = (all.0 + again, all.1 + new);
    }
    all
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
