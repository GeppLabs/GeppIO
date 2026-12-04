//! A rule's finding and the plain ASCII lines the checks print.

use std::fmt;

/// One broken rule: the file it concerns and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub path: String,
    pub message: String,
}

impl Violation {
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }

    /// A finding on one line of `path` (1-based).
    pub fn at(path: impl Into<String>, line: usize, message: impl AsRef<str>) -> Self {
        Self::new(path, format!("line {line}: {}", message.as_ref()))
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", ascii(&self.path), ascii(&self.message))
    }
}

/// `text` with every character outside printable ASCII written as `\u{..}`, so the output
/// stays plain ASCII whatever a file contains.
pub fn ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if character == ' ' || character.is_ascii_graphic() {
            out.push(character);
        } else {
            out.push_str(&format!("\\u{{{:x}}}", u32::from(character)));
        }
    }
    out
}

/// The lines printed for one command or check (`label`): a heading, then one line per
/// violation.
pub fn group(label: &str, violations: &[Violation]) -> Vec<String> {
    let heading = match violations.len() {
        0 => format!("{label}: ok"),
        1 => format!("{label}: 1 violation"),
        count => format!("{label}: {count} violations"),
    };
    let mut lines = vec![heading];
    lines.extend(violations.iter().map(Violation::to_string));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_ascii_characters_are_escaped() {
        assert_eq!(ascii("a\u{e9}b\tc"), "a\\u{e9}b\\u{9}c");
        let violation = Violation::new("docs/\u{e7}.md", "broken");
        assert_eq!(violation.to_string(), "docs/\\u{e7}.md: broken");
    }

    #[test]
    fn a_group_counts_its_violations() {
        assert_eq!(group("check repo", &[]), vec!["check repo: ok"]);
        let lines = group(
            "check size",
            &[Violation::at("a.rs", 3, "x"), Violation::new("b.rs", "y")],
        );
        assert_eq!(
            lines,
            vec!["check size: 2 violations", "a.rs: line 3: x", "b.rs: y"]
        );
    }
}
