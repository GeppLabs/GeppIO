//! The entries of a repository's index, read here instead of listed by Git. What Git's status
//! then reads is an index written from them ([`Entries::written`]), so the entries that were
//! checked and the ones it acts on are the same. Only before a write does Git read the index as
//! it is.
//!
//! The index is not trusted. Every length is checked against the bytes there are, nothing is
//! set aside for a number the index only claims, the work is one pass over its bytes, and the
//! entries, their names and the folders those are in have a bound. What this reader does not
//! know (a mode, a mark, an extension Git must understand) refuses; an extension that Git may
//! pass over is passed over, the ones it knows among them.
//!
//! Versions 2 to 4 of both object formats are read, with or without a checksum. Two things in
//! an index stand for entries kept elsewhere: a split index names another file, and refuses; a
//! sparse one names folders by their trees, which only Git can list ([`Entries::sparse`]).

use super::failure::GitFailure;
use super::format::ObjectFormat;
use super::index::header;
use super::limits::NAMES;
use super::listing::{Tracked, follows, weight};
use super::names::Names;
use super::status::relative_name;

/// An entry's file details before its object name: its times, device, inode, mode, owner and
/// size.
const DETAILS: usize = 40;
/// Where its mode stands in them.
const MODE: usize = 24;

/// An entry's flags: its stage, whether [`Entries::marks`] follow, and its name's length, or
/// this much where it is longer.
const STAGE: u16 = 0x3000;
const EXTENDED: u16 = 0x4000;
const LENGTH: u16 = 0x0fff;
/// An entry's marks: to be skipped (skip-worktree), and only intended (intent-to-add).
const SKIP: u16 = 0x4000;
const INTENDED: u16 = 0x2000;

/// The most extensions an index has here. Git knows eight.
const EXTENSIONS: usize = 32;
/// The mode of a sparse index's folder.
const FOLDER: &str = "040000";

/// See the module documentation.
#[derive(Clone, Debug)]
pub struct Entries<'a> {
    format: ObjectFormat,
    /// Every entry, in the index's order. A sparse index's folder has a name ending in `/`.
    listed: Vec<Tracked>,
    /// The bytes of each up to its marks: its details, its object name and its flags.
    fixed: Vec<&'a [u8]>,
    marks: Vec<u16>,
    sparse: bool,
    /// Whether it is of version 2 or 3, has a checksum, and has no extension but the cache of
    /// trees.
    plain: bool,
}

/// What is left to read. Every reading answers `None` where the bytes end first.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn number(&mut self) -> Option<usize> {
        self.array().map(|bytes| u32::from_be_bytes(bytes) as usize)
    }

    /// The bytes before the next `end`, which is passed over.
    fn until(&mut self, end: u8) -> Option<&'a [u8]> {
        let taken = self.take(self.0.iter().position(|&b| b == end)?)?;
        self.take(1)?;
        Some(taken)
    }

    /// How much of the name before it an entry of version 4 leaves out, at most `most`.
    fn dropped(&mut self, most: usize) -> Option<usize> {
        let mut dropped = 0;
        loop {
            let [byte] = self.array()?;
            dropped += usize::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                return (dropped <= most).then_some(dropped);
            }
            // Each further byte makes the number larger, so this ends the reading too.
            if dropped > most {
                return None;
            }
            dropped = (dropped + 1) << 7;
        }
    }
}

/// The entries of the index `bytes` of a repository of `format`, at most `limit` of them.
pub fn entries(
    bytes: &[u8],
    format: ObjectFormat,
    limit: usize,
) -> Result<Entries<'_>, GitFailure> {
    read(bytes, format, limit, NAMES)
}

/// [`entries`], with the bound of all their names together ([`NAMES`]).
fn read(
    bytes: &[u8],
    format: ObjectFormat,
    limit: usize,
    names: usize,
) -> Result<Entries<'_>, GitFailure> {
    let refuse = GitFailure::unsupported;
    let (version, end) = header(bytes, format).ok_or_else(refuse)?;
    let (body, trailer) = bytes.split_at(end);
    // Git does not check the checksum itself. It writes zeros in its place where it is told to
    // leave it out.
    let summed = trailer.iter().any(|&b| b != 0);
    if summed && format.digest(body) != trailer {
        return Err(refuse());
    }
    let mut cursor = Cursor(&body[8..]);
    let count = cursor.number().ok_or_else(refuse)?;
    // Each takes at least its fixed bytes and one more.
    if count > cursor.0.len() / (DETAILS + format.bytes() + 3) {
        return Err(refuse());
    }
    if count > limit {
        return Err(GitFailure::limit());
    }
    let mut entries = Entries {
        format,
        listed: Vec::new(),
        fixed: Vec::new(),
        marks: Vec::new(),
        sparse: false,
        plain: summed && version < 4,
    };
    let (mut name, mut total) = (Vec::new(), 0);
    for _ in 0..count {
        let entry = entries.entry(version, &mut cursor, &mut name);
        total += entry.ok_or_else(refuse)?;
        if total > names {
            return Err(GitFailure::limit());
        }
    }
    entries.extensions(&mut cursor).ok_or_else(refuse)?;
    let folders = entries.listed.iter().any(|entry| entry.mode == FOLDER);
    if folders && !entries.sparse {
        return Err(refuse());
    }
    Ok(entries)
}

