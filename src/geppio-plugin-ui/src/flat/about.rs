//! What is known of a node before it is drawn: about how high it is, and where Tab stops in it.
//!
//! Only a bar goes by these heights, and how far a jump goes: what is in view is laid out as high as
//! it is. So they are worked out from the kinds and the letters, in one look at each node.

use std::sync::Arc;

use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{Flag, NodeKey, Stack};
use geppui::TabWay;

use crate::kept::Text;
use crate::look::{
    BADGE, CONTROL, FIELD_WIDTH, ICON, ROW, SEGMENTED, SELECT_WIDTH, SWITCH, WIDEST, WIDEST_BADGE,
    WRITTEN_WIDTH, beside_a_block, line_of, line_of_block,
};
use crate::prepared::{Piece, Same, What, Worded};
use crate::values::Values;

/// The size of the letters of controls.
const LETTERS: f32 = 12.0;

/// What the nodes of a tree go by as they are now: the values, which tab of `tabs` is open, the written
/// texts as they show, and which of these can be copied whole.
#[derive(Clone, Copy)]
pub(crate) struct Now<'a> {
    pub(crate) values: &'a Values,
    pub(crate) chosen: &'a dyn Fn(&Same) -> Option<NodeKey>,
    pub(crate) text: &'a dyn Fn(&Piece) -> Option<Text>,
    pub(crate) copies: &'a dyn Fn(&Same) -> bool,
}

impl Now<'_> {
    /// The open tab of `tabs`, when it shows.
    pub(super) fn open_tab<'p>(&self, tabs: &'p Piece) -> Option<&'p Arc<Piece>> {
        let chosen = tabs.same().and_then(self.chosen);
        let mut open = tabs.children().iter();
        let open = open.find(|tab| tab.key() == chosen.as_ref())?;
        open.is_shown(self.values).then_some(open)
    }
}

/// About how high something is at any width, in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Height {
    /// Whatever the width.
    fixed: f32,
    /// The lines that go on in others where they do not fit: how many, how wide together, and how
    /// high each is.
    lines: f32,
    wide: f32,
    line: f32,
    /// What stands beside those lines, and takes from their room.
    aside: f32,
}

impl Height {
    fn fixed(fixed: f32) -> Height {
        Height {
            fixed,
            ..Height::default()
        }
    }

    /// That of the titles of `tabs`.
    pub(super) fn of_titles() -> Height {
        Height::fixed(CONTROL)
    }

    /// The height where there is so much room from side to side.
    pub(crate) fn at(&self, width: f32) -> f32 {
        if self.lines <= 0.0 {
            return self.fixed;
        }
        let width = (width - self.aside).max(1.0);
        let each = (self.wide / self.lines / width).ceil().max(1.0);
        self.fixed + self.lines * each * self.line
    }

    /// This one and `other` below it.
    fn above(self, other: Height) -> Height {
        Height {
            fixed: self.fixed + other.fixed,
            lines: self.lines + other.lines,
            wide: self.wide + other.wide,
            line: self.line.max(other.line),
            aside: self.aside.max(other.aside),
        }
    }

    /// This one and `other` beside it: they share the width.
    fn beside(self, other: Height) -> Height {
        Height {
            fixed: self.fixed.max(other.fixed),
            lines: self.lines.max(other.lines),
            wide: self.wide + other.wide,
            line: self.line.max(other.line),
            aside: self.aside.max(other.aside),
        }
    }
}

