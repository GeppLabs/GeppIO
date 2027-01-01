//! Identifiers and their grammars. All are ASCII except a storage key, compared byte for
//! byte: nothing is case-folded, trimmed, normalised or decoded before a comparison, and a
//! spelling that is not canonical is refused, never rewritten.

use alloc::borrow::ToOwned;
use alloc::string::String;
use core::fmt;

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::error::GrammarProblem;
use crate::limits;

/// The first segment of the ids of official plugins ([`Pinned`](crate::Pinned)).
pub(crate) const OFFICIAL_ID_PREFIX: &str = "gepplabs";
/// The first segments of plugin ids that a plugin may not take: `geppio` (the host's own
/// endpoints, later) and `gepplabs`, but for the plugins of GeppIO's own table
/// ([`Pinned`](crate::Pinned)), which has none yet. The name of a contribution and the path of a
/// data file do not even start with one, whoever's they are.
pub const RESERVED_ID_PREFIXES: &[&str] = &["geppio", OFFICIAL_ID_PREFIX];
/// The first segment of endpoint names that no plugin may take: the host's own, later.
pub const RESERVED_NAME_PREFIX: &str = "geppio";
/// The publisher value of official plugins, which the host alone establishes, from its own table
/// ([`Pinned`](crate::Pinned)). [`Publisher::parse`] never gives it, so no manifest and no message
/// names one. Two files of GeppIO's own do: the grants file takes only an id of the table, the
/// list of projects one that starts with `gepplabs.`.
pub const RESERVED_PUBLISHER: &str = "official";

/// `[a-z][a-z0-9-]*`, not ending in `-`, no `--`, 1 to [`limits::SEGMENT_BYTES`] bytes.
pub(crate) fn segment(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= limits::SEGMENT_BYTES
        && bytes.first().is_some_and(u8::is_ascii_lowercase)
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && bytes.last() != Some(&b'-')
        && !text.contains("--")
}

/// `segments` many [`segment`]s joined by `.`.
fn dotted(text: &str, segments: &core::ops::RangeInclusive<usize>) -> bool {
    let count = text.split('.').count();
    segments.contains(&count) && text.split('.').all(segment)
}

/// Whether `text` starts with one of [`RESERVED_ID_PREFIXES`]. The words themselves would not
/// be enough: what the host names later may only begin with one.
fn reserved_start(text: &str) -> bool {
    RESERVED_ID_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

/// A plugin's id: 2 to 4 segments joined by `.`, 3 to 64 bytes. Its first segment is not
/// one of [`RESERVED_ID_PREFIXES`], but for a plugin of GeppIO's own table
/// ([`Pinned`](crate::Pinned)). Never used as a file or folder name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginId(String);

impl PluginId {
    /// Reads an id: [`GrammarProblem::Form`] outside the grammar,
    /// [`GrammarProblem::Reserved`] for a reserved first segment.
    pub fn parse(text: &str) -> Result<PluginId, GrammarProblem> {
        PluginId::form(text)?;
        let first = text.split('.').next().unwrap_or_default();
        if RESERVED_ID_PREFIXES.contains(&first) {
            return Err(GrammarProblem::Reserved);
        }
        Ok(PluginId(text.to_owned()))
    }

    /// The grammar alone, a reserved first segment left to the caller.
    pub(crate) fn form(text: &str) -> Result<(), GrammarProblem> {
        if !limits::PLUGIN_ID_BYTES.contains(&text.len())
            || !dotted(text, &limits::PLUGIN_ID_SEGMENTS)
        {
            return Err(GrammarProblem::Form);
        }
        Ok(())
    }

    /// The id of an official plugin, which [`Pinned`](crate::Pinned) found in its table.
    pub(crate) fn pinned(text: String) -> PluginId {
        PluginId(text)
    }

    /// The id's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for PluginId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// A SHA-256: of a publisher key's canonical encoding, of a file, of a signer's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    /// Reads 64 lowercase hexadecimal digits.
    pub fn parse(text: &str) -> Result<Fingerprint, GrammarProblem> {
        digits(text).map(Fingerprint)
    }

    /// The 32 bytes.
    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// The `N` bytes that `text` writes in lowercase hexadecimal, two digits for each.
fn digits<const N: usize>(text: &str) -> Result<[u8; N], GrammarProblem> {
    let bytes = text.as_bytes();
    if bytes.len() != 2 * N {
        return Err(GrammarProblem::Form);
    }
    let mut out = [0u8; N];
    for (slot, pair) in out.iter_mut().zip(bytes.chunks(2)) {
        let high = hex(pair.first().copied())?;
        let low = hex(pair.get(1).copied())?;
        *slot = high << 4 | low;
    }
    Ok(out)
}

/// Writes `bytes` as [`digits`] reads them.
fn written(bytes: &[u8], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for byte in bytes {
        write!(f, "{byte:02x}")?;
    }
    Ok(())
}

fn hex(byte: Option<u8>) -> Result<u8, GrammarProblem> {
    match byte {
        Some(digit @ b'0'..=b'9') => Ok(digit - b'0'),
        Some(letter @ b'a'..=b'f') => Ok(letter - b'a' + 10),
        _ => Err(GrammarProblem::Form),
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        written(&self.0, f)
    }
}

/// Who published a plugin, as the host established it: from a folder on this computer, by the
/// key that signed its package, or from GeppIO's own table. Never written in a plugin's own
/// manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Publisher {
    /// `local`: loaded from a folder.
    Local,
    /// `key:` and the key's [`Fingerprint`] in hexadecimal.
    Key(Fingerprint),
    /// `official`: a plugin of GeppIO's own table, which alone makes one
    /// ([`Pinned::plugin`](crate::Pinned::plugin)). No other crate can:
    ///
    /// ```compile_fail
    /// let forged = geppio_plugin_api::Publisher::Official;
    /// ```
    #[non_exhaustive]
    Official,
}

impl Publisher {
    /// Reads `local` or `key:<64 hex>`; [`RESERVED_PUBLISHER`] is
    /// [`GrammarProblem::Reserved`].
    pub fn parse(text: &str) -> Result<Publisher, GrammarProblem> {
        if text == "local" {
            return Ok(Publisher::Local);
        }
        if text == RESERVED_PUBLISHER {
            return Err(GrammarProblem::Reserved);
        }
        let key = text.strip_prefix("key:").ok_or(GrammarProblem::Form)?;
        Fingerprint::parse(key).map(Publisher::Key)
    }

    /// Whether it is GeppIO's own table.
    pub fn is_official(self) -> bool {
        matches!(self, Publisher::Official)
    }
}

impl fmt::Display for Publisher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Publisher::Local => f.write_str("local"),
            Publisher::Key(fingerprint) => write!(f, "key:{fingerprint}"),
            Publisher::Official => f.write_str(RESERVED_PUBLISHER),
        }
    }
}

