//! A plugin's texts: its display texts (its name, its purposes and what the host's own
//! screens show of its contributions, in the interface languages), the texts of its own
//! areas ([`check_surface`]) and the free texts it sends the host ([`PluginText`]).
//!
//! Display texts appear inside screens the host draws (consent, the plugin manager), so they
//! must not be able to imitate the host's text or layout: one line, no control, separator,
//! direction override or isolate, no format character, nothing invisible that could hide or
//! reorder words, no long stack of combining marks drawn over neighbouring lines, no
//! quotation mark the host's own templates put around plugin text, no private-use character
//! the host's icon font could draw as a host glyph, no replacement character; a plugin's
//! name, a contribution's title and a status item's text never name GeppIO.
//!
//! **Binding display rule for hosts.** Plugin text is always drawn as its own isolated run
//! with its own direction, clipped to its line, never concatenated into host text beyond the
//! single-pass placeholder. A purpose is shown only after the host's own sentence, quoted and
//! attributed to the plugin by name and provenance. What the host shows of a contribution
//! ([`Shown`](crate::Shown)) goes with the plugin's name too: beside it in the catalog, before
//! it in the tooltip and the accessible name of a panel's button and of a status item.
//! Look-alike letters of other scripts are not refused (that needs tables this crate does not
//! hold); the attribution answers them.

mod marks;

use alloc::string::String;

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use crate::error::TextProblem;
use marks::COMBINING;

/// An interface language a plugin may give its texts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Locale {
    /// `en`, required in every text.
    En,
    /// `pt-BR`, optional.
    PtBr,
}

impl Locale {
    /// Every locale, in the order the declaration file lists them.
    pub const ALL: &[Locale] = &[Locale::En, Locale::PtBr];

    /// Its key in a localized text and in frames.
    pub fn name(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::PtBr => "pt-BR",
        }
    }

    /// The minor that introduced it.
    pub fn since(self) -> u16 {
        0
    }

    /// The locale named `name`.
    pub fn parse(name: &str) -> Option<Locale> {
        Locale::ALL
            .iter()
            .copied()
            .find(|locale| locale.name() == name)
    }
}

/// A display text in each interface language: `en` always, `pt-BR` optionally. The host shows
/// the text of its interface language when there is one, else `en`; it never translates a
/// plugin's texts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LocalText {
    en: String,
    pt_br: Option<String>,
}

impl LocalText {
    /// Checks both texts against the display rules with at most `max_units` UTF-16 units each.
    /// The locale whose text breaks them, and why.
    pub fn new(
        en: String,
        pt_br: Option<String>,
        max_units: usize,
    ) -> Result<LocalText, (Locale, TextProblem)> {
        check(&en, max_units).map_err(|problem| (Locale::En, problem))?;
        if let Some(text) = &pt_br {
            check(text, max_units).map_err(|problem| (Locale::PtBr, problem))?;
        }
        Ok(LocalText { en, pt_br })
    }

    /// The English text.
    pub fn en(&self) -> &str {
        &self.en
    }

    /// The pt-BR text, if the plugin gave one.
    pub fn pt_br(&self) -> Option<&str> {
        self.pt_br.as_deref()
    }

    /// The text to show in `locale`: its own, else English.
    pub fn get(&self, locale: Locale) -> &str {
        match locale {
            Locale::PtBr => self.pt_br.as_deref().unwrap_or(&self.en),
            Locale::En => &self.en,
        }
    }

    /// Each locale's text.
    pub fn texts(&self) -> impl Iterator<Item = (Locale, &str)> {
        let pt_br = self.pt_br.as_deref().map(|text| (Locale::PtBr, text));
        core::iter::once((Locale::En, self.en.as_str())).chain(pt_br)
    }
}

impl Serialize for LocalText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("en", &self.en)?;
        if let Some(text) = &self.pt_br {
            map.serialize_entry("pt-BR", text)?;
        }
        map.end()
    }
}

/// The space characters a text may not start or end with.
pub const SPACES: &[char] = &[
    ' ', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}',
    '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{202f}', '\u{205f}',
    '\u{3000}',
];

