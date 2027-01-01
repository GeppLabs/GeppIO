//! The values a node's fields hold. Each is checked by the reader of a tree; what a person or
//! a program wrote ([`Data`], [`NodeKey`]) never appears in a log, so its `Debug` says only how
//! long it is.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;

use super::draw::{Lines, drawable};
use super::kind::ColorToken;
use crate::bind::Binding;
use crate::error::GrammarProblem;
use crate::id::data_key;
use crate::limits;
use crate::table::TextKey;

/// The key of a node, an option or a row: data of the plugin (often a name of its own records),
/// with the grammar of a storage key, so its length in JSON is its own.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeKey(String);

impl NodeKey {
    /// Reads a key.
    pub fn parse(text: &str) -> Result<NodeKey, GrammarProblem> {
        data_key(text)?;
        Ok(NodeKey(text.to_owned()))
    }

    /// The key's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeKey({} bytes)", self.0.len())
    }
}

/// What a person or a program wrote: at most [`limits::TEXT_DATA_UNITS`] UTF-16 units, any
/// character. It has no way to be read as text by accident: [`Data::raw`] to keep, compare or
/// give back, [`Data::drawn`] for anything a person reads.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Data(String);

impl Data {
    /// The text, if it is not too long.
    pub fn new(text: &str) -> Option<Data> {
        (text.encode_utf16().count() <= limits::TEXT_DATA_UNITS).then(|| Data(text.to_owned()))
    }

    /// The text as it was written.
    pub fn raw(&self) -> &str {
        &self.0
    }

    /// The text as it is drawn or announced, in a place of so many lines.
    pub fn drawn(&self, lines: Lines) -> String {
        drawable(&self.0, lines)
    }
}

impl fmt::Debug for Data {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Data({} bytes)", self.0.len())
    }
}

/// A text that a plugin sets in the host ([`SourceValue`](crate::protocol::SourceValue)): as
/// [`Data`], but at most [`limits::UI_TEXT_UNITS`] UTF-16 units, and shared by all who hold it. It
/// knows how long it is, so that what comes at its end costs no look at the whole.
#[derive(Clone, Default, Eq)]
pub struct LongText {
    text: Arc<str>,
    units: usize,
}

impl PartialEq for LongText {
    fn eq(&self, other: &LongText) -> bool {
        // One that is shared is not looked into.
        Arc::ptr_eq(&self.text, &other.text) || self.text == other.text
    }
}

impl LongText {
    /// The text, if it is not too long.
    pub fn new(text: &str) -> Option<LongText> {
        let units = text.encode_utf16().count();
        (units <= limits::UI_TEXT_UNITS).then(|| LongText {
            text: Arc::from(text),
            units,
        })
    }

    /// This text and then `more`, if that is not too long. With nothing in `more` it is this one,
    /// shared.
    pub fn then(&self, more: &LongText) -> Option<LongText> {
        if more.units == 0 {
            return Some(self.clone());
        }
        let units = self.units + more.units;
        (units <= limits::UI_TEXT_UNITS).then(|| LongText {
            text: Arc::from([&*self.text, &*more.text].concat()),
            units,
        })
    }

    /// The text as it was written.
    pub fn raw(&self) -> &Arc<str> {
        &self.text
    }

    /// How many UTF-16 units it has.
    pub fn units(&self) -> usize {
        self.units
    }

    /// The text as a node without a format of its own draws or announces it, in a place of so many
    /// lines.
    pub fn drawn(&self, lines: Lines) -> String {
        drawable(&self.text, lines)
    }
}

impl fmt::Debug for LongText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LongText({} bytes)", self.text.len())
    }
}

/// What a `richText` or a `codeBlock` holds: never a text of the tables, since an argument in one
/// could change the format of what is around it. It is not drawn as it is but read, and what is read
/// marks by its own rules what nobody would see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// `{"data": …}`.
    Data(Data),
    /// `{"bind": source.field}`: a value the plugin sets in the host, of any length it may have.
    Bound(Binding),
}

/// The word by which a program names the language of a code: 1 to 32 of `a` to `z`, `0` to `9`, `+`,
/// `#`, `.` and `-`. The person never sees it: a code is named by the host's own word for a language
/// that it knows.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Language(String);

