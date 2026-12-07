//! Origins of `net.fetch` (reserved in API 1.0):
//!
//! ```text
//! origin = "https://" host [ ":" port ]
//! host   = label 1*( "." label )               ; >= 2 labels, <= 253 bytes, no trailing dot
//! label  = [a-z0-9] [ *61[a-z0-9-] [a-z0-9] ]   ; <= 63 bytes
//! tld    = 2*63[a-z] / "xn--" 1*59[a-z0-9-]     ; the last label: letters, or an A-label
//! port   = 1*5DIGIT, no leading zero, 1..=65535, never 443
//! ```
//!
//! Lowercase `https` only; no user, path (not even `/`), query or fragment. Refused besides:
//! uppercase, Unicode labels (an internationalized name is written and shown in its `xn--`
//! form, so a look-alike cannot pose as a familiar name), a trailing dot, `:443`, `:0`, IP
//! literals, single-label names, a label with `--` at its third and fourth bytes other than an
//! `xn--` label, and the special-use names (as the last label) `localhost`, `local`,
//! `internal`, `alt`, `arpa`, `test`, `invalid` and `onion` ([`GrammarProblem::Reserved`]).
//! No wildcards: an origin has one spelling, so byte equality is origin equality.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use serde_json::Value;

use crate::error::{ApiError, GrammarProblem, ManifestProblem, Pointer};
use crate::limits;

/// Last labels kept for special use.
const SPECIAL_USE: [&str; 8] = [
    "localhost",
    "local",
    "internal",
    "alt",
    "arpa",
    "test",
    "invalid",
    "onion",
];

/// A checked origin.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Origin(String);

impl Origin {
    /// Reads an origin.
    pub fn parse(text: &str) -> Result<Origin, GrammarProblem> {
        let rest = text.strip_prefix("https://").ok_or(GrammarProblem::Form)?;
        let (host, port) = match rest.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (rest, None),
        };
        if host.len() > limits::HOST_BYTES {
            return Err(GrammarProblem::Form);
        }
        let labels: Vec<&str> = host.split('.').collect();
        if labels.len() < 2 || !labels.iter().all(|l| label(l)) {
            return Err(GrammarProblem::Form);
        }
        let last = labels.last().copied().unwrap_or_default();
        if !top_level(last) {
            return Err(GrammarProblem::Form);
        }
        if let Some(port) = port
            && !valid_port(port)
        {
            return Err(GrammarProblem::Form);
        }
        if SPECIAL_USE.contains(&last) {
            return Err(GrammarProblem::Reserved);
        }
        Ok(Origin(text.to_owned()))
    }

    /// The origin's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `[a-z0-9]`, then `[a-z0-9-]`, ending in `[a-z0-9]`, at most 63 bytes; `--` at the third and
/// fourth bytes only in an `xn--` label.
fn label(text: &str) -> bool {
    let bytes = text.as_bytes();
    let alnum = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    !bytes.is_empty()
        && bytes.len() <= limits::LABEL_BYTES
        && bytes.first().is_some_and(alnum)
        && bytes.last().is_some_and(alnum)
        && bytes.iter().all(|b| alnum(b) || *b == b'-')
        && (bytes.get(2..4) != Some(b"--".as_slice()) || text.starts_with("xn--"))
}

/// The last label: 2 to 63 letters, or an `xn--` label of at most 63 bytes.
fn top_level(text: &str) -> bool {
    if text.starts_with("xn--") {
        return text.len() > 4 && text.len() <= limits::LABEL_BYTES;
    }
    (2..=limits::LABEL_BYTES).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase())
}

/// 1 to 5 digits, no leading zero, 1 to 65535, not 443.
fn valid_port(text: &str) -> bool {
    let bytes = text.as_bytes();
    (1..=5).contains(&bytes.len())
        && bytes.iter().all(u8::is_ascii_digit)
        && bytes.first() != Some(&b'0')
        && text
            .parse::<u32>()
            .is_ok_and(|port| (1..=65_535).contains(&port) && port != 443)
}

/// The origins of an `origins` member: 1 to 16, distinct.
pub(super) fn list(value: &Value, at: &Pointer) -> Result<Vec<Origin>, ApiError> {
    super::strings(value, at, &limits::ORIGINS, Origin::parse, |a, b| {
        (a == b).then_some(ManifestProblem::Duplicate)
    })
}
