//! What the status bar and the editor feedback line say about a document.
use super::codec::DocumentError;
use super::eol::editor_text;

/// A cursor position as displayed: 1-based line and 1-based column in UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CursorPosition {
    pub line: usize,
    pub column: usize,
}

/// The position of LF-model UTF-16 offset `offset` in `text` (exact or LF): CRLF is one
/// line break and the offset is clamped to the model.
pub fn document_cursor(text: &str, offset: usize) -> CursorPosition {
    let model = editor_text(text);
    let (mut line, mut column, mut units) = (1, 1, 0);
    for c in model.chars() {
        if units >= offset {
            break;
        }
        if c == '\n' {
            line += 1;
            column = 1;
        } else {
            // An offset inside a surrogate pair counts its first unit only.
            column += c.len_utf16().min(offset - units);
        }
        units += c.len_utf16();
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
        column: before[line_start..].encode_utf16().count() + 1,
    }
}

/// `Ln {line}, Col {column}`.
pub fn cursor_label(position: CursorPosition) -> String {
    format!("Ln {}, Col {}", position.line, position.column)
}

/// Status bar tooltips and accessible names.
pub const CURSOR_TITLE: &str = "Posição do cursor; coluna em unidades UTF-16";
pub const ENCODING_TITLE: &str = "Codificação do documento";
pub const EOL_TITLE: &str = "Finais de linha reais no buffer";
pub const LANGUAGE_LABEL: &str = "Linguagem do documento";
pub const LANGUAGE_TITLE: &str =
    "Preferência de linguagem nesta sessão; não altera bytes ou realce";
pub const NO_FILE: &str = "Nenhum arquivo aberto";

/// `UTF-8` or `UTF-8 BOM`.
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
    pub fn label(self) -> &'static str {
        match self {
            Self::Busy => "Operação em andamento",
            Self::Error { conflict: true } => "Conflito no arquivo",
            Self::Error { conflict: false } => "Erro no documento",
            Self::None => "Nenhum documento",
            Self::Dirty => "Não salvo",
            Self::Saved => "Salvo",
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
    notice: Option<&str>,
    error: Option<&str>,
    unresolved: bool,
    document: Option<FeedbackDocument>,
) -> String {
    if busy {
        return "Operação de arquivo em andamento…".to_owned();
    }
    if let Some(text) = notice.or(error) {
        return text.to_owned();
    }
    if unresolved {
        return "O estado no disco ainda precisa ser confirmado.".to_owned();
    }
    match document {
        None => "Seleção por diálogo nativo".to_owned(),
        Some(d) if d.dirty => "Alterações não salvas".to_owned(),
        Some(d) if d.untitled => "Documento sem destino · UTF-8".to_owned(),
        Some(d) => format!("Salvo · UTF-8{}", if d.bom { " com BOM" } else { "" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_utf16_columns_on_the_lf_model() {
        let at = |text, offset| {
            let p = document_cursor(text, offset);
            (p.line, p.column)
        };
        assert_eq!(at("a\r\nb\rc\n😀x", 9), (4, 4));
        assert_eq!(at("a\r\nb", 2), (2, 1));
        assert_eq!(at("😀", 1), (1, 2));
        assert_eq!(at("ab", 99), (1, 3));
        let p = cursor_at("a\nb😀x", 7);
        assert_eq!((p.line, p.column), (2, 4));
        assert_eq!(cursor_label(p), "Ln 2, Col 4");
        assert_eq!(encoding_label(true), "UTF-8 BOM");
        let state = DocumentState::of(false, Some(DocumentError::Conflict), true, true);
        assert_eq!(
            (state.label(), state.key()),
            ("Conflito no arquivo", "error")
        );
        assert_eq!(DocumentState::of(false, None, true, false).label(), "Salvo");
        let saved = FeedbackDocument {
            untitled: false,
            bom: true,
            dirty: false,
        };
        assert_eq!(
            feedback_label(false, None, None, false, Some(saved)),
            "Salvo · UTF-8 com BOM"
        );
        assert_eq!(feedback_label(false, Some("n"), Some("e"), true, None), "n");
    }
}