/// About how high `piece` is, which shows, and how wide where it has all the room that it wants.
pub(crate) fn room_of(piece: &Piece, now: Now<'_>) -> (Height, f32) {
    let values = now.values;
    let wide = |text: &Worded, size: f32| text.now(values).map_or(0.0, |own| own.wide(size));
    let (height, width) = match piece.what() {
        What::Text {
            text,
            variant,
            wrap,
            ..
        } => return text_of(text, line_of(*variant), *wrap, values),
        What::Written { .. } => return (now.text)(piece).map_or_else(Default::default, blocks_of),
        What::Column(style) => return stack_of(piece, Some(style), now),
        What::Row(style) => return row_of(piece, style, now),
        What::Scroll => return stack_of(piece, None, now),
        What::Divider => (1.0, 1.0),
        What::Copy { .. } => (CONTROL, CONTROL),
        What::Icon { .. } => (ICON, ICON),
        What::Badge { text, .. } => (BADGE, (wide(text, LETTERS) + 16.0).min(WIDEST_BADGE)),
        What::Empty { body, icon, .. } => {
            // The space around, the title, and the rest with its own space. A body that has no text
            // now is not drawn.
            let body = body.as_ref().filter(|body| body.now(values).is_some());
            let icon = icon.map_or(0.0, |_| 40.0);
            let action = if piece.children().is_empty() {
                0.0
            } else {
                12.0 + CONTROL
            };
            let space = body.map_or(0.0, |_| 6.0);
            let own = Height::fixed(58.0 + 18.0 + icon + space + action);
            let body = body.map_or_else(Default::default, |body| {
                text_of(body, (LETTERS, 18.0), true, values)
            });
            return (own.above(body.0), body.1);
        }
        What::Button { label, icon, .. } => {
            let icon = icon.map_or(0.0, |_| ICON + 6.0);
            (CONTROL, (wide(label, LETTERS) + 24.0 + icon).min(WIDEST))
        }
        What::TextField { .. } => (CONTROL, FIELD_WIDTH),
        What::Toggle(own) | What::Checkbox(own) => (SWITCH, wide(&own.label, LETTERS) + 38.0),
        What::Select(_) => (CONTROL, SELECT_WIDTH),
        What::Segmented(own) => {
            let each = own.options.iter();
            let each = each.map(|option| wide(&option.label, LETTERS) + 20.0);
            (SEGMENTED, each.sum())
        }
        What::List { .. } => {
            let rows = piece.children().iter().filter(|row| row.is_shown(values));
            (ROW * rows.count() as f32, 200.0)
        }
        What::Tabs { .. } => {
            let open = now.open_tab(piece);
            let inside = open.map(|tab| stack_of(tab, None, now));
            let (inside, width) = inside.unwrap_or_default();
            return (Height::fixed(CONTROL).above(inside), width.max(200.0));
        }
        // Not less than a row has: what draws it sees to that.
        What::ListItem { .. } => {
            let (inside, width, _) = side_by_side(piece, 8.0, now);
            return (Height::fixed(10.0).above(inside), width + 18.0);
        }
        // Its `tabs` say it.
        What::Tab { .. } => (0.0, 0.0),
    };
    (Height::fixed(height), width)
}

/// The same of a text whose letters are so large, and its lines so high.
fn text_of(text: &Worded, (size, line): (f32, f32), wrap: bool, values: &Values) -> (Height, f32) {
    let Some(words) = text.now(values) else {
        return (Height::fixed(line), 0.0);
    };
    let (lines, wide) = (words.lines() as f32, words.wide(size));
    let height = if wrap {
        Height {
            fixed: 0.0,
            lines,
            wide,
            line,
            aside: 0.0,
        }
    } else {
        Height::fixed(lines * line)
    };
    (height, wide / lines.max(1.0))
}

/// The same of a written text: its blocks, one below the other.
fn blocks_of(text: Text) -> (Height, f32) {
    let blocks = text.rows.iter();
    blocks.fold(Default::default(), |(all, widest), row| {
        (all.above(row.height), row.wide.max(widest))
    })
}

/// A part of a written text before it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Row {
    /// The number of the block that it shows ([`Text::number`]).
    pub(crate) number: u32,
    pub(super) height: Height,
    wide: f32,
}

/// The parts of `text` from the one at `first` on.
pub(crate) fn rows_of(text: &Text, first: usize) -> Vec<Row> {
    let rows = (first..text.drawn.count()).map(|part| {
        let (height, wide) = block(text, part);
        Row {
            number: text.number(part) as u32,
            height,
            wide,
        }
    });
    rows.collect()
}

/// About how high one part of a written text is, with the space above it, and how wide. What the library
/// says of one whose lines go on in others is by its bytes alone: there it says how high that is on one
/// line.
fn block(text: &Text, part: usize) -> (Height, f32) {
    let on_one_line = text.drawn.height(part, f32::INFINITY);
    let own = text.passage(part);
    let Some((own, (size, line))) = own.and_then(|own| Some((own, line_of_block(&own.block)?)))
    else {
        return (Height::fixed(on_one_line), WRITTEN_WIDTH);
    };
    let (lines, wide) = (own.worth.lines as f32, own.worth.wide as f32 * size / 100.0);
    let aside = beside_a_block(&own.block);
    let height = Height {
        fixed: on_one_line - line,
        lines,
        wide,
        line,
        aside,
    };
    (height, wide / lines + aside)
}

/// The same of what is in `piece`, one below the other.
fn stack_of(piece: &Piece, style: Option<&Stack>, now: Now<'_>) -> (Height, f32) {
    let gap = style.map_or(0.0, |own| own.gap.pixels() as f32);
    let padding = style.map_or(0.0, |own| own.padding.pixels() as f32);
    let mut all = Height::fixed(padding * 2.0);
    let (mut widest, mut first) = (0.0_f32, true);
    let there = piece.children().iter();
    for child in there.filter(|own| own.is_there(now.values)) {
        let (height, width) = room_of(child, now);
        let space = if std::mem::take(&mut first) { 0.0 } else { gap };
        all = all.above(Height::fixed(space)).above(height);
        widest = widest.max(width);
    }
    (all, widest + padding * 2.0)
}

