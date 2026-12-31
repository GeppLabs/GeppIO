//! A plugin's texts, one file per interface language, which its contributions and its views
//! name by key. `en` always; with `pt-BR`, both files hold exactly the same keys, so a text
//! forgotten in one language is a problem its author sees, never an English sentence in the
//! middle of a Portuguese screen. Without a `pt-BR` file the English texts are shown.
//!
//! Each file is read in this order, stopping at the first problem, each at a JSON pointer of
//! that file ([`ApiError::Texts`]):
//!
//! 1. the steps of every file of a plugin: size, one byte-order mark skipped, UTF-8, syntax,
//!    `kind` `geppio-plugin-texts`, `version` 1;
//! 2. the typed record: exactly `kind`, `version` and `texts`, an object of strings;
//! 3. at most [`TEXT_ENTRIES`](limits::TEXT_ENTRIES) texts (`TooMany` at `/texts`);
//! 4. each text in the bytes' order of the keys: its key's grammar (`Grammar` at `/texts`, the
//!    key not quoted; `Reserved` at the key), its text by the rules of a plugin's own area
//!    ([`check_surface`], `Text` at the key), then at most
//!    [`TEXT_PLACEHOLDERS`](limits::TEXT_PLACEHOLDERS) placeholders, each repetition counted
//!    (`TooMany` at the key).
//!
//! The English file is read whole, then the other one, then the keys are compared: the first
//! key in the bytes' order that one of them lacks is `TextMissing` in that language. Last, the
//! two texts of each key have the same placeholders `{0}` to `{7}`, in any order and repeated
//! or not: the first one that one of them lacks is `PlaceholderMissing` in that language, so a
//! value never disappears from a sentence in one language only.

use alloc::borrow::ToOwned;
use alloc::collections::BTreeMap;
use alloc::string::String;
use core::fmt;

use serde::{Deserialize, Serialize, Serializer};

use crate::error::{ApiError, GrammarProblem, ManifestProblem, Pointer};
use crate::id::{DataPath, RESERVED_NAME_PREFIX};
use crate::text::{Locale, check_surface, placeholders};
use crate::{TEXTS_FORMAT, file, limits};

/// The name of a text in a plugin's tables: `[a-z][a-z0-9_.]*` with no empty part before,
/// between or after its dots, at most 64 bytes; its first part is never
/// [`RESERVED_NAME_PREFIX`], where texts of the host's own may live later. An error may hold
/// one ([`crate::error`]), so the grammar stays this narrow.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextKey(String);

impl TextKey {
    /// Reads a key.
    pub fn parse(text: &str) -> Result<TextKey, GrammarProblem> {
        let is_part = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        let valid = text.len() <= limits::TEXT_KEY_BYTES
            && text.starts_with(|c: char| c.is_ascii_lowercase())
            && text.split('.').all(is_part);
        if !valid {
            return Err(GrammarProblem::Form);
        }
        if text.split('.').next() == Some(RESERVED_NAME_PREFIX) {
            return Err(GrammarProblem::Reserved);
        }
        Ok(TextKey(text.to_owned()))
    }

    /// The key's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Where its text is in a table.
    pub(crate) fn pointer(&self) -> Pointer {
        Pointer::root().key("texts").key(&self.0)
    }
}

impl Serialize for TextKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// The files of a plugin's text tables, as its manifest names them: never one file twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TextFiles {
    pub(crate) en: DataPath,
    #[serde(rename = "pt-BR", skip_serializing_if = "Option::is_none")]
    pub(crate) pt_br: Option<DataPath>,
}

impl TextFiles {
    /// The English table.
    pub fn en(&self) -> &DataPath {
        &self.en
    }

    /// The pt-BR table, if the plugin gives one.
    pub fn pt_br(&self) -> Option<&DataPath> {
        self.pt_br.as_ref()
    }
}

/// A text table as JSON, version 1.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TableV1 {
    kind: String,
    version: u64,
    texts: BTreeMap<String, String>,
}

/// One language's checked texts.
#[derive(Clone, PartialEq, Eq)]
pub struct TextTable(BTreeMap<TextKey, String>);

/// How many texts, and none of them: they keep the rules of the plugin's own area, which are
/// not those of a log.
impl fmt::Debug for TextTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TextTable({} texts)", self.0.len())
    }
}