/// The modes an entry has, as Git prints them.
fn mode(number: usize) -> Option<&'static str> {
    Some(match number {
        0o100_644 => "100644",
        0o100_755 => "100755",
        0o120_000 => "120000",
        0o160_000 => "160000",
        0o040_000 => FOLDER,
        _ => return None,
    })
}

impl<'a> Entries<'a> {
    /// The entries, in the order Git keeps them: strictly by name and stage. Git finds one by
    /// halving the list, so it would miss one out of order.
    pub fn listed(&self) -> &[Tracked] {
        &self.listed
    }

    /// Whether folders may stand for their files here: only Git can tell those.
    pub fn sparse(&self) -> bool {
        self.sparse
    }

    /// Whether [`super::index::ordinary`] takes this index, whose [`listed`](Self::listed)
    /// entries `names` holds. It tells what a status offers; a write reads the index again with
    /// that function alone.
    pub fn ordinary(&self, names: &Names) -> bool {
        self.plain
            && names.plain()
            && self.fixed.iter().zip(&self.listed).all(|(fixed, entry)| {
                let (object, flags) = fixed[DETAILS..].split_at(self.format.bytes());
                matches!(entry.mode, "100644" | "100755")
                    && object.iter().any(|&b| b != 0)
                    // No stage, no mark ([`EXTENDED`]) and not to be taken for unchanged.
                    && flags[0] & 0xf0 == 0
                    && entry.name.len() <= LENGTH.into()
            })
    }

    /// Reads one entry and gives its [`weight`]; `name`: the bytes of the last one's name, then
    /// of this one's. `None` refuses the index.
    fn entry(
        &mut self,
        version: u32,
        cursor: &mut Cursor<'a>,
        name: &mut Vec<u8>,
    ) -> Option<usize> {
        let start = cursor.0.len();
        let fixed = cursor.take(DETAILS + self.format.bytes() + 2)?;
        let mut parts = Cursor(&fixed[MODE..]);
        let mode = mode(parts.number()?)?;
        let flags = u16::from_be_bytes(*fixed.last_chunk()?);
        let marks = match flags & EXTENDED {
            0 => 0,
            _ if version < 3 => return None,
            _ => u16::from_be_bytes(cursor.array()?),
        };
        if marks & !(SKIP | INTENDED) != 0 {
            return None;
        }
        let kept = match version {
            4 => name.len() - cursor.dropped(name.len())?,
            _ => 0,
        };
        let own = cursor.until(0)?;
        if version < 4 {
            // Zeros up to a multiple of eight bytes.
            let read = start - cursor.0.len();
            let padding = cursor.take(read.next_multiple_of(8) - read)?;
            if padding.iter().any(|&b| b != 0) {
                return None;
            }
        }
        let length = kept + own.len();
        if usize::from(flags & LENGTH) != length.min(LENGTH.into()) {
            return None;
        }
        let stage = ((flags & STAGE) >> 12) as u8;
        name.truncate(kept);
        name.extend_from_slice(own);
        let text = std::str::from_utf8(name).ok()?;
        let path = match mode {
            FOLDER if stage == 0 && marks == SKIP => text.strip_suffix('/')?,
            FOLDER => return None,
            _ => text,
        };
        if !relative_name(path) {
            return None;
        }
        let entry = Tracked {
            mode,
            name: text.to_owned(),
            stage,
            skipped: stage == 0 && marks & SKIP != 0,
        };
        let before = self.listed.last();
        if !follows(before, &entry) {
            return None;
        }
        let weight = weight(before, &entry);
        self.listed.push(entry);
        self.fixed.push(fixed);
        self.marks.push(marks);
        Some(weight)
    }

    /// Reads the extensions after the entries, up to the end. Git passes over the ones it does
    /// not know whose name starts with a capital letter, and so does this; it must understand
    /// every other. `None` refuses the index.
    fn extensions(&mut self, cursor: &mut Cursor<'a>) -> Option<()> {
        let mut seen: Vec<[u8; 4]> = Vec::new();
        while !cursor.0.is_empty() {
            let name: [u8; 4] = cursor.array()?;
            let length = cursor.number()?;
            let data = cursor.take(length)?;
            if seen.contains(&name) || seen.len() == EXTENSIONS {
                return None;
            }
            seen.push(name);
            self.plain &= &name == b"TREE";
            match &name {
                b"sdir" if data.is_empty() => self.sparse = true,
                _ if name[0].is_ascii_uppercase() => {}
                // `link`, which names the file a split index shares, among them.
                _ => return None,
            }
        }
        Some(())
    }
}

mod write;

#[cfg(test)]
mod tests;
