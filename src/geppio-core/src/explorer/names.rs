//! Name rules: the safe name of every listed, inspected or
//! restored component, the valid basename of names the Explorer may create, and the
//! case-insensitive `.git` navigation exclusion.
//!
//! The device-name regular expressions use the `i` flag without `u`, whose case folding never
//! maps a non-ASCII character onto ASCII; the device prefixes therefore compare ASCII
//! case-insensitively here. The full Unicode lowercase mapping is `str::to_lowercase`.

use super::limits::NAME;

/// A name as the operating system enumerated it. Windows names are UTF-16 and may hold an
/// unpaired surrogate, which no `str` can; such a name is refused (the
/// `[\ud800-\udfff]` class), so it only needs to be known as invalid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawName {
    /// A well-formed name.
    Text(String),
    /// A name with an unpaired surrogate: never safe.
    Invalid,
}

impl RawName {
    /// Decodes an enumerated UTF-16 name.
    pub fn from_utf16(units: &[u16]) -> Self {
        String::from_utf16(units).map_or(RawName::Invalid, RawName::Text)
    }
    /// The well-formed text, if any.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            RawName::Text(text) => Some(text),
            RawName::Invalid => None,
        }
    }
}

/// UTF-16 length (`String.prototype.length`).
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// One non-empty component of at most 255 UTF-16 units, without
/// control characters, separators, `:<>"|?*`, a trailing dot or space, a `.`/`..` prefix,
/// a DOS device stem (`con`, `prn`, `aux`, `nul`, `com1`-`com9`/`com¹²³`, `lpt...`) followed by
/// a dot or the end, or an 8.3-style `~digit` alias.
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && utf16_len(name) <= NAME
        // `[...name].some(c => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127)`.
        && !name.chars().any(|c| (c as u32) < 32 || c as u32 == 127)
        && !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        && !name.ends_with(['.', ' '])
        // `^(\.|\.\.)(?:\.|$)`: ".", and anything that starts with "..".
        && name != "."
        && !name.starts_with("..")
        && !device_stem(name, false)
        && !name.as_bytes().windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit())
}

/// [`safe_name`] for an enumerated UTF-16 name: an unpaired surrogate is never safe.
pub fn safe_name_utf16(units: &[u16]) -> bool {
    String::from_utf16(units).is_ok_and(|name| safe_name(&name))
}

/// The navigation exclusion: `name.toLowerCase() === '.git'` (directory, file or link).
pub fn is_git(name: &str) -> bool {
    name.to_lowercase() == ".git"
}

/// A valid basename: a [`safe_name`] that is not `.git` and whose device stem
/// (including `conin$`/`conout$`) is not followed by spaces and then a dot or the end.
pub fn valid_basename(name: &str) -> bool {
    safe_name(name) && !is_git(name) && !device_stem(name, true)
}

/// Whether `name` starts with a DOS device stem followed by a dot or the end; with
/// `extended`, also `conin$`/`conout$` and spaces before that dot or end:
/// `^(con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)/i` or
/// `^(?:conin\$|conout\$|con|...) *(?:\.|$)/i`. Trying every stem is the regex's
/// backtracking over its alternatives.
fn device_stem(name: &str, extended: bool) -> bool {
    const PLAIN: [&str; 4] = ["con", "prn", "aux", "nul"];
    const CONSOLE: [&str; 2] = ["conin$", "conout$"];
    let ends = |rest: &str| {
        let rest = if extended {
            rest.trim_start_matches(' ')
        } else {
            rest
        };
        rest.is_empty() || rest.starts_with('.')
    };
    let prefixed = |stem: &str| {
        name.get(..stem.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(stem))
            .then(|| &name[stem.len()..])
    };
    let simple = CONSOLE
        .iter()
        .filter(|_| extended)
        .chain(PLAIN.iter())
        .filter_map(|stem| prefixed(stem))
        .any(ends);
    let numbered = ["com", "lpt"]
        .iter()
        .filter_map(|stem| prefixed(stem))
        .any(|rest| {
            let mut chars = rest.chars();
            chars
                .next()
                .is_some_and(|c| matches!(c, '1'..='9' | '¹' | '²' | '³'))
                && ends(chars.as_str())
        });
    simple || numbered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_examples() {
        for name in [
            "..",
            "a/b",
            "a\\b",
            "a:stream",
            "NUL.txt",
            "COM1",
            "LPT¹",
            "trailing.",
            "trailing ",
            "FILE~1",
            "a\n",
        ] {
            assert!(!safe_name(name), "{name}");
        }
        assert!(!safe_name_utf16(&[0xD800]));
        assert!(safe_name("café 😀.ts"));
        assert!(safe_name("con .txt") && !valid_basename("con .txt"));
        assert!(safe_name("conin$") && !valid_basename("CONIN$.log"));
        assert!(safe_name(".GiT") && !valid_basename(".GiT") && is_git(".GiT"));
        assert!(safe_name("conin") && valid_basename("conin"));
    }
}
