//! LF-model edits applied to the exact draft. Untouched spans keep their exact bytes,
//! mixed endings included; inserted line breaks take the draft's first ending.
//!
//! Offsets are UTF-8 bytes of the LF model. An offset inside a character is refused like an
//! out-of-range one.
use super::eol::{editor_text, first_newline};

/// One editor change in LF-model coordinates of the text before the change set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub offset: usize,
    pub length: usize,
    pub text: String,
}

impl TextChange {
    pub fn new(offset: usize, length: usize, text: impl Into<String>) -> Self {
        Self {
            offset,
            length,
            text: text.into(),
        }
    }
}

/// A change set that does not fit the model (`'Invalid editor change range'`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidChange;

impl std::fmt::Display for InvalidChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invalid editor change range")
    }
}

impl std::error::Error for InvalidChange {}

/// Maps LF-model offsets of an exact text to exact offsets: each CRLF is one model unit.
struct ModelOffsets {
    /// Model offsets of the line breaks that are CRLF in the exact text.
    crlf: Vec<usize>,
    model_len: usize,
}

impl ModelOffsets {
    fn new(exact: &str) -> Self {
        let bytes = exact.as_bytes();
        let mut crlf = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                crlf.push(i - crlf.len());
                i += 1;
            }
            i += 1;
        }
        Self {
            model_len: bytes.len() - crlf.len(),
            crlf,
        }
    }
    /// The exact offset after `model` model bytes.
    fn exact(&self, model: usize) -> usize {
        model + self.crlf.partition_point(|&at| at < model)
    }
}

fn with_newline(text: &str, newline: &str) -> String {
    let model = editor_text(text);
    if newline == "\n" {
        model.into_owned()
    } else {
        model.replace('\n', newline)
    }
}

/// Applies simultaneous LF-model changes to the exact text. Changes apply from the last
/// offset backward (equal offsets in the given order) and may not overlap; a change's text
/// is LF-normalized and its breaks take the draft's first ending, or `fallback_newline`
/// when the draft has none.
pub fn apply_document_changes(
    previous: &str,
    changes: &[TextChange],
    fallback_newline: &str,
) -> Result<String, InvalidChange> {
    let offsets = ModelOffsets::new(previous);
    let newline = first_newline(previous).unwrap_or(fallback_newline);
    let mut order: Vec<&TextChange> = changes.iter().collect();
    // Stable: equal offsets keep their order, as Array.prototype.sort does.
    order.sort_by_key(|c| std::cmp::Reverse(c.offset));
    let mut result = previous.as_bytes().to_vec();
    let mut end = offsets.model_len;
    for change in order {
        let stop = change
            .offset
            .checked_add(change.length)
            .ok_or(InvalidChange)?;
        if stop > end {
            return Err(InvalidChange);
        }
        let (from, to) = (offsets.exact(change.offset), offsets.exact(stop));
        if !previous.is_char_boundary(from) || !previous.is_char_boundary(to) {
            return Err(InvalidChange);
        }
        result.splice(from..to, with_newline(&change.text, newline).into_bytes());
        end = change.offset;
    }
    String::from_utf8(result).map_err(|_| InvalidChange)
}

/// The exact draft for a new LF model text: the common prefix and suffix keep their exact
/// bytes, the differing middle takes the draft's first ending.
pub fn apply_editor_text(previous: &str, next: &str) -> String {
    let old = editor_text(previous);
    if old == next {
        return previous.to_owned();
    }
    let (o, n) = (old.as_bytes(), next.as_bytes());
    let (mut start, mut end, mut next_end) = (0, o.len(), n.len());
    while start < end && start < next_end && o[start] == n[start] {
        start += 1;
    }
    while end > start && next_end > start && o[end - 1] == n[next_end - 1] {
        end -= 1;
        next_end -= 1;
    }
    let offsets = ModelOffsets::new(previous);
    let newline = first_newline(previous).unwrap_or("\n");
    let bytes = previous.as_bytes();
    let mut out = Vec::with_capacity(previous.len() + n.len());
    out.extend_from_slice(&bytes[..offsets.exact(start)]);
    for &b in &n[start..next_end] {
        if b == b'\n' {
            out.extend_from_slice(newline.as_bytes());
        } else {
            out.push(b);
        }
    }
    out.extend_from_slice(&bytes[offsets.exact(end)..]);
    // The result's LF model is `next` and only ASCII line breaks differ, so it is UTF-8.
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_endings_and_astral_text_survive() {
        let source = "a\r\nb\nc\rd😀";
        let change = |offset, length, text: &str| TextChange::new(offset, length, text);
        assert_eq!(
            apply_document_changes(source, &[change(0, 1, "A"), change(4, 1, "C")], "\n"),
            Ok("A\r\nb\nC\rd😀".to_owned())
        );
        assert_eq!(
            apply_document_changes(source, &[change(1, 0, "\nnew")], "\n"),
            Ok("a\r\nnew\r\nb\nc\rd😀".to_owned())
        );
        assert_eq!(
            apply_document_changes("", &[change(0, 0, "replacement\n")], "\r\n"),
            Ok("replacement\r\n".to_owned())
        );
        assert_eq!(
            apply_document_changes(source, &[change(1, 3, ""), change(2, 1, "")], "\n"),
            Err(InvalidChange)
        );
        // Inside the emoji (model bytes 7..11).
        assert_eq!(
            apply_document_changes(source, &[change(8, 0, "x")], "\n"),
            Err(InvalidChange)
        );
        // Equal offsets apply in order, so the later insert lands first.
        assert_eq!(
            apply_document_changes("ab", &[change(1, 0, "x"), change(1, 0, "y")], "\n"),
            Ok("ayxb".to_owned())
        );
        let raw = "a\r\nb\nc\rd😀";
        assert_eq!(apply_editor_text(raw, &editor_text(raw)), raw);
        assert_eq!(apply_editor_text(raw, "a\nb!\nc\nd😀"), "a\r\nb!\nc\rd😀");
        assert_eq!(apply_editor_text("a\r\nb", "a\nb\nc"), "a\r\nb\r\nc");
        assert_eq!(apply_editor_text("😀", "😁😀"), "😁😀");
    }
}
