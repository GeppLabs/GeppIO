//! What a plugin wrote for a `richText` or a `codeBlock`, read into blocks off the interface's thread
//! ([`geppui::rich_text::Reader`]), each with what it costs to draw.
//!
//! **A text that grows** is read as it comes: one that begins with what was read of it before is that
//! text with more of it, whichever way its plugin set it. The blocks that did not change stay the same
//! ones, shared, so a piece costs itself and the last block. What was read of any other text before it
//! stays until as much of it was read, so nothing goes from the screen to come back.
//!
//! **A turn** reads so much of all the texts of a plugin and no more ([`TURN`]). What is left of them
//! comes in the next turns of that plugin, with others between ([`Readers::is_behind`]). No text of
//! which something is left is whole, and nobody copies the half of a code out of it.
//!
//! **What is held** of all of them has a most too ([`MOST`]). A field is read once for each way to read
//! it ([`As`]), at however many places it shows and whatever languages they name. What there is no room
//! for is cut, as what is past the limits of one text is.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::zip;
use std::sync::Arc;

use geppio_plugin_api::bind::Binding;
use geppio_plugin_api::view::Language;
use geppui::rich_text::{Block, BlockKind, Reader};

use crate::values::Values;
use crate::worth::Worth;

/// The most that a turn reads, in bytes of texts, where each line counts [`LINE`] more.
const TURN: usize = 128 * 1024;
/// What a line takes besides its bytes: it may be a block of its own.
const LINE: usize = 16;
/// So many bytes are compared in the time in which one is read.
const COMPARED: usize = 16;
/// The most that is held of the texts of a plugin, or of those of a tree, by their [`Read::weight`].
/// All the blocks that an area shows are about half of that.
pub(crate) const MOST: usize = 8 * 1024 * 1024;
/// What a block is held with besides its text, in bytes.
const BLOCK: usize = 256;
/// So many blocks are shared as one.
const TOGETHER: usize = 64;

/// What a text is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum As {
    /// A text with the signs of a format in it.
    Formatted,
    /// One code, whatever is in it. Its language is no part of what is read: whoever shows it says it.
    Code,
}

impl As {
    fn reader(self) -> Reader {
        match self {
            As::Formatted => Reader::new(),
            As::Code => Reader::code(""),
        }
    }
}

/// The library's name for `language`; none for one that it does not know.
pub(crate) fn name_of(language: &Language) -> Option<&'static str> {
    let mut reader = Reader::code(language.as_str());
    reader.push("x");
    reader.read();
    match reader.blocks().first()?.kind {
        BlockKind::Code(name) => name,
        _ => None,
    }
}

/// A field of a plugin, and what the text in it is read as.
pub(crate) type Place = (Binding, As);

/// Which fields of its plugin a tree shows as a formatted text or as a code. Another one like it, by
/// `clone`, is no work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reads(Arc<[Place]>);

impl FromIterator<Place> for Reads {
    fn from_iter<T: IntoIterator<Item = Place>>(own: T) -> Reads {
        Reads(own.into_iter().collect())
    }
}

impl Reads {
    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Place> {
        self.0.iter()
    }
}

/// A block, and what it costs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Passage {
    pub(crate) block: Block,
    pub(crate) worth: Worth,
}

impl Passage {
    /// Whether what draws `other` holds what it laid out for this one.
    pub(crate) fn is(&self, other: &Passage) -> bool {
        Arc::ptr_eq(&self.block.text, &other.block.text) && self.block == other.block
    }

    /// Whether it is code or a table, whose lines the library draws as long as they are.
    pub(crate) fn has_lines(&self) -> bool {
        matches!(self.block.kind, BlockKind::Code(_) | BlockKind::Table)
    }
}

/// The blocks of a text that are shared as one.
pub(crate) type Group = Arc<[Passage]>;

/// The block `number` of a text in its `group`.
pub(crate) fn in_group(group: &Group, number: usize) -> Option<&Passage> {
    group.get(number % TOGETHER)
}

/// What was read of a text. Nothing changes one: what comes next is another one, which shares the
/// blocks that are as they were.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Read {
    /// What was written, for a text that is in a tree: the next tree has it anew.
    raw: Option<Arc<str>>,
    /// The blocks, in groups of [`TOGETHER`].
    groups: Vec<Group>,
    count: usize,
    size: usize,
    goes_on: bool,
    is_cut: bool,
}

impl Read {
    /// `raw`, a text in a tree, which has so much `room` left for such texts: all of it, or as much as
    /// that is.
    pub(crate) fn fixed(raw: &str, how: As, room: &mut usize) -> Read {
        let mut reading = Reading::new(how);
        let (raw, mut turn) = (Arc::from(raw), usize::MAX);
        reading.takes(&raw, how, &mut turn, *room);
        let read = Arc::unwrap_or_clone(reading.read);
        *room = room.saturating_sub(read.weight());
        Read {
            raw: Some(raw),
            ..read
        }
    }

    /// What was written, for a text that is in a tree.
    pub(crate) fn raw(&self) -> Option<&Arc<str>> {
        self.raw.as_ref()
    }