impl Serialize for Publisher {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// A plugin's identity: its publisher and its id. Two plugins with one id from two publishers
/// are two plugins.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginRef {
    /// Who published it.
    pub publisher: Publisher,
    /// Its id.
    pub id: PluginId,
}

impl Serialize for PluginRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object = serializer.serialize_struct("PluginRef", 2)?;
        object.serialize_field("publisher", &self.publisher)?;
        object.serialize_field("id", &self.id)?;
        object.end()
    }
}

/// An endpoint or timer name: 1 to 4 segments joined by `.`, 1 to 64 bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    /// Reads a timer's name (any name of the grammar).
    pub fn parse(text: &str) -> Result<Name, GrammarProblem> {
        if text.len() > limits::NAME_BYTES || !dotted(text, &limits::NAME_SEGMENTS) {
            return Err(GrammarProblem::Form);
        }
        Ok(Name(text.to_owned()))
    }

    /// Reads an endpoint's name: a name whose first segment is not
    /// [`RESERVED_NAME_PREFIX`].
    pub fn parse_endpoint(text: &str) -> Result<Name, GrammarProblem> {
        let name = Name::parse(text)?;
        if text.split('.').next() == Some(RESERVED_NAME_PREFIX) {
            return Err(GrammarProblem::Reserved);
        }
        Ok(name)
    }

    /// The name's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for Name {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// The name a plugin gives one of its widgets, panels or status items: one segment, 1 to 32
/// bytes, that starts with none of [`RESERVED_ID_PREFIXES`].
///
/// It is local to its plugin and names nothing alone: the host holds it beside the plugin's
/// identity and never joins the two into one text, so that it cannot be taken for a surface of
/// the host or of another plugin. One place is an exception, the `type` of a view or bar member
/// in the layout GeppIO stores on this computer: one function makes it, and it is never read back
/// into an identity, never decides authority, and is never logged or shown as a text. No
/// composition saved on this computer is exported with it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SurfaceName(String);

impl SurfaceName {
    /// Reads a surface's name.
    pub fn parse(text: &str) -> Result<SurfaceName, GrammarProblem> {
        if !segment(text) {
            return Err(GrammarProblem::Form);
        }
        if reserved_start(text) {
            return Err(GrammarProblem::Reserved);
        }
        Ok(SurfaceName(text.to_owned()))
    }

    /// The name's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for SurfaceName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// Whether `text` may be a key of a plugin's data: 1 to 128 bytes of UTF-8, no C0 control, DEL
/// or C1 control, no `"` and no `\`. The grammar of [`StorageKey`] and of a node's key.
pub(crate) fn data_key(text: &str) -> Result<(), GrammarProblem> {
    let refused =
        |c: char| c <= '\u{1f}' || ('\u{7f}'..='\u{9f}').contains(&c) || c == '"' || c == '\\';
    if !limits::STORAGE_KEY_BYTES.contains(&text.len()) || text.chars().any(refused) {
        return Err(GrammarProblem::Form);
    }
    Ok(())
}

/// A key of a plugin's own data: 1 to 128 bytes of UTF-8, no C0 control, DEL or C1 control,
/// no `"` and no `\`. Data, never a path.
///
/// Without those characters a key is written in JSON as its bytes between two quotes, so the
/// answer to `storage.keys` is bounded: at most [`limits::STORAGE_KEYS`] keys of at most 128
/// bytes give `2 + 1,024 × 128 + 3 × 1,024 − 1 = 134,145` bytes (brackets, the keys, their
/// quotes and the commas between them), within [`limits::VALUE_BYTES`] (253,952).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StorageKey(String);

impl StorageKey {
    /// Reads a key.
    pub fn parse(text: &str) -> Result<StorageKey, GrammarProblem> {
        data_key(text)?;
        Ok(StorageKey(text.to_owned()))
    }

