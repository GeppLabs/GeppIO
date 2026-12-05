//! Line endings. The editor model is LF-only; the draft keeps the exact
//! endings, and each model version remembers its endings pattern so undo and redo restore
//! them: one letter per line break, `C` for CRLF, `R` for CR
//! and `L` for LF.
use std::borrow::Cow;

use geppio_i18n::Msg;

/// The LF editor model of `text`: CRLF and CR become LF.
pub fn editor_text(text: &str) -> Cow<'_, str> {
    if !text.contains('\r') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\r') {
        out.push_str(&rest[..at]);
        out.push('\n');
        rest = &rest[at + 1..];
        if let Some(tail) = rest.strip_prefix('\n') {
            rest = tail;
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The first line break of `text` (`text.match(/\r\n|\r|\n/)?.[0]`).
pub fn first_newline(text: &str) -> Option<&'static str> {
    let at = text.find(['\r', '\n'])?;
    let bytes = text.as_bytes();
    Some(if bytes[at] == b'\n' {
        "\n"
    } else if bytes.get(at + 1) == Some(&b'\n') {
        "\r\n"
    } else {
        "\r"
    })
}

/// Each line break of `text` in order: `C` (CRLF), `R` (CR) or `L` (LF).
pub fn model_endings(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                out.push('C');
                i += 1;
            }
            b'\r' => out.push('R'),
            b'\n' => out.push('L'),
            _ => {}
        }
        i += 1;
    }
    out
}

/// The exact text of an LF model version from its endings pattern; a break past the pattern
/// or under another letter stays LF.
pub fn apply_model_endings(normalized: &str, pattern: &str) -> String {
    let mut letters = pattern.chars();
    let mut out = String::with_capacity(normalized.len() + pattern.len());
    let mut rest = normalized;
    while let Some(at) = rest.find('\n') {
        out.push_str(&rest[..at]);
        out.push_str(match letters.next() {
            Some('C') => "\r\n",
            Some('R') => "\r",
            _ => "\n",
        });
        rest = &rest[at + 1..];
    }
    out.push_str(rest);
    out
}

/// The line endings a buffer actually holds, as the status bar names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EolKind {
    None,
    Lf,
    Crlf,
    Cr,
    Mixed,
}

impl EolKind {
    /// The status bar's name for it.
    pub fn label(self) -> Msg {
        match self {
            Self::None => Msg::DocumentsEolNone,
            Self::Lf => Msg::DocumentsEolLf,
            Self::Crlf => Msg::DocumentsEolCrlf,
            Self::Cr => Msg::DocumentsEolCr,
            Self::Mixed => Msg::DocumentsEolMixed,
        }
    }
}

/// Which endings `text` holds (stops at the second kind).
pub fn document_eol(text: &str) -> EolKind {
    let bytes = text.as_bytes();
    let mut seen: Option<EolKind> = None;
    let mut i = 0;
    while i < bytes.len() {
        let kind = match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                i += 1;
                Some(EolKind::Crlf)
            }
            b'\r' => Some(EolKind::Cr),
            b'\n' => Some(EolKind::Lf),
            _ => None,
        };
        if let Some(kind) = kind {
            match seen {
                Some(previous) if previous != kind => return EolKind::Mixed,
                _ => seen = Some(kind),
            }
        }
        i += 1;
    }
    seen.unwrap_or(EolKind::None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_and_patterns_round_trip() {
        let raw = "a\r\nb\nc\rd😀\r\r\n";
        assert_eq!(editor_text(raw), "a\nb\nc\nd😀\n\n");
        assert_eq!(model_endings(raw), "CLRRC");
        assert_eq!(apply_model_endings(&editor_text(raw), "CLRRC"), raw);
        assert_eq!(apply_model_endings("a\nb\nc", "RX"), "a\rb\nc");
        assert_eq!(first_newline("ab\r"), Some("\r"));
        assert_eq!(first_newline("ab\r\n\n"), Some("\r\n"));
        assert_eq!(first_newline("ab"), None);
        for (text, label) in [
            ("", "Sem EOL"),
            ("x\n", "LF"),
            ("x\r\n", "CRLF"),
            ("x\r", "CR"),
            ("x\r\ny\nz\r", "Misto"),
        ] {
            assert_eq!(
                geppio_i18n::text(geppio_i18n::Locale::PtBr, document_eol(text).label()),
                label
            );
        }
    }
}
