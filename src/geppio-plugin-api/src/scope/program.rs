//! The programs of `programs.run`:
//!
//! ```text
//! program = {"name", "purpose", "set"?: [[variable, value]], "unset"?: [variable]}
//! name     = 1*64(a-z / 0-9 / "_" / "-"), a letter or a digit first, no name of a device
//! variable = 1*64(A-Z / a-z / 0-9 / "_"), no digit first, none of REFUSED_VARIABLES
//! value    = 1 to 256 UTF-16 units, by the rules of a display text (`text::check`)
//! ```
//!
//! A name has no dot, so it never says an extension or a folder. `set` and `unset` hold at most 16
//! variables each, none twice (Windows compares them without regard to case), and both are within
//! [`limits::PROGRAM_VARIABLES_BYTES`]. The person allows a program as all of this together
//! ([`Program`]'s equality): another purpose or another variable is another question.

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use geppio_format::Plain;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::problem;
use crate::error::{ApiError, GrammarProblem, ManifestProblem, Pointer};
use crate::id::path_segment;
use crate::limits;
use crate::manifest::{TextV1, length, text};
use crate::text::{LocalText, check};

/// The variables no plugin may set or leave out, in uppercase; `*` stands for any start or end.
/// By one of them a plugin would choose which program or library runs, whose folders it uses,
/// what another program starts, or whom it trusts on the network.
pub const REFUSED_VARIABLES: &[&str] = &[
    // What Windows finds programs and folders by.
    "PATH",
    "PATHEXT",
    "COMSPEC",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "TEMP",
    "TMP",
    "TMPDIR",
    "PROGRAMDATA",
    "ALLUSERSPROFILE",
    "PUBLIC",
    "PSMODULEPATH",
    "PSEXECUTIONPOLICYPREFERENCE",
    "PROGRAMFILES*",
    "PROGRAMW6432",
    "COMMONPROGRAMFILES*",
    "COMMONPROGRAMW6432",
    // The home folder.
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "HOMESHARE",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "XDG_*",
    // Loaders and profilers.
    "LD_*",
    "DYLD_*",
    "GCONV_PATH",
    "__COMPAT_LAYER",
    "_NT_*",
    "DEVPATH",
    "COR_*",
    "CORECLR_*",
    "COMPLUS_*",
    "DOTNET_*",
    // Script hosts, compilers and their packages.
    "NODE_*",
    "NPM_*",
    "YARN_*",
    "COREPACK_*",
    "ELECTRON_*",
    "BUN_*",
    "DENO_*",
    "PYTHON*",
    "PIP_*",
    "UV_*",
    "RUBY*",
    "GEM_*",
    "BUNDLE_*",
    "PERL*",
    "JAVA_*",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "CLASSPATH",
    "LUA_*",
    "PHPRC",
    "PHP_INI_SCAN_DIR",
    "CARGO_*",
    "RUST*",
    // Shells, and what others start by a variable.
    "SHELL",
    "ENV",
    "BASH*",
    "SHELLOPTS",
    "IFS",
    "PS4",
    "PROMPT_COMMAND",
    "ZDOTDIR",
    "CDPATH",
    "EDITOR",
    "VISUAL",
    "PAGER",
    "MANPAGER",
    "LESSOPEN",
    "LESSCLOSE",
    "BROWSER",
    "GIT_*",
    "GCM_*",
    "SSH_*",
    "MSYS*",
    "CYGWIN*",
    "WSLENV",
    "WSL_*",
    // Certificates and the way out.
    "SSL_*",
    "SSLKEYLOGFILE",
    "OPENSSL_*",
    "*_CA_BUNDLE",
    "*_PROXY",
    // GeppIO's own.
    "GEPPIO_*",
];

/// Whether [`REFUSED_VARIABLES`] has `name`, in any letter case.
pub fn refused_variable(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    REFUSED_VARIABLES.iter().any(|refused| {
        if let Some(start) = refused.strip_suffix('*') {
            name.starts_with(start)
        } else if let Some(end) = refused.strip_prefix('*') {
            name.ends_with(end)
        } else {
            name == *refused
        }
    })
}

/// The name of a program, as a plugin declares it and asks for it: no path, no extension.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct ProgramName(String);

impl ProgramName {
    /// Reads a program's name.
    pub fn parse(text: &str) -> Result<ProgramName, GrammarProblem> {
        if text.len() > limits::PROGRAM_NAME_BYTES || text.contains('.') || !path_segment(text) {
            return Err(GrammarProblem::Form);
        }
        Ok(ProgramName(text.to_owned()))
    }

    /// The name's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProgramName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A program a plugin asks for: what the person sees of it and allows, whole.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Program {
    name: ProgramName,
    purpose: LocalText,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    set: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unset: Vec<String>,
}

