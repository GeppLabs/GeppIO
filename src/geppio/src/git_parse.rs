//! Two small outputs of Git read as data in the Git owner of a window ([`crate::git_fs`]):
//! the version line and the branch of a private `HEAD`.
use geppio_core::git::GitFailure;

/// `^git version 2\.(?:[4-9]\d|[1-9]\d{2,})\.`: Git 2.40 or later.
pub fn supported_version(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("git version 2.") else {
        return false;
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let dotted = rest[digits.len()..].starts_with('.');
    dotted
        && match digits.len() {
            2 => digits.as_bytes()[0] >= b'4',
            n if n >= 3 => !digits.starts_with('0'),
            _ => false,
        }
}

/// The branch of a private `HEAD` (`ref: refs/heads/<name>`), or a detached object's first 12
/// hex digits, and whether it is detached.
pub fn branch_of(head: &str) -> Result<(String, bool), GitFailure> {
    let head = head.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    match head.strip_prefix("ref: refs/heads/") {
        None => {
            let detached =
                head.len() == 40 && head.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            if !detached {
                return Err(GitFailure::unsupported());
            }
            Ok((head[..12].to_owned(), true))
        }
        Some(branch) => {
            let reference = &head[5..];
            let bad = reference.contains("..")
                || reference.contains("@{")
                || reference
                    .chars()
                    .any(|c| (c as u32) <= 32 || c as u32 == 127 || "~^:?*[\\".contains(c))
                || reference.split('/').any(|part| {
                    part.is_empty()
                        || part.starts_with('.')
                        || part.ends_with('.')
                        || part.ends_with(".lock")
                });
            if bad || branch.is_empty() || branch.encode_utf16().count() > 255 {
                return Err(GitFailure::unsupported());
            }
            Ok((branch.to_owned(), false))
        }
    }
}
