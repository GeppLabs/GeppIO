//! What a child process is started with, checked and encoded before any call: an absolute
//! application, a command line quoted here from separate arguments, an explicit environment
//! block and an absolute working folder.
use super::ProcessError;
use crate::wide::WideString;

/// Whether `path` is an absolute drive path (`C:\…`) without a NUL or a double quote: the only
/// form an application or a working folder takes here.
pub(crate) fn absolute_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && &bytes[1..3] == b":\\"
        && !path.contains(['\0', '"'])
}

/// One argument quoted for the C runtime's command-line parsing (`CommandLineToArgvW`'s
/// rules): an empty argument or one with whitespace or a quote is enclosed in quotes;
/// backslashes before a quote (and before the closing quote) are doubled and the quote is
/// escaped.
pub(crate) fn quote_argument(arg: &str) -> String {
    let quote = arg.is_empty() || arg.contains([' ', '\t', '\n', '\u{b}', '"']);
    let mut out = String::with_capacity(arg.len() + 2);
    if quote {
        out.push('"');
    }
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    if quote {
        out.extend(std::iter::repeat_n('\\', backslashes * 2));
        out.push('"');
    } else {
        out.extend(std::iter::repeat_n('\\', backslashes));
    }
    out
}

/// The command line of `application` (an absolute path without quotes, quoted when it holds
/// whitespace) and its arguments; `None` for a program name that cannot be quoted.
pub(crate) fn command_line(application: &str, arguments: &[&str]) -> Option<String> {
    if !absolute_drive_path(application) {
        return None;
    }
    let mut out = if application.contains([' ', '\t']) {
        format!("\"{application}\"")
    } else {
        application.to_owned()
    };
    for arg in arguments {
        out.push(' ');
        out.push_str(&quote_argument(arg));
    }
    Some(out)
}

/// How the system compares environment variable names, ignoring their case: by the Unicode
/// uppercase, so a spelling such as `PſModulePath` counts as `PSMODULEPATH`. An environment
/// block keeps the first of names that compare equal.
pub fn environment_key(name: &str) -> String {
    name.to_uppercase()
}

/// A `CREATE_UNICODE_ENVIRONMENT` block: `name=value` strings sorted by name without regard to
/// case (the order the system documents), the first of names that compare equal kept
/// ([`environment_key`]), each ending in a NUL, and a final NUL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EnvironmentBlock(Vec<u16>);

#[cfg_attr(not(windows), allow(dead_code))]
impl EnvironmentBlock {
    /// The block of `environment`; `None` for an empty name, a name holding `=` anywhere (the
    /// hidden `=C:` drive variables included) or any NUL.
    pub(crate) fn new(environment: &[(String, String)]) -> Option<Self> {
        let mut entries: Vec<(Vec<u16>, &str, &str)> = Vec::with_capacity(environment.len());
        for (name, value) in environment {
            if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
                return None;
            }
            // A replacement placed first wins over any spelling that collides with it.
            let key: Vec<u16> = environment_key(name).encode_utf16().collect();
            if !entries.iter().any(|(k, _, _)| *k == key) {
                entries.push((key, name, value));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut block: Vec<u16> = Vec::new();
        for (_, name, value) in entries {
            block.extend(name.encode_utf16());
            block.push(u16::from(b'='));
            block.extend(value.encode_utf16());
            block.push(0);
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        Some(Self(block))
    }

    /// The block's first unit, for `CreateProcessW`; valid while `self` is borrowed.
    pub(crate) fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }

    /// The block's units, both final NULs included.
    #[cfg(test)]
    pub(crate) fn units(&self) -> &[u16] {
        &self.0
    }
}

/// A start's checked and encoded parts.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Prepared {
    pub(crate) application: WideString,
    pub(crate) command_line: WideString,
    pub(crate) environment: EnvironmentBlock,
    pub(crate) directory: WideString,
}

/// Whether `application` names a program file (`.exe`, any case): one that reads its command
/// line with the C runtime's rules [`quote_argument`] follows. A batch file is run by the
/// command interpreter, which parses the line by other rules, so it is never started here.
fn program(application: &str) -> bool {
    application
        .get(application.len().saturating_sub(4)..)
        .is_some_and(|extension| extension.eq_ignore_ascii_case(".exe"))
}

/// Checks and encodes a start: an absolute drive `application` (a `.exe` program) and
/// `directory` without a NUL or a quote, arguments without a NUL and a valid environment, or
/// [`ProcessError::Invalid`] before any call.
pub(crate) fn prepare(
    application: &str,
    arguments: &[&str],
    environment: &[(String, String)],
    directory: &str,
) -> Result<Prepared, ProcessError> {
    if !absolute_drive_path(application) || !program(application) || !absolute_drive_path(directory)
    {
        return Err(ProcessError::Invalid);
    }
    let line = command_line(application, arguments).ok_or(ProcessError::Invalid)?;
    Ok(Prepared {
        application: WideString::new(application).ok_or(ProcessError::Invalid)?,
        command_line: WideString::new(&line).ok_or(ProcessError::Invalid)?,
        environment: EnvironmentBlock::new(environment).ok_or(ProcessError::Invalid)?,
        directory: WideString::new(directory).ok_or(ProcessError::Invalid)?,
    })
}
