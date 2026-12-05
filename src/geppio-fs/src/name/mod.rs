//! File names: [`FileName`] is one component that the system stores exactly as written and
//! that names no other object. Every name this crate creates, opens or resolves is one.
//!
//! A file name is not empty and has at most [`MAX_UNITS`] UTF-16 units. It has no control
//! character (U+0000 to U+001F and U+007F), no separator (`\`, `/`), no stream colon (`:`) and
//! none of `<`, `>`, `"`, `|`, `?` and `*`. It is not `.` and does not start with `..`. It does
//! not end in a dot or a space, which the system drops. It is not a device name: its part
//! before the first dot, without trailing spaces, is none of `CON`, `PRN`, `AUX`, `NUL`,
//! `CONIN$`, `CONOUT$`, `COM0` to `COM9`, `LPT0` to `LPT9` or `COM`/`LPT` followed by `¹`,
//! `²` or `³` (in any ASCII case). And it holds no `~` followed by a digit, the form of a
//! short-name alias that can name another file of the same folder.
//!
//! Path components that the system gives (the data folder's location, the temp folder) are
//! checked by [`component`], which accepts what a system-given path may hold: short-name
//! aliases and names that start with `..`.
use std::fmt;

/// The longest file name, in UTF-16 units.
pub const MAX_UNITS: usize = 255;

/// Why a name is not a [`FileName`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameError {
    Empty,
    /// More than [`MAX_UNITS`] UTF-16 units.
    TooLong,
    /// A control character.
    Control,
    /// A separator, the stream colon, or one of `< > " | ? *`.
    Reserved,
    /// `.`, `..`, or a name that starts with `..`.
    Dots,
    /// A trailing dot or space.
    Trailing,
    /// A device name.
    Device,
    /// A short-name alias (`~` followed by a digit).
    ShortAlias,
}

/// One validated file name component (see the module documentation).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileName(String);

impl FileName {
    /// `name` when it is a valid file name.
    pub fn new(name: &str) -> Result<Self, NameError> {
        check(name)?;
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name compared without regard to case, as names in a folder compare: each
    /// character's lowercase mapping.
    pub fn folded(&self) -> String {
        fold(&self.0)
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for FileName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for FileName {
    type Error = NameError;
    fn try_from(name: &str) -> Result<Self, NameError> {
        Self::new(name)
    }
}

/// Whether `name` is a valid [`FileName`], and why not.
pub fn check(name: &str) -> Result<(), NameError> {
    shape(name)?;
    if name.starts_with("..") {
        return Err(NameError::Dots);
    }
    if short_alias(name) {
        return Err(NameError::ShortAlias);
    }
    Ok(())
}

/// The rule for a component of a path the system gives: a [`FileName`] that may be a
/// short-name alias or start with `..` (never `.` or `..` itself).
pub fn component(name: &str) -> Result<(), NameError> {
    shape(name)
}

/// The rules every component shares: not `.` or `..`, length, characters, ending and device
/// names.
fn shape(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name == "." || name == ".." {
        return Err(NameError::Dots);
    }
    if name.encode_utf16().count() > MAX_UNITS {
        return Err(NameError::TooLong);
    }
    if name.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Err(NameError::Control);
    }
    if name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*']) {
        return Err(NameError::Reserved);
    }
    if name.ends_with(['.', ' ']) {
        return Err(NameError::Trailing);
    }
    if device(name) {
        return Err(NameError::Device);
    }
    Ok(())
}

/// Whether `name` names a device: its part before the first dot, without trailing spaces, is
/// a device name in any ASCII case.
pub fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let numbered = |prefix: &str| {
        upper.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(
                (chars.next(), chars.next()),
                (Some('0'..='9' | '¹' | '²' | '³'), None)
            )
        })
    };
    numbered("COM") || numbered("LPT")
}

/// Whether `name` holds `~` followed by an ASCII digit.
fn short_alias(name: &str) -> bool {
    name.as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'~' && pair[1].is_ascii_digit())
}

/// `text` compared without regard to case: each character's lowercase mapping.
pub fn fold(text: &str) -> String {
    text.to_lowercase()
}

#[cfg(test)]
mod tests;
