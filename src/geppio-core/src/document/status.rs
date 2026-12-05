//! What the status bar and the editor feedback line say about a document.
use geppio_i18n::{Msg, Text};

use super::codec::DocumentError;
use super::eol::editor_text;

/// A cursor position as displayed: 1-based line and 1-based column in characters (Unicode
/// scalar values), the steps the editor's caret takes with the arrow keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CursorPosition {
    pub line: usize,
    pub column: usize,
}

/// The position of LF-model UTF-16 offset `offset` (the unit of text input) in `text` (exact
/// or LF): CRLF is one line break, the offset is clamped to the model and an offset inside a
/// surrogate pair counts the characters before the pair.
pub fn document_cursor(text: &str, offset: usize) -> CursorPosition {
    let model = editor_text(text);
    let (mut line, mut column, mut units) = (1, 1, 0);
    for c in model.chars() {
        units += c.len_utf16();
        if units > offset {
            break;
        }
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    CursorPosition { line, column }
}

/// The position of UTF-8 offset `offset` (clamped, rounded down to a character) in an LF
/// model.
pub fn cursor_at(model: &str, offset: usize) -> CursorPosition {
    let mut offset = offset.min(model.len());
    while !model.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &model[..offset];
    let line_start = before.rfind('\n').map_or(0, |at| at + 1);
    CursorPosition {
        line: before.bytes().filter(|&b| b == b'\n').count() + 1,
        column: before[line_start..].chars().count() + 1,
    }
}

/// `Ln {line}, Col {column}`.
pub fn cursor_label(position: CursorPosition) -> Text {
    Text::new(Msg::DocumentsStatusCursor)
        .arg(position.line)
        .arg(position.column)
}

/// Status bar tooltips and accessible names.
pub const CURSOR_TITLE: Msg = Msg::DocumentsStatusCursorTitle;
pub const ENCODING_TITLE: Msg = Msg::DocumentsStatusEncodingTitle;
pub const EOL_TITLE: Msg = Msg::DocumentsStatusEolTitle;
pub const LANGUAGE_LABEL: Msg = Msg::DocumentsStatusLanguageLabel;
pub const LANGUAGE_TITLE: Msg = Msg::DocumentsStatusLanguageTitle;
pub const NO_FILE: Msg = Msg::DocumentsNoOpenFile;

/// `UTF-8` or `UTF-8 BOM`: encoding names, the same in every language.
pub fn encoding_label(bom: bool) -> &'static str {
    if bom { "UTF-8 BOM" } else { "UTF-8" }
}

/// The status bar's document state (`data-status-document`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocumentState {
    Busy,
    Error { conflict: bool },
    None,
    Dirty,
    Saved,
}

impl DocumentState {
    /// From the active document: an operation running, the error shown (by its code), whether
    /// a document is open and whether its draft differs from the disk text.
    pub fn of(busy: bool, error: Option<DocumentError>, open: bool, dirty: bool) -> Self {
        if busy {
            Self::Busy
        } else if let Some(code) = error {
            Self::Error {
                conflict: code == DocumentError::Conflict,
            }
        } else if !open {
            Self::None
        } else if dirty {
            Self::Dirty
        } else {
            Self::Saved
        }
    }
    pub fn label(self) -> Msg {
        match self {
            Self::Busy => Msg::DocumentsStateBusy,
            Self::Error { conflict: true } => Msg::DocumentsStateConflict,
            Self::Error { conflict: false } => Msg::DocumentsStateError,
            Self::None => Msg::DocumentsStateNone,
            Self::Dirty => Msg::DocumentsStateDirty,
            Self::Saved => Msg::DocumentsStateSaved,
        }
    }
    /// The `data-status-document` value.
    pub fn key(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Error { .. } => "error",
            Self::None => "none",
            Self::Dirty => "dirty",
            Self::Saved => "saved",
        }
    }
}

/// The open document as the feedback line needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedbackDocument {
    pub untitled: bool,
    pub bom: bool,
    pub dirty: bool,
}

/// The editor's feedback line: an operation, then a notice, then an error, then the
/// document's state.
pub fn feedback_label(
    busy: bool,
    notice: Option<&Text>,
    error: Option<&Text>,
    unresolved: bool,
    document: Option<FeedbackDocument>,
) -> Text {
    if busy {
        return Msg::DocumentsFeedbackBusy.into();
    }
    if let Some(text) = notice.or(error) {
        return text.clone();
    }
    if unresolved {
        return Msg::DocumentsFeedbackUnresolved.into();
    }
    Text::new(match document {
        None => Msg::DocumentsFeedbackNone,
        Some(d) if d.dirty => Msg::DocumentsUnsavedChanges,
        Some(d) if d.untitled => Msg::DocumentsFeedbackUntitled,
        Some(d) if d.bom => Msg::DocumentsFeedbackSavedBom,
        Some(_) => Msg::DocumentsFeedbackSaved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::{Locale, text};

    #[test]
    fn positions_count_character_columns_on_the_lf_model() {
        let at = |text, offset| {
            let p = document_cursor(text, offset);
            (p.line, p.column)
        };
        // "😀" is one character (two UTF-16 units of the offset).
        assert_eq!(at("a\r\nb\rc\n😀x", 9), (4, 3));
        assert_eq!(at("a\r\nb\rc\n😀x", 8), (4, 2));
        assert_eq!(at("a\r\nb", 2), (2, 1));
        assert_eq!(at("😀", 1), (1, 1), "inside the pair: before it");
        assert_eq!(at("😀", 2), (1, 2));
        assert_eq!(
            at("e\u{301}x", 2),
            (1, 3),
            "a combining mark is a character"
        );
        assert_eq!(at("ab", 99), (1, 3));
        let p = cursor_at("a\nb😀x", 7);
        assert_eq!((p.line, p.column), (2, 3));
        assert_eq!(cursor_label(p).render(Locale::PtBr), "Ln 2, Col 3");
        assert_eq!(encoding_label(true), "UTF-8 BOM");
        let state = DocumentState::of(false, Some(DocumentError::Conflict), true, true);
        assert_eq!(
            (text(Locale::PtBr, state.label()), state.key()),
            ("Conflito no arquivo", "error")
        );
        assert_eq!(
            text(
                Locale::PtBr,
                DocumentState::of(false, None, true, false).label()
            ),
            "Salvo"
        );
        let saved = FeedbackDocument {
            untitled: false,
            bom: true,
            dirty: false,
        };
        assert_eq!(
            feedback_label(false, None, None, false, Some(saved)).render(Locale::PtBr),
            "Salvo · UTF-8 com BOM"
        );
        let plain = FeedbackDocument {
            bom: false,
            ..saved
        };
        assert_eq!(
            feedback_label(false, None, None, false, Some(plain)).render(Locale::PtBr),
            "Salvo · UTF-8"
        );
        let (notice, error) = (Text::new(Msg::CommonOk), Text::new(Msg::CommonCancel));
        assert_eq!(
            feedback_label(false, Some(&notice), Some(&error), true, None),
            notice
        );
    }
}
