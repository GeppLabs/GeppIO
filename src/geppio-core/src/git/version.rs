//! The versions of Git that may run, by the line `git --version` prints.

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

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::{Locale, Msg};

    #[test]
    fn supported_versions() {
        // Git 2.45 or later in 2, any Git 3; Git 4 and later wait for a review.
        for (text, ok) in [
            ("git version 2.45.0", true),
            ("git version 2.45.0.windows.1\n", true),
            ("git version 2.53.0.windows.2", true),
            ("git version 2.100.1", true),
            ("git version 3.0.0", true),
            ("git version 3.1.0.windows.1", true),
            ("git version 3.10.2", true),
            ("git version 3.0.0-rc0", true),
            ("git version 2.44.0", false),
            ("git version 2.44.9.windows.1", false),
            ("git version 2.045.0", false),
            ("git version 3.0", false),
            ("git version 2.40.0.windows.1\n", false),
            ("git version 2.39.5", false),
            ("git version 2.4.0", false),
            ("git version 4.0.0", false),
            ("git version 10.0.0", false),
            ("git version 3", false),
            ("git version 3.", false),
            ("git version 03.0.0", false),
            ("git version 3.01.0", false),
            ("git version 2.0100.0", false),
            ("git version 2.45", false),
            ("git version 1.45.0", false),
            ("version 3.0.0", false),
        ] {
            assert_eq!(supported_version(text), ok, "{text}");
        }
        // The version message names that floor in both languages.
        for locale in [Locale::En, Locale::PtBr] {
            let text = geppio_i18n::text(locale, Msg::GitErrorVersion);
            assert!(text.contains(" 2.45 ") && !text.contains("2.40"), "{text}");
        }
    }
}
