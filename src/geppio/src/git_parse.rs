//! One small output of Git read as data in the Git owner of a window ([`crate::git_fs`]): the
//! version line.

/// A version number at the start of `text` (`0`, or digits without a leading zero) and what
/// follows its dot.
fn number(text: &str) -> Option<(&str, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    let plain = !digits.is_empty() && (digits == "0" || !digits.starts_with('0'));
    let rest = rest.strip_prefix('.')?;
    plain.then_some((digits, rest))
}

/// `git version <major>.<minor>.`: Git 2.45 or later in 2, and any Git 3. Git 4 and later are
/// refused until a review admits them.
pub fn supported_version(text: &str) -> bool {
    let Some((major, rest)) = text.strip_prefix("git version ").and_then(number) else {
        return false;
    };
    let Some((minor, _)) = number(rest) else {
        return false;
    };
    match major {
        "2" => minor.len() > 2 || (minor.len() == 2 && minor >= "45"),
        "3" => true,
        _ => false,
    }
}
