//! The written texts of an area: what the library draws of each, with what the person did in it, such
//! as which code is open.
//!
//! **A control copies what it did.** When a code that could be copied is not as it was, because another
//! one is in its place or more of it came, the ids of the controls have another number ([`Text::nth`]):
//! none of them keeps the focus, and a key pressed for the one before never copies what came. Any other
//! change keeps the ids, and with them what was laid out of the codes and what the person did in them.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::limits::AREA_BLOCKS;
use geppio_plugin_api::view::kind::Kind;
use geppui::RichText;
use geppui::rich_text::{Block, BlockKind};

use crate::flat::{Row, rows_of};
use crate::prepared::{Piece, Prepared, SPACES, Same, What};
use crate::written::{MOST, Passage, Read};

/// A text as it shows.
#[derive(Clone)]
pub(crate) struct Text {
    /// What draws it, part by part.
    pub(crate) drawn: RichText,
    /// What it draws, or more than that where an area has no room for all of it. Nothing keeps this one
    /// from one draw to the next but [`Texts`], which knows who lets go of it.
    pub(crate) read: Arc<Read>,
    /// Whether it shows all that its plugin may write in one: neither the reader nor the area cut it.
    pub(crate) is_whole: bool,
    /// About how high its parts are, each with its number.
    pub(crate) rows: Rc<Vec<Row>>,
    /// Which one it is of those that its node showed, from 1 on, each with other ids.
    pub(crate) nth: u32,
    /// How often more of it than its last block was replaced.
    pub(crate) others: u32,
}

impl Text {
    /// The number of the block that `part` shows. No block has that of the line which says that the
    /// text goes on.
    pub(crate) fn number(&self, part: usize) -> u64 {
        u64::from(self.drawn.key(part)).min(SPACES - 1)
    }

    /// The block that `part` shows; none for that line.
    pub(crate) fn passage(&self, part: usize) -> Option<&Passage> {
        self.read.passage(self.drawn.key(part) as usize)
    }
}

struct Own {
    text: Text,
    /// The library's name for the language of a code, as it shows.
    language: Option<&'static str>,
    /// How many blocks it was given, and whether more follows them: nobody can copy a code at the end then.
    given: usize,
    goes_on: bool,
    /// What was in the area when it showed last.
    contents: Option<u64>,
    /// The number that the library had for its parts when [`Text::rows`] were worked out.
    revision: u64,
}

/// The texts of an area. One is given its blocks when it first shows, and then those that changed; all
/// that show have no more than [`AREA_BLOCKS`] together, from the first of them on.
#[derive(Default)]
pub(crate) struct Texts {
    of: HashMap<Same, Own>,
    /// What is in the area, by the number that changes with it ([`super::Stay`]).
    contents: Option<u64>,
    /// How many blocks have still room.
    left: usize,
    /// How many were given to the library or gone over for how high they are, until that is asked for.
    given: usize,
    /// What was read of texts and is not here any more, until somebody lets go of it.
    gone: Vec<Arc<Read>>,
    /// Those that a control copies and that the view ends in, or before them ([`Texts::ends`]).
    ended: HashSet<Same>,
    /// Whether these are others than when that was asked last.
    has_another_end: bool,
}

impl Texts {
    /// `contents` are in the area from now on.
    pub(super) fn begin(&mut self, contents: u64) {
        let last = self.contents.replace(contents);
        if last == Some(contents) {
            return;
        }
        self.left = AREA_BLOCKS;
        // One that is hidden goes on where it was when it shows again. But a plugin could have each of
        // thousands show one long text after another, and leave it so.
        let weight: usize = self.of.values().map(|own| own.text.read.weight()).sum();
        if weight > MOST {
            self.keep(|_, own| own.contents == last);
        }
    }

    pub(super) fn follow(&mut self, prepared: &Prepared) {
        self.keep(|same, _| prepared.holds(same));
        self.ended.retain(|same| prepared.holds(same));
    }