impl Program {
    /// Reads one program from its JSON. A problem's pointer is relative to `value`.
    pub fn parse(value: &Plain) -> Result<Program, ApiError> {
        program(value.value(), &Pointer::root())
    }

    /// Its name.
    pub fn name(&self) -> &ProgramName {
        &self.name
    }

    /// Why the plugin needs it.
    pub fn purpose(&self) -> &LocalText {
        &self.purpose
    }

    /// The variables it starts with beside the usual ones, each with its value.
    pub fn set(&self) -> &[(String, String)] {
        &self.set
    }

    /// The variables it starts without.
    pub fn unset(&self) -> &[String] {
        &self.unset
    }

    /// Its JSON, as a manifest writes it; an empty list is left out.
    pub fn to_json(&self) -> Value {
        // It holds texts alone, so writing it cannot fail.
        serde_json::to_value(self).unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgramV1 {
    name: String,
    purpose: TextV1,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    set: Option<Vec<(String, String)>>,
    #[serde(
        default,
        deserialize_with = "geppio_format::present",
        skip_serializing_if = "Option::is_none"
    )]
    unset: Option<Vec<String>>,
}

/// The programs of a `programs` member: 1 to 8, each name once.
pub(super) fn list(value: &Value, at: &Pointer) -> Result<Vec<Program>, ApiError> {
    let items = value
        .as_array()
        .ok_or_else(|| problem(at, ManifestProblem::Malformed))?;
    if items.len() < *limits::PROGRAMS.start() {
        return Err(problem(at, ManifestProblem::Range));
    }
    length(items, *limits::PROGRAMS.end(), at)?;
    let mut programs: Vec<Program> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let path = at.index(index);
        let read = program(item, &path)?;
        if programs.iter().any(|earlier| earlier.name == read.name) {
            return Err(problem(&path.key("name"), ManifestProblem::Duplicate));
        }
        programs.push(read);
    }
    Ok(programs)
}

fn program(value: &Value, at: &Pointer) -> Result<Program, ApiError> {
    // Read back, as every record is: the derived reader also takes a list for an object.
    let record = ProgramV1::deserialize(value)
        .ok()
        .filter(|record| serde_json::to_value(record).is_ok_and(|back| back == *value))
        .ok_or_else(|| problem(at, ManifestProblem::Malformed))?;
    let name = ProgramName::parse(&record.name).map_err(|e| problem(&at.key("name"), e.into()))?;
    let purpose = text(record.purpose, limits::PURPOSE_UNITS, &at.key("purpose"))?;
    let (set, unset) = (
        record.set.unwrap_or_default(),
        record.unset.unwrap_or_default(),
    );
    let mut named: Vec<String> = Vec::new();
    let path = at.key("set");
    length(&set, limits::PROGRAM_VARIABLES, &path)?;
    for (index, (name, value)) in set.iter().enumerate() {
        let path = path.index(index);
        variable(name, &mut named, &path.index(0))?;
        if check(value, *limits::VARIABLE_VALUE_UNITS.end()).is_err() {
            return Err(problem(&path.index(1), ManifestProblem::Grammar));
        }
    }
    let path = at.key("unset");
    length(&unset, limits::PROGRAM_VARIABLES, &path)?;
    for (index, name) in unset.iter().enumerate() {
        variable(name, &mut named, &path.index(index))?;
    }
    let written = geppio_format::write(&(&set, &unset)).map_or(usize::MAX, |text| text.len());
    if written > limits::PROGRAM_VARIABLES_BYTES {
        return Err(problem(at, ManifestProblem::TooLarge));
    }
    Ok(Program {
        name,
        purpose,
        set,
        unset,
    })
}

/// Checks the variable `name` at `at`; `named` has those before it, in uppercase.
fn variable(name: &str, named: &mut Vec<String>, at: &Pointer) -> Result<(), ApiError> {
    let bytes = name.as_bytes();
    let letter = |b: &u8| b.is_ascii_alphabetic() || *b == b'_';
    if bytes.len() > limits::VARIABLE_NAME_BYTES
        || !bytes.first().is_some_and(letter)
        || !bytes.iter().all(|b| letter(b) || b.is_ascii_digit())
    {
        return Err(problem(at, ManifestProblem::Grammar));
    }
    if refused_variable(name) {
        return Err(problem(at, ManifestProblem::Reserved));
    }
    let name = name.to_ascii_uppercase();
    if named.contains(&name) {
        return Err(problem(at, ManifestProblem::Duplicate));
    }
    named.push(name);
    Ok(())
}

#[cfg(test)]
mod tests;