    /// All of `raw`.
    #[cfg(test)]
    pub(crate) fn whole(raw: &str, how: As) -> Read {
        let mut room = usize::MAX;
        Read::fixed(raw, how, &mut room)
    }

    /// The number of its blocks.
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// The bytes of the text that they are of.
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// About how many bytes it is held in.
    pub(crate) fn weight(&self) -> usize {
        self.size + self.count * BLOCK
    }

    /// Whether there is more of the text that was not read yet.
    pub(crate) fn goes_on(&self) -> bool {
        self.goes_on
    }

    /// Whether there is more of it that will not be: a text has a limit, and so have all together.
    pub(crate) fn is_cut(&self) -> bool {
        self.is_cut
    }

    /// Whether nothing is to be seen of it.
    pub(crate) fn is_empty(&self) -> bool {
        self.count == 0 && !self.is_cut
    }

    /// The block of this number.
    pub(crate) fn passage(&self, number: usize) -> Option<&Passage> {
        in_group(self.group(number)?, number)
    }

    /// The group of the block of this number.
    pub(crate) fn group(&self, number: usize) -> Option<&Group> {
        self.groups.get(number / TOGETHER)
    }

    /// The blocks from the one at `first` on.
    pub(crate) fn from(&self, first: usize) -> impl Iterator<Item = &Passage> {
        let groups = self.groups.iter().skip(first / TOGETHER);
        groups.flat_map(|own| own.iter()).skip(first % TOGETHER)
    }

    /// Whether it is just what `before` is.
    pub(crate) fn is(&self, before: &Read) -> bool {
        self.raw.is_some() && self.raw == before.raw && self.groups == before.groups
    }

    /// The first block that is not as it was in `before`.
    pub(crate) fn first_new(&self, before: &Read) -> usize {
        // Two that are shared are not looked into.
        let same = zip(&self.groups, &before.groups)
            .take_while(|(own, had)| Arc::ptr_eq(own, had) || own == had);
        let same = same.count();
        let next = self.groups.get(same).zip(before.groups.get(same));
        let more = next.map_or(0, |(own, had)| {
            let same = zip(&**own, &**had).take_while(|(own, had)| own.block == had.block);
            same.count()
        });
        (same * TOGETHER + more).min(self.count)
    }

    /// What `reader` has now. It had `so_far` of the same text, of which the blocks before the one at
    /// `first` are as they were. Any other that is as it was at its place, in that or in this one, is the
    /// same one all the same.
    fn then(&self, so_far: &Read, first: usize, reader: &Reader) -> Read {
        let blocks = reader.blocks();
        let as_they_were = first / TOGETHER;
        let mut groups: Vec<_> = so_far.groups.iter().take(as_they_were).cloned().collect();
        for (at, group) in blocks.chunks(TOGETHER).enumerate().skip(groups.len()) {
            let had = || {
                [so_far, self]
                    .into_iter()
                    .filter_map(move |own| own.groups.get(at))
            };
            let is_as_it_was = |had: &&Group| {
                had.len() == group.len() && zip(&***had, group).all(|(had, own)| had.block == *own)
            };
            if let Some(same) = had().find(is_as_it_was) {
                groups.push(same.clone());
                continue;
            }
            let own = group.iter().enumerate().map(|(at, block)| {
                let mut had = had().filter_map(|had| had.get(at));
                let same = had.find(|had| had.block == *block);
                same.cloned().unwrap_or_else(|| Passage {
                    block: block.clone(),
                    worth: Worth::of(block),
                })
            });
            groups.push(own.collect());
        }
        Read {
            raw: None,
            groups,
            count: blocks.len(),
            is_cut: reader.is_cut(),
            ..*self
        }
    }
}

/// A text that is being read.
struct Reading {
    reader: Reader,
    /// What its plugin set last, and how many bytes of it the reader has.
    raw: Arc<str>,
    taken: usize,
    /// What there is of it.
    read: Arc<Read>,
    /// What the reader has of another text, while there is more of the one before it, which is there still.
    next: Option<Read>,
}

impl Reading {
    fn new(how: As) -> Reading {
        Reading {
            reader: how.reader(),
            raw: Arc::default(),
            taken: 0,
            read: Arc::default(),
            next: None,
        }
    }

    /// How much is held of it ([`Read::weight`]).
    fn weight(&self) -> usize {
        self.read.weight() + self.next.as_ref().map_or(0, Read::weight)
    }