impl TextTable {
    fn parse(bytes: &[u8], locale: Locale) -> Result<TextTable, ApiError> {
        let refuse = |path: Pointer, problem: ManifestProblem| ApiError::Texts {
            locale,
            path,
            problem,
        };
        let document = file::value(bytes, &TEXTS_FORMAT)
            .map_err(|problem| refuse(Pointer::root(), problem))?;
        let record: TableV1 = geppio_format::read_record(&document)
            .map_err(|_| refuse(Pointer::root(), ManifestProblem::Malformed))?;
        let list = Pointer::root().key("texts");
        if record.texts.len() > limits::TEXT_ENTRIES {
            let max = limits::TEXT_ENTRIES;
            return Err(refuse(list, ManifestProblem::TooMany { max }));
        }
        let mut texts = BTreeMap::new();
        for (name, text) in record.texts {
            let key = TextKey::parse(&name).map_err(|problem| {
                // A reserved key is within the form of one, so it may be named.
                let path = match problem {
                    GrammarProblem::Reserved => list.key(&name),
                    _ => list.clone(),
                };
                refuse(path, problem.into())
            })?;
            check_surface(&text, limits::TEXT_VALUE_UNITS)
                .map_err(|problem| refuse(key.pointer(), ManifestProblem::Text(problem)))?;
            let max = limits::TEXT_PLACEHOLDERS;
            if placeholders(&text).count() > max {
                return Err(refuse(key.pointer(), ManifestProblem::TooMany { max }));
            }
            texts.insert(key, text);
        }
        Ok(TextTable(texts))
    }

    /// The text of `key`, for the plugin's own area alone: it keeps the rules of that area, not
    /// those of a text the host shows among its own. That one comes from
    /// [`Manifest::shown`](crate::Manifest::shown).
    pub fn get(&self, key: &TextKey) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// Each key and its text, in the bytes' order of the keys.
    pub fn iter(&self) -> impl Iterator<Item = (&TextKey, &str)> {
        self.0.iter().map(|(key, text)| (key, text.as_str()))
    }

    /// The first key of this table that `other` lacks.
    fn first_missing_in(&self, other: &TextTable) -> Option<&TextKey> {
        self.0.keys().find(|key| !other.0.contains_key(*key))
    }
}

/// A plugin's checked texts. [`Texts::parse`] alone builds one with any text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texts {
    en: TextTable,
    pt_br: Option<TextTable>,
}

impl Texts {
    /// Those of a plugin without text tables, which contributes nothing.
    pub fn none() -> Texts {
        Texts {
            en: TextTable(BTreeMap::new()),
            pt_br: None,
        }
    }

    /// Reads the English table and the pt-BR one, if the plugin gives one.
    pub fn parse(en: &[u8], pt_br: Option<&[u8]>) -> Result<Texts, ApiError> {
        let en = TextTable::parse(en, Locale::En)?;
        let pt_br = pt_br
            .map(|bytes| TextTable::parse(bytes, Locale::PtBr))
            .transpose()?;
        if let Some(other) = &pt_br {
            same_keys(&en, other)?;
            same_placeholders(&en, other)?;
        }
        Ok(Texts { en, pt_br })
    }

    /// The table of `locale`, if the plugin gives one.
    pub fn table(&self, locale: Locale) -> Option<&TextTable> {
        match locale {
            Locale::En => Some(&self.en),
            Locale::PtBr => self.pt_br.as_ref(),
        }
    }

    /// The text of `key` to show in `locale`, its own, else English, and in the plugin's own
    /// area alone ([`TextTable::get`]).
    pub fn get(&self, key: &TextKey, locale: Locale) -> Option<&str> {
        self.table(locale).unwrap_or(&self.en).get(key)
    }
}

/// Whether both languages hold the same keys. The language that lacks the first one, in the
/// bytes' order of the keys, is the one the problem names.
fn same_keys(en: &TextTable, pt_br: &TextTable) -> Result<(), ApiError> {
    let (locale, key) = match (en.first_missing_in(pt_br), pt_br.first_missing_in(en)) {
        (None, None) => return Ok(()),
        (Some(key), Some(other)) if other < key => (Locale::En, other),
        (Some(key), _) => (Locale::PtBr, key),
        (None, Some(key)) => (Locale::En, key),
    };
    Err(ApiError::Texts {
        locale,
        path: key.pointer(),
        problem: ManifestProblem::TextMissing,
    })
}

/// Whether the two texts of each key have the same placeholders. The keys are the same.
fn same_placeholders(en: &TextTable, pt_br: &TextTable) -> Result<(), ApiError> {
    // A bit for each of the eight numbers.
    let set = |text: &str| placeholders(text).fold(0_u8, |set, index| set | 1 << index);
    for (key, text) in en.iter() {
        let own = set(text);
        let differ = own ^ pt_br.get(key).map_or(0, set);
        if differ != 0 {
            // The lowest one that only one of them has: the other language is at fault.
            let first = differ.isolate_lowest_one();
            let locale = if own & first == 0 {
                Locale::En
            } else {
                Locale::PtBr
            };
            return Err(ApiError::Texts {
                locale,
                path: key.pointer(),
                problem: ManifestProblem::PlaceholderMissing,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