/// Code points that are not visible text, as inclusive ranges, besides every noncharacter
/// (`U+xxFFFE`, `U+xxFFFF`): controls, separators, format and direction characters, fillers
/// and joiners, variation selectors, tags, private use, specials. Refused in display texts;
/// written as escapes in [`PluginText::escaped`].
pub const INVISIBLE: &[(u32, u32)] = &[
    (0x0000, 0x001f),     // C0 controls
    (0x007f, 0x007f),     // DEL
    (0x0080, 0x009f),     // C1 controls
    (0x00ad, 0x00ad),     // soft hyphen
    (0x034f, 0x034f),     // combining grapheme joiner
    (0x0600, 0x0605),     // Arabic number signs and their format characters
    (0x061c, 0x061c),     // Arabic letter mark
    (0x06dd, 0x06dd),     // Arabic end of ayah
    (0x070f, 0x070f),     // Syriac abbreviation mark
    (0x0890, 0x0891),     // Arabic pound and piastre marks above
    (0x08e2, 0x08e2),     // Arabic disputed end of ayah
    (0x115f, 0x1160),     // Hangul fillers
    (0x17b4, 0x17b5),     // Khmer inherent vowels
    (0x180b, 0x180f),     // Mongolian variation selectors and vowel separator
    (0x200b, 0x200f),     // zero widths, direction marks
    (0x2028, 0x202e),     // line and paragraph separators, embeddings and overrides
    (0x2060, 0x206f),     // word joiner, invisible operators, isolates
    (0x2800, 0x2800),     // braille blank
    (0x3164, 0x3164),     // Hangul filler
    (0xe000, 0xf8ff),     // private use
    (0xfdd0, 0xfdef),     // noncharacters
    (0xfe00, 0xfe0f),     // variation selectors
    (0xfeff, 0xfeff),     // zero-width no-break space (byte-order mark)
    (0xffa0, 0xffa0),     // halfwidth Hangul filler
    (0xfff0, 0xffff),     // specials, replacement character
    (0x110bd, 0x110bd),   // Kaithi number sign
    (0x110cd, 0x110cd),   // Kaithi number sign above
    (0x13430, 0x13442),   // Egyptian hieroglyph format controls and blanks
    (0x1bca0, 0x1bca3),   // shorthand format controls
    (0x1d159, 0x1d159),   // musical null notehead
    (0x1d173, 0x1d17a),   // musical formatting
    (0xe0000, 0xe0fff),   // tags, variation selectors supplement
    (0xf0000, 0xfffff),   // plane 15, private use
    (0x100000, 0x10ffff), // plane 16, private use
];

/// Quotation marks the host's templates put, or could put, around plugin text: a display
/// text holding one could close the host's quotation and go on as host text.
pub const QUOTES: &[(u32, u32)] = &[
    (0x00ab, 0x00ab), // left-pointing double angle quotation mark
    (0x00bb, 0x00bb), // right-pointing double angle quotation mark
    (0x201c, 0x201f), // double quotation marks, curly, low and reversed
    (0x2039, 0x203a), // single angle quotation marks
    (0x300c, 0x300f), // corner brackets, white corner brackets
    (0x301d, 0x301f), // double prime quotation marks
    (0xfe41, 0xfe44), // vertical corner brackets
    (0xff02, 0xff02), // fullwidth quotation mark
    (0xff62, 0xff63), // halfwidth corner brackets
];

/// The most combining marks in a row, of which each stands over, under or around the letter before: as
/// many as an ordinary word has in some scripts, such as the Burmese one.
pub const MAX_MARKS: usize = 4;

/// What a plugin's name, a contribution's title and a status item's text may not contain, in
/// any letter case: the names of the host and of its publisher.
pub const RESERVED_IN_NAMES: &[&str] = &["geppio", "gepplabs"];

/// Whether `character` is in `table`, whose ranges are in order.
fn within(table: &[(u32, u32)], character: char) -> bool {
    let code = u32::from(character);
    let next = table.partition_point(|(_, last)| *last < code);
    table.get(next).is_some_and(|(first, _)| *first <= code)
}

/// Whether `character` is not visible text: [`INVISIBLE`] or a noncharacter.
pub fn invisible(character: char) -> bool {
    u32::from(character) & 0xfffe == 0xfffe || within(INVISIBLE, character)
}

/// Whether `character` is refused in a display text: [`invisible`] or one of [`QUOTES`].
pub fn refused(character: char) -> bool {
    invisible(character) || within(QUOTES, character)
}

/// Whether `character` is a combining mark, of any script: one that is drawn over, under or around
/// the letter before it. A [`joiner`] is none, though it is one by its category: nothing is drawn
/// for it.
pub fn combining(character: char) -> bool {
    let code = u32::from(character);
    // Edges before it: an odd number of them is within a range.
    let before = COMBINING.partition_point(|edge| *edge < code);
    (before % 2 == 1 || COMBINING.get(before) == Some(&code)) && !joiner(character)
}

/// Checks a display text, in this order: 1 to `max_units` UTF-16 units
/// ([`TextProblem::Empty`], [`TextProblem::TooLong`]), no refused character
/// ([`TextProblem::Character`]), at most [`MAX_MARKS`] combining marks in a row
/// ([`TextProblem::Marks`]), no space character at either end ([`TextProblem::Edge`]).
pub fn check(text: &str, max_units: usize) -> Result<(), TextProblem> {
    length(text, max_units)?;
    if text.chars().any(refused) {
        return Err(TextProblem::Character);
    }
    marks(text.chars())?;
    let space = |c: char| SPACES.contains(&c);
    if text.starts_with(space) || text.ends_with(space) {
        return Err(TextProblem::Edge);
    }
    Ok(())
}