/// The same of what is in `piece`, one beside the other, in several lines when it wraps.
fn row_of(piece: &Piece, style: &Stack, now: Now<'_>) -> (Height, f32) {
    let (gap, padding) = (style.gap.pixels() as f32, style.padding.pixels() as f32);
    let (mut all, width, highest) = side_by_side(piece, gap, now);
    if style.wrap && width > 0.0 {
        all = Height {
            fixed: -gap,
            lines: 1.0,
            wide: width,
            line: highest + gap,
            aside: 0.0,
        };
    }
    all.fixed += padding * 2.0;
    (all, width + padding * 2.0)
}

/// The same of what is in `piece` alone, on one line, each followed by the `gap`; and the height of the
/// highest where each has all the room that it wants.
fn side_by_side(piece: &Piece, gap: f32, now: Now<'_>) -> (Height, f32, f32) {
    let mut all = Height::default();
    let (mut width, mut highest) = (0.0, 0.0_f32);
    let there = piece.children().iter();
    for child in there.filter(|own| own.is_there(now.values)) {
        let (height, wide) = room_of(child, now);
        all = all.beside(height);
        width += wide + gap;
        highest = highest.max(height.at(wide.max(1.0)));
    }
    (all, width, highest)
}

/// Whether a part that is `piece` has the titles of `tabs` alone: what is in the open one is parts of
/// its own.
pub(crate) fn is_titles(piece: &Piece) -> bool {
    piece.kind() == Kind::Tabs && piece.is_flat()
}

/// The node in `piece`, or itself, that Tab stops at first, going this way. The rows of a list are
/// its own matter: that is the list.
pub(crate) fn stop_in<'a>(
    piece: &'a Arc<Piece>,
    way: TabWay,
    now: Now<'_>,
) -> Option<&'a Arc<Piece>> {
    if !piece.is_shown(now.values) || !stops(piece, now) {
        return None;
    }
    let inside = match piece.kind() {
        Kind::List => &[][..],
        Kind::Tabs => now.open_tab(piece).map_or(&[][..], |tab| tab.children()),
        _ => piece.children(),
    };
    let mut inside = inside.iter();
    // The library knows where in a written text Tab stops.
    let is_text = matches!(piece.what(), What::Written { .. });
    let own = Some(piece).filter(|own| is_text || is_stop(own.kind()));
    match way {
        TabWay::Forward => own.or_else(|| inside.find_map(|child| stop_in(child, way, now))),
        TabWay::Backward => {
            let last = inside.rev().find_map(|child| stop_in(child, way, now));
            last.or(own)
        }
    }
}

/// Whether Tab stops at a node of `kind` itself, and not only in it.
fn is_stop(kind: Kind) -> bool {
    match kind {
        Kind::Button
        | Kind::CopyButton
        | Kind::TextField
        | Kind::Toggle
        | Kind::Checkbox
        | Kind::Select
        | Kind::Segmented
        | Kind::List
        | Kind::Tabs
        | Kind::Scroll => true,
        Kind::Column
        | Kind::Row
        | Kind::Divider
        | Kind::Text
        | Kind::RichText
        | Kind::CodeBlock
        | Kind::Icon
        | Kind::Badge
        | Kind::Empty
        | Kind::ListItem
        | Kind::Tab => false,
    }
}

/// Whether Tab stops in `piece`, or at it, which shows, as it is now.
pub(super) fn stops(piece: &Piece, now: Now<'_>) -> bool {
    let values = now.values;
    let on = |flag: &Flag| flag.is_on(|bind| values.flag(bind));
    if piece.what().disabled().is_some_and(on) {
        return false;
    }
    match piece.what() {
        What::Copy { of } => (now.copies)(of),
        What::Segmented(own) => own.options.iter().any(|option| !on(&option.disabled)),
        What::List { .. } => piece.children().iter().any(|row| row.is_shown(values)),
        What::Written { .. } => (now.text)(piece).is_some_and(|text| {
            let all = 0..text.drawn.count();
            text.drawn.stop(all, TabWay::Forward).is_some()
        }),
        _ if is_stop(piece.kind()) => true,
        _ => {
            let mut inside = piece.children().iter();
            inside.any(|own| own.is_shown(values) && stops(own, now))
        }
    }
}