    /// `raw` is the text now. No more of it is read than this `turn` still may, and it is held in no
    /// more than `most`.
    fn takes(&mut self, raw: &Arc<str>, how: As, turn: &mut usize, most: usize) {
        let mut is_another = false;
        if !Arc::ptr_eq(raw, &self.raw) {
            let so_far = &self.raw.as_bytes()[..self.taken];
            let Some(left) = turn
                .checked_sub(so_far.len() / COMPARED)
                .filter(|own| *own > 0)
            else {
                return self.waits();
            };
            *turn = left;
            is_another = !raw.as_bytes().starts_with(so_far);
        }
        // One that is another again before there was enough of it is there as it comes, or a plugin that
        // goes on so would show an old text for ever.
        let mut stays = self.next.is_some() != is_another;
        if is_another {
            (self.reader, self.taken) = (how.reader(), 0);
            self.next = Some(Read::default());
        }
        self.raw = raw.clone();
        let rest = &raw[self.taken..];
        // No block comes to one that is cut.
        let ends = self.reader.is_cut();
        let by_turn = if ends { 0 } else { start_of(rest, *turn, LINE) };
        let by_turn = &rest[..by_turn];
        // With no room for both the one before goes.
        stays =
            stays && self.fits(by_turn, most.saturating_sub(self.read.weight())) == by_turn.len();
        let (taken, first) = self.reads(by_turn, most);
        let piece = &rest[..taken];
        let is_full = ends || taken < by_turn.len();
        let goes_on = !is_full && taken < rest.len();
        let so_far = self.next.as_ref().unwrap_or(&self.read);
        let is_as_it_was = (goes_on, is_full) == (so_far.goes_on, so_far.is_cut);
        if piece.is_empty() && is_as_it_was && !is_another {
            return;
        }
        *turn -= taken + LINE * piece.matches('\n').count();
        let read = self.read.then(so_far, first, &self.reader);
        let read = Read {
            size: self.taken,
            goes_on: goes_on && !read.is_cut,
            is_cut: is_full || read.is_cut,
            ..read
        };
        if stays && read.goes_on && read.count < self.read.count {
            self.next = Some(read);
            self.waits();
        } else {
            (self.read, self.next) = (Arc::new(read), None);
        }
    }

    /// Reads of `piece` what there is room for when all of it is held in no more than `most`: how
    /// many bytes that is, and the first block that is not as it was.
    fn reads(&mut self, piece: &str, most: usize) -> (usize, usize) {
        let (mut taken, mut first) = (0, self.reader.blocks().len());
        loop {
            // Once these are read it is known how many blocks they are, which leaves room for more.
            let more = self.fits(&piece[taken..], most);
            if more == 0 {
                return (taken, first);
            }
            self.reader.push(&piece[taken..][..more]);
            taken += more;
            self.taken += more;
            first = first.min(self.reader.read());
        }
    }

    /// How many bytes of `piece` there is room for: each line may be a block of its own, and so may
    /// what stands after the last one.
    fn fits(&self, piece: &str, most: usize) -> usize {
        if self.reader.is_cut() {
            return 0;
        }
        let held = self.taken + (self.reader.blocks().len() + 1) * BLOCK;
        start_of(piece, most.saturating_sub(held), BLOCK)
    }

    /// Its turn comes later. What was read of it before is there until then.
    fn waits(&mut self) {
        if !self.read.goes_on {
            Arc::make_mut(&mut self.read).goes_on = true;
        }
    }
}

/// How many bytes of `text`, from its start on, there is `room` for when each line takes `line` more.
fn start_of(text: &str, mut room: usize, line: usize) -> usize {
    let mut bytes = text.bytes();
    let end = bytes.position(|own| {
        let takes = 1 + if own == b'\n' { line } else { 0 };
        let left = room.checked_sub(takes);
        room = left.unwrap_or_default();
        left.is_none()
    });
    end.map_or(text.len(), |end| text.floor_char_boundary(end))
}

/// What reads the texts of one plugin that its trees show. It goes from one turn to the next; without
/// it they are read from their beginning again.
#[derive(Default)]
pub struct Readers {
    of: BTreeMap<Place, Reading>,
    is_behind: bool,
}

impl Readers {
    /// Reads as much as a turn may of what `shown` show of `values`; what none of them shows is let go
    /// of. Gives the values with what was read, if any of it is another now.
    pub fn read(&mut self, values: &Values, shown: &[Reads]) -> Option<Values> {
        let shown: BTreeSet<&Place> = shown.iter().flat_map(Reads::iter).collect();
        self.of.retain(|place, _| shown.contains(place));
        let (mut turn, mut read) = (TURN, BTreeMap::new());
        let mut held: usize = self.of.values().map(Reading::weight).sum();
        let mut has_room = false;
        for place in shown {
            let before = held;
            let Some(raw) = values.raw(&place.0) else {
                let gone = self.of.remove(place);
                held -= gone.map_or(0, |own| own.weight());
                has_room |= held < before;
                continue;
            };
            let own = self.of.entry(place.clone());
            let own = own.or_insert_with(|| Reading::new(place.1));
            held -= own.weight();
            own.takes(raw, place.1, &mut turn, MOST.saturating_sub(held));
            held += own.weight();
            has_room |= held < before;
            read.insert(place.clone(), own.read.clone());
        }
        // A text that was cut for want of room has a turn to go on in when another one gave some back. Each
        // does that once: what is held of it only grows until its plugin sets it again.
        let is_behind = |own: &Reading| own.read.goes_on || has_room && own.read.is_cut;
        self.is_behind = self.of.values().any(is_behind);
        values.with_read(read)
    }

    /// Whether the last turn left something for the next one.
    pub fn is_behind(&self) -> bool {
        self.is_behind
    }
}

#[cfg(test)]
mod tests;
