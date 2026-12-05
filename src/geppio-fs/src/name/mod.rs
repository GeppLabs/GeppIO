//! File names: [`FileName`] is one component that the system stores exactly as written and
//! that names no other object. Every name this crate creates, opens or resolves is one, and so
//! is every name a person gives to a file or folder the application creates ([`created`]).
//!
//! A file name is not empty and has at most [`MAX_UNITS`] UTF-16 units. It has no control
//! character (U+0000 to U+001F and U+007F), no separator (`\`, `/`), no stream colon (`:`) and
//! none of `<`, `>`, `"`, `|`, `?` and `*`. It is not `.` and does not start with `..`. It does
//! not end in a dot or a space, which the system drops. It is not a device name: its part
//! before the first dot, without trailing spaces, is none of `CON`, `PRN`, `AUX`, `NUL`,
//! `CONIN$`, `CONOUT$`, `COM0` to `COM9`, `LPT0` to `LPT9` or `COM`/`LPT` followed by `¹`,
//! `²` or `³`, in any letter case ([`device`]). And it holds no `~` followed by a digit, the
//! form of a short-name alias that can name another file of the same folder.
//!
//! Three more rules, for names this application does not create:
//! - [`shown`]: a name that already exists in a folder the person opened, which the
//!   application lists and opens as it is. Its device rule is narrower: only `CON`, `PRN`,
//!   `AUX`, `NUL`, `COM1` to `COM9`, `LPT1` to `LPT9` and `COM`/`LPT` with `¹`, `²` or `³`,
//!   right before the first dot or the end, in any ASCII case. A name such as `conin$`,
//!   `com0` or `con .txt` exists on disks and stays shown and openable.
//! - [`recorded`]: a name a stored format records (a draft's name, a report's id): a shown
//!   name that is not `.git` and whose device rule also takes `CONIN$`, `CONOUT$` and spaces
//!   before the dot or the end; these formats keep the rule they were published with.
//! - [`component`]: a component of a path that already exists (the data folder's location,
//!   the temp folder, the folders above a held one): the [`shown`] rule, which may also be a
//!   short-name alias or start with `..`. These paths reach the system in their verbatim form,
//!   so a component that looks like a device past the shown rule is an ordinary name there.
//!
//! [`is_git`] names the version-control folder, which is never navigated or created.

mod listed;
mod shown;

use std::fmt;

pub use listed::{ListedName, units};
pub use shown::{created, is_git, recorded, shown};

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
    /// `.git`, the version-control folder ([`is_git`]).
    VersionControl,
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
    whole(name, Reach::Reserved)
}

/// The rule for a component of a path that already exists (the data folder's location, the
/// temp folder): a [`shown`] name that may also be a short-name alias or start with `..`
/// (never `.` or `..` itself).
pub fn component(name: &str) -> Result<(), NameError> {
    shape(name, Reach::Listed)
}

/// A name's whole rule with the device names of `reach`: its [`shape`], no `..` start and no
/// short-name alias.
fn whole(name: &str, reach: Reach) -> Result<(), NameError> {
    shape(name, reach)?;
    if name.starts_with("..") {
        return Err(NameError::Dots);
    }
    if short_alias(name) {
        return Err(NameError::ShortAlias);
    }
    Ok(())
}

/// How far a device-name check reaches (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// The names that already exist: listed, opened or on a path ([`shown`], [`component`]).
    Listed,
    /// The names the stored formats record ([`recorded`]).
    Recorded,
    /// Every name the system reserves ([`FileName`]).
    Reserved,
}

/// The rules every component shares: not `.` or `..`, length, characters, ending and the
/// device names of `reach`.
fn shape(name: &str, reach: Reach) -> Result<(), NameError> {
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
    if reaches(name, reach) {
        return Err(NameError::Device);
    }
    Ok(())
}

/// Whether `name` names a device: its part before the first dot, without trailing spaces, is
/// a device name in any letter case (each character's uppercase mapping).
pub fn device(name: &str) -> bool {
    reaches(name, Reach::Reserved)
}

/// Whether `name` is a device name within `reach`.
fn reaches(name: &str, reach: Reach) -> bool {
    let head = name.split('.').next().unwrap_or(name);
    // The listed rule takes the part before the first dot as it is; the others also drop
    // trailing spaces, which the system ignores there.
    let upper = match reach {
        Reach::Listed => head.to_ascii_uppercase(),
        Reach::Recorded => head.trim_end_matches(' ').to_ascii_uppercase(),
        Reach::Reserved => head.trim_end_matches(' ').to_uppercase(),
    };
    let console = reach != Reach::Listed && matches!(upper.as_str(), "CONIN$" | "CONOUT$");
    if console || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let numbered = |prefix: &str| {
        upper.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            match (chars.next(), chars.next()) {
                (Some('0'), None) => reach == Reach::Reserved,
                (Some('1'..='9' | '¹' | '²' | '³'), None) => true,
                _ => false,
            }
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
