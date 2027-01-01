//! Project prefixes of `project.files.read` and `project.write` (still reserved):
//!
//! ```text
//! prefix = "." / name *( "/" name )   ; "." is the whole project; <= 32 names, <= 1,024 bytes
//! name   = 1*(any scalar except C0, DEL, C1, \ / : * ? " < > |), not "." or "..",
//!          not ending in "." or " "
//! ```
//!
//! A name also holds no character a display text refuses (`text::refused`: invisible, format,
//! direction and private-use characters, the host's quotation marks), so a grant stores
//! exactly what the person saw.
//!
//! `p` is under `q` when `q` is `.`, or `q`'s names are the first names of `p`, compared byte
//! for byte: `Src/a` is not under `src`. A request the host maps to the spelling on disk before
//! it checks; a case-folded comparison never decides an allow. The pure check only narrows: the
//! host then resolves names through its held root (identity, links refused) and its deny set.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use serde_json::Value;

use crate::error::{ApiError, GrammarProblem, ManifestProblem, Pointer};
use crate::limits;

/// Characters no name may hold besides the controls.
const FORBIDDEN: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

/// A checked project prefix: the names below the project's folder, none for the whole project.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Prefix {
    names: Vec<String>,
}

impl Prefix {
    /// Reads a prefix.
    pub fn parse(text: &str) -> Result<Prefix, GrammarProblem> {
        if text == "." {
            return Ok(Prefix { names: Vec::new() });
        }
        let names: Vec<&str> = text.split('/').collect();
        if text.len() > limits::PREFIX_BYTES
            || names.len() > limits::PREFIX_NAMES
            || !names.iter().all(|name| valid_name(name))
        {
            return Err(GrammarProblem::Form);
        }
        Ok(Prefix {
            names: names.into_iter().map(str::to_owned).collect(),
        })
    }

    /// The names, outermost first; none for the whole project.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Whether everything below `self` is below `wider` too.
    pub fn under(&self, wider: &Prefix) -> bool {
        self.names.starts_with(&wider.names)
    }

    /// The prefix's text: `.` or the names joined by `/`.
    pub fn text(&self) -> String {
        if self.names.is_empty() {
            return ".".to_owned();
        }
        self.names.join("/")
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| crate::text::refused(c) || FORBIDDEN.contains(&c))
}

/// The prefixes of a `paths` member: 1 to 16, none the same as or under another.
pub(super) fn list(value: &Value, at: &Pointer) -> Result<Vec<Prefix>, ApiError> {
    super::strings(value, at, &limits::PREFIXES, Prefix::parse, |a, b| {
        if a == b {
            Some(ManifestProblem::Duplicate)
        } else if a.under(b) || b.under(a) {
            Some(ManifestProblem::Conflict)
        } else {
            None
        }
    })
}