    /// Nothing of them is kept.
    pub(super) fn end(&mut self) {
        self.keep(|_, _| false);
    }

    fn keep(&mut self, stays: impl Fn(&Same, &Own) -> bool) {
        let gone = self.of.extract_if(|same, own| !stays(same, own));
        self.gone.extend(gone.map(|(_, own)| own.text.read));
    }

    /// The text of `piece`, of which `read` was read, and which may still be `growing`.
    pub(super) fn of(&mut self, piece: &Piece, read: &Arc<Read>, growing: bool) -> Option<Text> {
        let same = piece.same()?;
        if let Some(own) = self.of.get(same)
            && own.contents == self.contents
            && own.revision == own.text.drawn.revision()
        {
            return Some(own.text.clone());
        }
        let own = self.of.remove(same);
        let mut own = own.unwrap_or_else(|| Own::new(piece, 1, 1));
        // When the person opened a code since, or closed one, all of it is gone over again.
        let is_open = own.revision != own.text.drawn.revision();
        let (mut from, mut given) = (0, 0);
        if own.contents != self.contents {
            let mut as_it_was = read.first_new(&own.text.read);
            if own.language != language_of(piece) || own.loses_a_copy(read, as_it_was) {
                let had = own.text;
                own = Own::new(piece, had.nth.wrapping_add(1), had.others.wrapping_add(1));
                self.gone.push(had.read);
                as_it_was = 0;
            }
            let (same, changed) = own.shows(read, as_it_was, growing, self);
            given = own.given - same;
            from = if is_open { 0 } else { changed };
        }
        if given > 0 || own.revision != own.text.drawn.revision() {
            given = given.max(own.goes_over(from));
        }
        self.given += given;
        let text = own.text.clone();
        self.of.insert(same.clone(), own);
        Some(text)
    }

    /// How many blocks were given to the library, or gone over, since this was asked last.
    pub(super) fn given(&mut self) -> usize {
        std::mem::take(&mut self.given)
    }

    /// The view `ends` in the text `same`, or before it, or it shows to its end.
    pub(super) fn ends(&mut self, same: &Same, ends: bool) {
        self.has_another_end |= if ends {
            self.ended.insert(same.clone())
        } else {
            self.ended.remove(same)
        };
    }

    /// Whether the last draw of the text `same` ended before all of it was there.
    pub(super) fn is_ended(&self, same: &Same) -> bool {
        self.ended.contains(same)
    }

    /// Whether the view ends in other texts than when this was asked last.
    pub(super) fn has_another_end(&mut self) -> bool {
        std::mem::take(&mut self.has_another_end)
    }

    /// What was read and is not here any more. It may be much to let go of.
    pub(super) fn gone(&mut self) -> Vec<Arc<Read>> {
        std::mem::take(&mut self.gone)
    }

    /// The text that has the control `id`, and the part that this is in.
    pub(super) fn with(&self, id: &str) -> Option<(Same, usize)> {
        let mut texts = self.of.iter();
        texts.find_map(|(same, own)| Some((same.clone(), own.text.drawn.part_of(id)?)))
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.of.len()
    }
}

impl Own {
    /// Text number `nth` of `piece`, with nothing in it.
    fn new(piece: &Piece, nth: u32, others: u32) -> Own {
        let what = match piece.kind() {
            Kind::CodeBlock => "code",
            _ => "text",
        };
        let id = match nth {
            1 => format!("{}-{what}", piece.id()),
            _ => format!("{}-{what}-{nth}", piece.id()),
        };
        Own {
            text: Text {
                drawn: RichText::new(id),
                read: Arc::default(),
                is_whole: false,
                rows: Rc::default(),
                nth,
                others,
            },
            language: language_of(piece),
            given: 0,
            goes_on: false,
            contents: None,
            revision: 0,
        }
    }

