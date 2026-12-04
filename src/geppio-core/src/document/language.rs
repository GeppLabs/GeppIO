//! Document languages. The language is a
//! session-only preference shown and chosen in the status bar; it never changes bytes.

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
    /// The label shown and persisted (`'Texto simples'`, `'JSON'`, …).
    pub fn label(self) -> &'static str {
        match self {
            Self::PlainText => "Texto simples",
            Self::Json => "JSON",
            Self::TypeScript => "TypeScript",
            Self::JavaScript => "JavaScript",
            Self::Markdown => "Markdown",
            Self::Css => "CSS",
            Self::Html => "HTML",
        }
    }

    pub fn parse(label: &str) -> Option<Self> {
        DOCUMENT_LANGUAGES.into_iter().find(|l| l.label() == label)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_and_labels() {
        assert_eq!(document_language("TEST.TSX"), DocumentLanguage::TypeScript);
        assert_eq!(document_language("file.json"), DocumentLanguage::Json);
        assert_eq!(document_language("unknown"), DocumentLanguage::PlainText);
        assert_eq!(document_language("md"), DocumentLanguage::Markdown);
        assert_eq!(document_language("a.md."), DocumentLanguage::PlainText);
        assert_eq!(DocumentLanguage::parse("CSS"), Some(DocumentLanguage::Css));
        assert_eq!(DocumentLanguage::parse("Rust"), None);
    }
}