impl Language {
    /// Reads a word.
    pub(super) fn parse(text: &str) -> Result<Language, GrammarProblem> {
        let part = |b: u8| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'#' | b'.' | b'-')
        };
        let length = 1..=limits::LANGUAGE_BYTES;
        if length.contains(&text.len()) && text.bytes().all(part) {
            Ok(Language(text.to_owned()))
        } else {
            Err(GrammarProblem::Form)
        }
    }

    /// The word.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Language({} bytes)", self.0.len())
    }
}

/// A text a node shows. Never a bare string, so nobody writes a sentence of the interface where
/// it cannot be translated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    /// `{"text": key, "args"?: […]}`: a text of the plugin's tables in the person's language,
    /// with its placeholders `{0}` to `{7}` replaced once, from left to right.
    Key {
        /// The text's key.
        key: TextKey,
        /// What takes the placeholders' places; a placeholder without one stays as written.
        args: Vec<Data>,
    },
    /// `{"data": …}`: shown as it was written.
    Data(Data),
    /// `{"bind": source.field, "text"?: key}`: a value the plugin sets in the host.
    Bound {
        /// Where the value is.
        bind: Binding,
        /// The key of what shows until there is one.
        text: Option<TextKey>,
    },
}

impl Text {
    /// The key of the plugin's tables it names, if any.
    pub fn key(&self) -> Option<&TextKey> {
        match self {
            Text::Key { key, .. } => Some(key),
            Text::Bound { text, .. } => text.as_ref(),
            Text::Data(_) => None,
        }
    }
}

/// Yes or no: `true`, `false` or `{"bind": source.field}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Flag {
    /// This one.
    Fixed(bool),
    /// The value the plugin sets in the host.
    Bound(Binding),
}

impl Flag {
    /// Whether it is on. `set` says so of a value the plugin sets: one it did not set, or that is
    /// a text, is not.
    pub fn is_on(&self, set: impl Fn(&Binding) -> bool) -> bool {
        match self {
            Flag::Fixed(on) => *on,
            Flag::Bound(bind) => set(bind),
        }
    }
}

/// Logical pixels, 0 to [`limits::LENGTH_MAX`], fractions allowed.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Length(f64);

impl Length {
    /// No length.
    pub const ZERO: Length = Length(0.0);

    /// The length of `pixels`, if it is in range.
    pub fn new(pixels: f64) -> Option<Length> {
        // The sum writes a negative zero as zero.
        (0.0..=limits::LENGTH_MAX)
            .contains(&pixels)
            .then_some(Length(pixels + 0.0))
    }

    /// The number of logical pixels.
    pub fn pixels(self) -> f64 {
        self.0
    }
}

/// A colour: a token of the person's theme, or a literal that no theme changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    /// By its meaning.
    Token(ColorToken),
    /// `#rrggbb` or `#rrggbbaa`: red, green, blue and opacity.
    Literal([u8; 4]),
}

impl Color {
    /// The literal written `#` and `digits`, in lowercase.
    pub(super) fn literal(digits: &str) -> Result<Color, GrammarProblem> {
        let mut literal = [0, 0, 0, 0xff];
        let lowercase = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(lowercase) {
            return Err(GrammarProblem::Form);
        }
        for (part, pair) in literal.iter_mut().zip(digits.as_bytes().chunks(2)) {
            *part = core::str::from_utf8(pair)
                .ok()
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or(GrammarProblem::Form)?;
        }
        Ok(Color::Literal(literal))
    }
}

/// Where something happened, or what takes the focus: a node by its key, a row of a list, or a
/// node inside a row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    list: Option<NodeKey>,
    row: Option<NodeKey>,
    key: NodeKey,
}

impl Target {
    /// The node `key`, outside rows.
    pub fn node(key: NodeKey) -> Target {
        Target {
            list: None,
            row: None,
            key,
        }
    }

    /// The row `key` of `list`.
    pub fn row_of(list: NodeKey, key: NodeKey) -> Target {
        Target {
            list: Some(list),
            row: None,
            key,
        }
    }

    /// The node `key` inside the row `row` of `list`.
    pub fn in_row(list: NodeKey, row: NodeKey, key: NodeKey) -> Target {
        Target {
            list: Some(list),
            row: Some(row),
            key,
        }
    }

    /// The list, when it is a row or is in one.
    pub fn list(&self) -> Option<&NodeKey> {
        self.list.as_ref()
    }

    /// The row it is in.
    pub fn row(&self) -> Option<&NodeKey> {
        self.row.as_ref()
    }

    /// The node's own key.
    pub fn key(&self) -> &NodeKey {
        &self.key
    }
}

#[cfg(test)]
mod tests;
