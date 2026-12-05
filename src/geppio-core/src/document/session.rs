//! Open-document and draft rules of one window.
use geppio_i18n::{Msg, Text};

use super::codec::{DocumentError, encoded_len};
use super::eol::editor_text;
use super::{DOCUMENT_LIMIT, SESSION_BYTES, SESSION_COUNT};

/// The error a refused draft edit shows (its code is `oversized`).
pub const DRAFT_REFUSED: Msg = Msg::DocumentsDraftRefused;

/// The name of the `n`-th untitled document of a window, counting from 1. The host renders
/// it once, when the document is created: from then on it is the document's name.
pub fn untitled_name(n: usize) -> Text {
    Text::new(Msg::DocumentsUntitledName).arg(n)
}

/// Whether one more untitled document fits (`create`): at most eight documents.
pub fn admits_untitled(open: usize) -> Result<(), DocumentError> {
    if open >= SESSION_COUNT {
        Err(DocumentError::Limit)
    } else {
        Ok(())
    }
}

/// Whether a file of `candidate` bytes may open next to `open` documents whose files hold
/// `open_bytes` (`select`): at most eight documents and 8 MiB of their files.
pub fn admits_document(
    open: usize,
    open_bytes: usize,
    candidate: usize,
) -> Result<(), DocumentError> {
    if open >= SESSION_COUNT || open_bytes.saturating_add(candidate) > SESSION_BYTES {
        Err(DocumentError::Limit)
    } else {
        Ok(())
    }
}

/// The bytes a draft would take on disk (`TextEncoder` length plus the mark).
pub fn draft_bytes(text: &str, bom: bool) -> usize {
    encoded_len(text, bom)
}

/// Whether a draft edit is accepted: at most 1 MiB with its mark, and the window's drafts at
/// most 8 MiB, counting `other_drafts` bytes for every other tab. A refusal keeps the
/// previous draft and shows [`DRAFT_REFUSED`].
pub fn accepts_draft(text: &str, bom: bool, other_drafts: usize) -> bool {
    let bytes = draft_bytes(text, bom);
    bytes <= DOCUMENT_LIMIT && other_drafts.saturating_add(bytes) <= SESSION_BYTES
}

/// The draft an exact editor proposal becomes: when its LF model equals the
/// disk text's, the disk text itself, so returning to it is never dirty.
pub fn restore_disk_text<'a>(value: &'a str, disk: &'a str) -> &'a str {
    if editor_text(value) == editor_text(disk) {
        disk
    } else {
        value
    }
}

/// `text` cut to at most `max` UTF-16 units (`String.prototype.slice`). A surrogate pair the
/// cut would split is dropped whole.
pub fn truncate_utf16(text: &str, max: usize) -> &str {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return &text[..at];
        }
    }
    text
}

/// A tab's name: the file name, at most 255 UTF-16 units.
pub fn document_name(file: &str) -> &str {
    truncate_utf16(file, 255)
}

/// A tab's label: `parent/name`, or the name alone when the parent is a drive root (empty),
/// at most 511 UTF-16 units.
pub fn document_label(parent: &str, file: &str) -> String {
    let joined = if parent.is_empty() {
        file.to_owned()
    } else if file.is_empty() {
        parent.to_owned()
    } else {
        format!("{parent}/{file}")
    };
    truncate_utf16(&joined, 511).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_names_and_disk_restoration() {
        assert_eq!(
            untitled_name(3).render(geppio_i18n::Locale::PtBr),
            "Sem título 3"
        );
        assert!(admits_untitled(7).is_ok());
        assert_eq!(admits_untitled(8), Err(DocumentError::Limit));
        assert!(admits_document(7, 7 * DOCUMENT_LIMIT, DOCUMENT_LIMIT).is_ok());
        assert_eq!(
            admits_document(2, SESSION_BYTES, 1),
            Err(DocumentError::Limit)
        );
        assert!(accepts_draft(&"x".repeat(DOCUMENT_LIMIT - 3), true, 0));
        assert!(!accepts_draft(&"x".repeat(DOCUMENT_LIMIT - 2), true, 0));
        assert!(!accepts_draft("x", false, SESSION_BYTES));
        assert_eq!(restore_disk_text("a\nb\n", "a\r\nb\r"), "a\r\nb\r");
        assert_eq!(restore_disk_text("a\nc", "a\r\nb"), "a\nc");
        assert_eq!(truncate_utf16("a😀b", 2), "a");
        assert_eq!(truncate_utf16("a😀b", 3), "a😀");
        assert_eq!(document_label("", "a.txt"), "a.txt");
        assert_eq!(document_label("src", "a.ts"), "src/a.ts");
        assert_eq!(document_name(&"x".repeat(300)).len(), 255);
    }
}
