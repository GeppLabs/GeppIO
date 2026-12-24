//! Version numbers: the API level a manifest declares, a plugin's own version and an
//! endpoint's version; and [`available`], the rule that gates every vocabulary item by the
//! minor that introduced it.

use alloc::string::String;
use core::fmt;

use serde::{Serialize, Serializer};

use crate::error::GrammarProblem;
use crate::limits;

/// `<major>.<minor>`, each `0` or `[1-9][0-9]{0,2}`: the level of the API a plugin is written
/// for. Ordered by major, then minor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ApiLevel {
    major: u16,
    minor: u16,
}

impl ApiLevel {
    /// The level this build implements.
    pub const CURRENT: ApiLevel = ApiLevel {
        major: crate::API_MAJOR,
        minor: crate::API_MINOR,
    };

    /// A level from its two numbers (a host's level, in tests a hypothetical later one).
    pub const fn new(major: u16, minor: u16) -> ApiLevel {
        ApiLevel { major, minor }
    }

    /// Reads `1.0`, refusing any other spelling (`1.00`, `01.0`, `1`, `1.0.0`).
    pub fn parse(text: &str) -> Result<ApiLevel, GrammarProblem> {
        if text.len() > limits::LEVEL_BYTES {
            return Err(GrammarProblem::Form);
        }
        let (major, minor) = text.split_once('.').ok_or(GrammarProblem::Form)?;
        let major = component(major, 3).ok_or(GrammarProblem::Form)?;
        let minor = component(minor, 3).ok_or(GrammarProblem::Form)?;
        Ok(ApiLevel {
            major: u16::try_from(major).map_err(|_| GrammarProblem::Form)?,
            minor: u16::try_from(minor).map_err(|_| GrammarProblem::Form)?,
        })
    }

    /// The major.
    pub fn major(self) -> u16 {
        self.major
    }

    /// The minor.
    pub fn minor(self) -> u16 {
        self.minor
    }
}

impl fmt::Display for ApiLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl Serialize for ApiLevel {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Whether an item introduced in minor `since` is part of the API at `level`: a plugin sees
/// exactly the items of its own minor and the earlier ones.
pub fn available(since: u16, level: ApiLevel) -> bool {
    since <= level.minor
}

/// Why a word of a closed set is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WordProblem {
    /// A name kept for a later minor, or for the one that brought it, below that one.
    Reserved,
    /// Of a later minor, and never reserved.
    NotInApi {
        /// The minor that introduced it.
        since: u16,
    },
    /// None of the set.
    Unknown,
}

/// The member of a closed set that `text` names for a plugin of `level`: one of its minor or an
/// earlier one. A name stays among the `reserved` ones when a minor defines it, so below that
/// minor it has the answer a host of an earlier one gives.
pub(crate) fn word<T: Copy>(
    text: &str,
    level: ApiLevel,
    parse: fn(&str) -> Option<T>,
    since: fn(T) -> u16,
    reserved: &[&str],
) -> Result<T, WordProblem> {
    match parse(text) {
        Some(word) if available(since(word), level) => Ok(word),
        _ if reserved.contains(&text) => Err(WordProblem::Reserved),
        Some(word) => Err(WordProblem::NotInApi { since: since(word) }),
        None => Err(WordProblem::Unknown),
    }
}

/// `MAJOR.MINOR.PATCH`, each `0` or `[1-9][0-9]{0,8}`: a plugin's version, ordered
/// numerically component by component. No pre-release in version 1 of the manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PluginVersion {
    major: u32,
    minor: u32,
    patch: u32,
}

impl PluginVersion {
    /// Reads `1.2.0`, refusing any other spelling (`1.02.0`, `1.2`, `v1.2.0`, `1.2.0-beta`).
    pub fn parse(text: &str) -> Result<PluginVersion, GrammarProblem> {
        if text.len() > limits::PLUGIN_VERSION_BYTES {
            return Err(GrammarProblem::Form);
        }
        let mut parts = text.split('.');
        let mut next = || {
            parts
                .next()
                .and_then(|part| component(part, 9))
                .and_then(|value| u32::try_from(value).ok())
                .ok_or(GrammarProblem::Form)
        };
        let version = PluginVersion {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        if parts.next().is_some() {
            return Err(GrammarProblem::Form);
        }
        Ok(version)
    }

    /// The three components.
    pub fn components(self) -> (u32, u32, u32) {
        (self.major, self.minor, self.patch)
    }
}

impl fmt::Display for PluginVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl Serialize for PluginVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// An endpoint's version, 1 to 255, matched exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EndpointVersion(u8);

impl EndpointVersion {
    /// The version `value`, if it is from 1 to 255.
    pub fn new(value: u64) -> Result<EndpointVersion, GrammarProblem> {
        if !limits::ENDPOINT_VERSIONS.contains(&value) {
            return Err(GrammarProblem::Range);
        }
        u8::try_from(value)
            .map(EndpointVersion)
            .map_err(|_| GrammarProblem::Range)
    }

    /// The number.
    pub fn get(self) -> u8 {
        self.0
    }
}

impl Serialize for EndpointVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.0)
    }
}

/// A decimal component: `0`, or a digit from 1 to 9 followed by digits, at most `digits` long.
fn component(text: &str, digits: usize) -> Option<u64> {
    let bytes = text.as_bytes();
    let well_formed = !bytes.is_empty()
        && bytes.len() <= digits
        && bytes.iter().all(u8::is_ascii_digit)
        && (bytes.len() == 1 || bytes.first() != Some(&b'0'));
    if !well_formed {
        return None;
    }
    text.parse().ok()
}

/// The decimal text of `value` with a comma every three digits (`86,400,000`), as the
/// declaration file writes limits.
pub(crate) fn grouped(value: u64) -> String {
    let digits = alloc::format!("{value}");
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests;