    /// The length of the key written as a JSON string: its bytes and two quotes.
    pub fn encoded_len(&self) -> usize {
        self.0.len() + 2
    }

    /// The key's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The names of devices that no segment of a file's path may have before its first dot.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// The path of a file of the plugin, relative to its folder: 1 to 4 segments joined by `/`,
/// each `[a-z0-9][a-z0-9_.-]*` without `..` and not ending in `.`, none named for a device
/// before its first dot; the last ends in `ending`; at most 128 bytes.
fn file_path(text: &str, ending: &str) -> Result<String, GrammarProblem> {
    let count = text.split('/').count();
    let valid = text.len() <= limits::ENTRY_BYTES
        && limits::ENTRY_SEGMENTS.contains(&count)
        && text.split('/').all(path_segment)
        && text
            .rsplit('/')
            .next()
            .is_some_and(|last| last.ends_with(ending));
    if !valid {
        return Err(GrammarProblem::Form);
    }
    Ok(text.to_owned())
}

/// The key a plugin knows a project by: 32 lowercase hexadecimal digits.
///
/// The host makes it for one installation: the same after a restart, another one for each
/// plugin, so that two of them cannot tell by their keys that they see the same project. It says
/// nothing about the project, and gives nothing: the broker looks it up in what the caller may
/// see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProjectKey([u8; 16]);

impl ProjectKey {
    /// The key of these bytes, the host's.
    pub fn from_bytes(bytes: [u8; 16]) -> ProjectKey {
        ProjectKey(bytes)
    }

    /// Reads 32 lowercase hexadecimal digits.
    pub fn parse(text: &str) -> Result<ProjectKey, GrammarProblem> {
        digits(text).map(ProjectKey)
    }
}

impl fmt::Display for ProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        written(&self.0, f)
    }
}

impl Serialize for ProjectKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// The plugin's entry file, relative to its folder: 1 to 4 segments joined by `/`, each
/// `[a-z0-9][a-z0-9_.-]*` without `..` and not ending in `.`, none named for a device before
/// its first dot; the last ends in `.js`; at most 128 bytes. The host is still to pass each
/// segment through its file-name rules and read through the plugin folder it holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EntryPath(String);

impl EntryPath {
    /// Reads an entry path.
    pub fn parse(text: &str) -> Result<EntryPath, GrammarProblem> {
        file_path(text, ".js").map(EntryPath)
    }

    /// The path's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The segments, folders first.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl Serialize for EntryPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// A data file of the plugin (a text table, a view), relative to its folder: the grammar of
/// [`EntryPath`], the last segment ending in `.json`. It starts with none of
/// [`RESERVED_ID_PREFIXES`]: the manifest does, and so may other files the host reads there
/// later. Every letter is lowercase, so letter case makes no difference between two paths. As
/// for the entry, the host is still to pass each segment through its file-name rules, read
/// through the plugin folder it holds, follow no link and stop at the limit of the file's
/// format.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DataPath(String);

impl DataPath {
    /// Reads a data file's path.
    pub fn parse(text: &str) -> Result<DataPath, GrammarProblem> {
        let path = file_path(text, ".json")?;
        if reserved_start(&path) {
            return Err(GrammarProblem::Reserved);
        }
        Ok(DataPath(path))
    }

    /// The path's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The segments, folders first.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl Serialize for DataPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// Whether `segment` may be one of a file's path. Also the grammar of a program's name.
pub(crate) fn path_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let stem = segment.split('.').next().unwrap_or_default();
    !bytes.is_empty()
        && bytes
            .first()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes.iter().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        })
        && !segment.contains("..")
        && bytes.last() != Some(&b'.')
        && !is_device(stem)
}

/// `con`, `prn`, `aux`, `nul`, `com0` to `com9` and `lpt0` to `lpt9`.
fn is_device(stem: &str) -> bool {
    if DEVICES.contains(&stem) {
        return true;
    }
    let bytes = stem.as_bytes();
    bytes.len() == 4
        && (stem.starts_with("com") || stem.starts_with("lpt"))
        && bytes.get(3).is_some_and(u8::is_ascii_digit)
}

/// A capability name: 1 to 3 segments of `[a-z][a-z0-9]*` joined by `.`, at most 32 bytes.
pub fn is_capability_name(text: &str) -> bool {
    let count = text.split('.').count();
    text.len() <= limits::CAPABILITY_BYTES
        && limits::CAPABILITY_SEGMENTS.contains(&count)
        && text.split('.').all(|segment| {
            let bytes = segment.as_bytes();
            bytes.first().is_some_and(u8::is_ascii_lowercase)
                && bytes
                    .iter()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests;
