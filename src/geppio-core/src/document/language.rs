//! Document languages. The language is a
//! preference shown and chosen in the status bar; it never changes bytes. The project file
//! remembers it by its stable id ([`DocumentLanguage::id`]), never by its display name.
use geppio_i18n::Msg;

/// A language the status bar offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocumentLanguage {
    PlainText,
    Json,
    TypeScript,
    JavaScript,
    Markdown,
    Css,
    Html,
}

/// The status bar's list, in its order (`DOCUMENT_LANGUAGES`).
pub const DOCUMENT_LANGUAGES: [DocumentLanguage; 7] = [
    DocumentLanguage::PlainText,
    DocumentLanguage::Json,
    DocumentLanguage::TypeScript,
    DocumentLanguage::JavaScript,
    DocumentLanguage::Markdown,
    DocumentLanguage::Css,
    DocumentLanguage::Html,
];

impl DocumentLanguage {
    /// The stable id stored in the project file and used as the select's value.
    pub fn id(self) -> &'static str {
        match self {
            Self::PlainText => "plain-text",
            Self::Json => "json",
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
            Self::Markdown => "markdown",
            Self::Css => "css",
            Self::Html => "html",
        }
    }

    /// The language with this stable id.
    pub fn from_id(id: &str) -> Option<Self> {
        DOCUMENT_LANGUAGES.into_iter().find(|l| l.id() == id)
    }

    /// The display name ("Texto simples", "JSON", …).
    pub fn label(self) -> Msg {
        match self {
            Self::PlainText => Msg::DocumentsLanguagePlainText,
            Self::Json => Msg::DocumentsLanguageJson,
            Self::TypeScript => Msg::DocumentsLanguageTypescript,
            Self::JavaScript => Msg::DocumentsLanguageJavascript,
            Self::Markdown => Msg::DocumentsLanguageMarkdown,
            Self::Css => Msg::DocumentsLanguageCss,
            Self::Html => Msg::DocumentsLanguageHtml,
        }
    }

    /// The editor language identifier for it.
    pub fn editor_id(self) -> &'static str {
        match self {
            Self::PlainText => "plaintext",
            Self::Json => "json",
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
            Self::Markdown => "markdown",
            Self::Css => "css",
            Self::Html => "html",
        }
    }
}

/// The language of a file name by its last extension, case-insensitive.
/// A name without a dot is its own extension.
pub fn document_language(name: &str) -> DocumentLanguage {
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "json" => DocumentLanguage::Json,
        "ts" | "tsx" | "mts" | "cts" => DocumentLanguage::TypeScript,
        "js" | "jsx" | "mjs" | "cjs" => DocumentLanguage::JavaScript,
        "md" => DocumentLanguage::Markdown,
        "css" => DocumentLanguage::Css,
        "html" | "htm" => DocumentLanguage::Html,
        _ => DocumentLanguage::PlainText,
    }
}

/// Whether a file of this name is prose, by its last extension, case-insensitive. Anything else may be
/// code, where a blank that is no space makes a difference and is marked.
pub fn is_prose(name: &str) -> bool {
    let name = name.to_lowercase();
    let extension = name.rsplit_once('.').map(|(_, own)| own);
    matches!(extension, Some("txt" | "md" | "markdown"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::{Locale, text};

    #[test]
    fn prose_goes_by_the_extension() {
        for name in ["notes.txt", "README.MD", "a.b.markdown"] {
            assert!(is_prose(name), "{name}");
        }
        for name in ["a.rs", "a.md.ps1", "Makefile", "txt", "a.md."] {
            assert!(!is_prose(name), "{name}");
        }
    }

    #[test]
    fn extensions_ids_and_labels() {
        assert_eq!(document_language("TEST.TSX"), DocumentLanguage::TypeScript);
        assert_eq!(document_language("file.json"), DocumentLanguage::Json);
        assert_eq!(document_language("unknown"), DocumentLanguage::PlainText);
        assert_eq!(document_language("md"), DocumentLanguage::Markdown);
        assert_eq!(document_language("a.md."), DocumentLanguage::PlainText);
        assert_eq!(
            DocumentLanguage::from_id("css"),
            Some(DocumentLanguage::Css)
        );
        assert_eq!(DocumentLanguage::from_id("CSS"), None);
        assert_eq!(DocumentLanguage::from_id("Rust"), None);
        for language in DOCUMENT_LANGUAGES {
            assert_eq!(DocumentLanguage::from_id(language.id()), Some(language));
        }
        let pt: Vec<&str> = DOCUMENT_LANGUAGES
            .iter()
            .map(|l| text(Locale::PtBr, l.label()))
            .collect();
        assert_eq!(
            pt,
            [
                "Texto simples",
                "JSON",
                "TypeScript",
                "JavaScript",
                "Markdown",
                "CSS",
                "HTML"
            ]
        );
        assert_eq!(
            text(Locale::En, DocumentLanguage::PlainText.label()),
            "Plain text"
        );
    }
}