    /// Whether a code of it that a person can copy is not as it was in `read`, of which `as_it_was` blocks
    /// are: it is another one there, or longer, or shorter.
    fn loses_a_copy(&self, read: &Read, as_it_was: usize) -> bool {
        let had = &self.text.read;
        let is_code = |own: &usize| {
            let own = had.passage(*own);
            own.is_some_and(|own| matches!(own.block.kind, BlockKind::Code(_)))
        };
        let begins = |own: &usize| had.passage(*own).is_none_or(|own| !goes_on(own));
        let mut end = self.given;
        if self.goes_on && end.checked_sub(1).is_some_and(|last| is_code(&last)) {
            end = (0..end).rev().find(begins).unwrap_or(0);
        }
        // What follows may be the rest of the code before it.
        let more = usize::from(read.passage(as_it_was).is_some_and(goes_on));
        (as_it_was.saturating_sub(more)..end).any(|own| is_code(&own))
    }

    /// It shows `read` for as long as what is in the area stays the same, with as many of the blocks as
    /// `texts` have room for. Gives how many of those are as they were, from the first on, which are not
    /// more than `as_it_was`, and the first of which the part may have another height: when a code or a
    /// table goes on after the blocks that are as they were, or did, that is where it begins.
    fn shows(
        &mut self,
        read: &Arc<Read>,
        as_it_was: usize,
        growing: bool,
        texts: &mut Texts,
    ) -> (usize, usize) {
        let count = read.count().min(texts.left);
        let first = as_it_was.min(self.given).min(count);
        let is_of_many = |read: &Read| read.passage(first).is_some_and(goes_on);
        let changed = if is_of_many(read) || is_of_many(&self.text.read) {
            let begins = |own: &usize| read.passage(*own).is_none_or(|own| !goes_on(own));
            (0..first).rev().find(begins).unwrap_or(0)
        } else {
            first
        };
        let is_cut = read.is_cut() || count < read.count();
        let is_growing = growing || read.goes_on();
        let (text, language) = (&self.text.drawn, self.language);
        let new = read.from(first).take(count - first);
        text.set_from(first, new.map(|own| in_the_language(&own.block, language)));
        text.set_cut(is_cut);
        text.set_growing(is_growing);
        (self.goes_on, self.text.is_whole) = (is_cut || is_growing, !is_cut);
        // The library goes by the height that it knew of as many blocks.
        let is_more_than_the_last = u32::from(self.given > first + 1);
        self.text.others = self.text.others.wrapping_add(is_more_than_the_last);
        // The same text in another tree is there already, with what was laid out of it.
        if !read.is(&self.text.read) {
            let before = std::mem::replace(&mut self.text.read, read.clone());
            texts.gone.extend((before.count() > 0).then_some(before));
        }
        (self.given, self.contents) = (count, texts.contents);
        texts.left -= count;
        (first, changed)
    }

    /// Works out how high its parts are from the block `from` on: what stands before is as it was. Gives
    /// how many it went over for that.
    fn goes_over(&mut self, from: usize) -> usize {
        self.revision = self.text.drawn.revision();
        let kept = self
            .text
            .rows
            .partition_point(|row| (row.number as usize) < from);
        let new = rows_of(&self.text, kept);
        let count = new.len();
        let rows = Rc::make_mut(&mut self.text.rows);
        rows.truncate(kept);
        rows.extend(new);
        count
    }
}

/// Whether it is more of the code or of the table before it. Of those the last part is higher, or all of
/// it is one part.
fn goes_on(own: &Passage) -> bool {
    own.block.goes_on.is_some() && own.has_lines()
}

/// The library's name for the language of the code `piece`.
fn language_of(piece: &Piece) -> Option<&'static str> {
    match piece.what() {
        What::Written { language, .. } => *language,
        _ => None,
    }
}

/// `block` as it shows in a code whose language the library calls so.
fn in_the_language(block: &Block, language: Option<&'static str>) -> Block {
    let mut block = block.clone();
    if let (BlockKind::Code(name), Some(_)) = (&mut block.kind, language) {
        *name = language;
    }
    block
}

#[cfg(test)]
mod tests;