/// Checks a text drawn only inside the plugin's own area, in the order of [`check`]. No
/// quotation of the host is around it and it is laid out in lines of its own, so it may hold
/// [`QUOTES`], a line feed and spaces at its ends, and the joiners ([`joiner`]) that several
/// scripts and many emoji need. A text of only spaces, line feeds and joiners is
/// [`TextProblem::Empty`]: a control labelled with it would have no name. Every other
/// [`invisible`] character is refused, and so are more than [`MAX_MARKS`] combining marks in a
/// row, a joiner between two of them not ending the row.
pub fn check_surface(text: &str, max_units: usize) -> Result<(), TextProblem> {
    let blank = |c: char| c == '\n' || joiner(c) || SPACES.contains(&c);
    if text.chars().all(blank) {
        return Err(TextProblem::Empty);
    }
    length(text, max_units)?;
    if text
        .chars()
        .any(|c| c != '\n' && !joiner(c) && invisible(c))
    {
        return Err(TextProblem::Character);
    }
    marks(text.chars().filter(|c| !joiner(*c)))
}

/// Whether `character` is the zero width non-joiner, the zero width joiner or a variation
/// selector: invisible, and part of how some texts are written.
pub fn joiner(character: char) -> bool {
    matches!(character, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}')
}

/// The first placeholder of `text` with a number below `count`: what is before it, its number,
/// what is after it. A placeholder is one digit between braces, `{0}` to `{7}`, and is written
/// no other way; a `{` that opens none is a character like any other.
pub(crate) fn placeholder(text: &str, count: usize) -> Option<(&str, usize, &str)> {
    text.match_indices('{').find_map(|(open, _)| {
        let (before, from) = text.split_at_checked(open)?;
        let mut rest = from.chars();
        rest.next();
        let index = usize::try_from(rest.next()?.to_digit(10)?).ok()?;
        (index < count && rest.next() == Some('}')).then_some((before, index, rest.as_str()))
    })
}

/// The numbers of the placeholders of `text`, `{0}` to `{7}`, in its order and each as often as
/// it is there: what [`filled`](crate::view::filled) replaces.
pub fn placeholders(text: &str) -> impl Iterator<Item = usize> {
    let mut rest = text;
    core::iter::from_fn(move || {
        let (_, index, after) = placeholder(rest, crate::limits::TEXT_ARGS)?;
        rest = after;
        Some(index)
    })
}

/// 1 to `max_units` UTF-16 units.
fn length(text: &str, max_units: usize) -> Result<(), TextProblem> {
    match units(text) {
        0 => Err(TextProblem::Empty),
        units if units > max_units => Err(TextProblem::TooLong),
        _ => Ok(()),
    }
}

/// At most [`MAX_MARKS`] combining marks in a row.
fn marks(characters: impl Iterator<Item = char>) -> Result<(), TextProblem> {
    let mut marks = 0;
    for character in characters {
        marks = if combining(character) { marks + 1 } else { 0 };
        if marks > MAX_MARKS {
            return Err(TextProblem::Marks);
        }
    }
    Ok(())
}

/// Whether `text` contains one of [`RESERVED_IN_NAMES`], ASCII letters in any case.
pub fn reserved_name(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    RESERVED_IN_NAMES.iter().any(|name| lower.contains(name))
}

/// The number of UTF-16 units of `text`.
pub fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A free text a plugin sent the host: a log line, the exception of a failed start, the
/// message of a provider's failure. Bounded by its field's limit, otherwise anything: it is
/// data from a plugin, never text of the host. It has no `Display` and no way to be read as a
/// `str` by accident: [`PluginText::raw`] for structured storage, [`PluginText::escaped`] for
/// anything a person reads.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct PluginText(String);

impl PluginText {
    /// The text, when it is at most `max_units` UTF-16 units and at most
    /// [`limits::LOG_UNITS`](crate::limits::LOG_UNITS), the longest such field.
    pub fn new(text: &str, max_units: usize) -> Option<PluginText> {
        let units = units(text);
        (units <= max_units && units <= crate::limits::LOG_UNITS).then(|| PluginText(text.into()))
    }

    /// The text as the plugin wrote it, for structured storage (a log record's field).
    pub fn raw(&self) -> &str {
        &self.0
    }

    /// The text for a person to read: a backslash as `\\`, and every [`invisible`] character
    /// (controls and escape sequences, line and paragraph separators, direction and format
    /// characters) as `\u{…}`, so nothing in it can move, hide or restyle what is around it.
    pub fn escaped(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for character in self.0.chars() {
            if character == '\\' {
                out.push_str("\\\\");
            } else if invisible(character) {
                out.push('\\');
                out.push_str(&alloc::format!("u{{{:x}}}", u32::from(character)));
            } else {
                out.push(character);
            }
        }
        out
    }
}

impl core::fmt::Debug for PluginText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "PluginText({:?})", self.escaped())
    }
}

impl Serialize for PluginText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

#[cfg(test)]
mod tests;
