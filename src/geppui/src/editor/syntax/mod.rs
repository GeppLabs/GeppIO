//! Project-owned syntax highlighting: one incremental line tokenizer per language with a
//! small state carried from line to line (block comments, multi-line strings, template
//! literals, embedded scripts and fenced code), and a [`Highlighter`] caching the state at
//! the start of every line up to the furthest line asked for. An edit invalidates the cache
//! from its first line; re-tokenizing stops early when the state after the edited lines
//! matches the cached one, so typing in a megabyte document only re-reads a few lines.
//!
//! Tokens are byte ranges of one line. Text outside tokens has the editor's text colour.
use std::collections::HashMap;

use super::buffer::TextBuffer;

mod css;
mod html;
mod js;
mod json;
mod lexer;
mod markdown;
mod powershell;
mod rust;
mod toml;
mod yaml;

use lexer::Lexer;

/// A highlighting language. Identifiers are lowercase language ids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Language {
    #[default]
    PlainText,
    TypeScript,
    JavaScript,
    Json,
    Css,
    Html,
    Markdown,
    Rust,
    PowerShell,
    Yaml,
    Toml,
}

impl Language {
    pub const ALL: [Language; 11] = [
        Self::PlainText,
        Self::TypeScript,
        Self::JavaScript,
        Self::Json,
        Self::Css,
        Self::Html,
        Self::Markdown,
        Self::Rust,
        Self::PowerShell,
        Self::Yaml,
        Self::Toml,
    ];

    /// The language of an id (`plaintext`, `typescript`, `json`, …) or a common alias
    /// or extension (`ts`, `jsx`, `md`, `rs`, `ps1`, `yml`, …), case-insensitive; anything
    /// else is plain text.
    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "typescript" | "ts" | "tsx" | "mts" | "cts" | "typescriptreact" => Self::TypeScript,
            "javascript" | "js" | "jsx" | "mjs" | "cjs" | "javascriptreact" => Self::JavaScript,
            "json" | "jsonc" | "json5" => Self::Json,
            "css" => Self::Css,
            "html" | "htm" | "xhtml" => Self::Html,
            "markdown" | "md" => Self::Markdown,
            "rust" | "rs" => Self::Rust,
            "powershell" | "ps1" | "psm1" | "psd1" | "pwsh" | "ps" => Self::PowerShell,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            _ => Self::PlainText,
        }
    }

    /// The id of the language.
    pub fn id(self) -> &'static str {
        match self {
            Self::PlainText => "plaintext",
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
            Self::Json => "json",
            Self::Css => "css",
            Self::Html => "html",
            Self::Markdown => "markdown",
            Self::Rust => "rust",
            Self::PowerShell => "powershell",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
        }
    }

    /// The line comment token (`Ctrl+/`), if the language has one.
    pub fn line_comment(self) -> Option<&'static str> {
        match self {
            Self::TypeScript | Self::JavaScript | Self::Json | Self::Rust => Some("//"),
            Self::PowerShell | Self::Yaml | Self::Toml => Some("#"),
            Self::PlainText | Self::Css | Self::Html | Self::Markdown => None,
        }
    }

    /// The block comment tokens (`Shift+Alt+A`, and `Ctrl+/` without a line comment).
    pub fn block_comment(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::TypeScript | Self::JavaScript | Self::Json | Self::Css | Self::Rust => {
                Some(("/*", "*/"))
            }
            Self::Html | Self::Markdown => Some(("<!--", "-->")),
            Self::PowerShell => Some(("<#", "#>")),
            Self::PlainText | Self::Yaml | Self::Toml => None,
        }
    }

    fn code(self) -> u8 {
        Self::ALL.iter().position(|&l| l == self).unwrap_or(0) as u8
    }
    fn from_code(code: u8) -> Self {
        Self::ALL
            .get(code as usize)
            .copied()
            .unwrap_or(Self::PlainText)
    }
}

/// What a token is, for its colour and font style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Comment,
    String,
    /// An escape sequence inside a string, or an HTML entity.
    Escape,
    Number,
    Keyword,
    /// A type, class or capitalized identifier.
    Type,
    Function,
    /// A property, field or key.
    Property,
    /// Operators and punctuation.
    Operator,
    /// An HTML (or JSX) tag name, a CSS selector or a TOML table name.
    Tag,
    /// An HTML attribute name, a CSS property.
    Attribute,
    /// A Markdown heading.
    Heading,
    /// Markdown emphasis (italic).
    Emphasis,
    /// Markdown strong emphasis (bold).
    Strong,
    /// Markdown inline code and code blocks.
    Code,
    /// A Markdown link.
    Link,
    /// Literals such as `true`, `false`, `null`, and value keywords.
    Constant,
    Regex,
    /// Variables with a sigil (`$name`), YAML anchors and aliases.
    Variable,
    /// Decorators, attributes, doctypes and document markers.
    Meta,
}

/// One token: a byte range of its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub start: u32,
    pub end: u32,
    pub kind: TokenKind,
}

impl Token {
    pub fn range(&self) -> std::ops::Range<usize> {
        self.start as usize..self.end as usize
    }
}

/// The tokenizer state at a line start. Each language reads the fields its own way;
/// `host*` hold an outer language's state while an embedded one runs (HTML scripts and
/// styles, Markdown fences).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LineState {
    pub(crate) mode: u8,
    pub(crate) aux: u8,
    pub(crate) depth: u8,
    pub(crate) stack: u32,
    pub(crate) host: u8,
    pub(crate) host_aux: u8,
    pub(crate) embed: u8,
}

/// Tokens of `line` into `out` (appended), starting in `state`; returns the next line's state.
pub fn tokenize_line(
    language: Language,
    line: &str,
    state: LineState,
    out: &mut Vec<Token>,
) -> LineState {
    let mut lx = Lexer::new(line, out);
    run(language, &mut lx, state)
}

/// Runs `language` over the lexer's remaining text.
fn run(language: Language, lx: &mut Lexer, state: LineState) -> LineState {
    match language {
        Language::PlainText => state,
        Language::TypeScript => js::line(lx, state, true),
        Language::JavaScript => js::line(lx, state, false),
        Language::Json => json::line(lx, state),
        Language::Css => css::line(lx, state),
        Language::Html => html::line(lx, state),
        Language::Markdown => markdown::line(lx, state),
        Language::Rust => rust::line(lx, state),
        Language::PowerShell => powershell::line(lx, state),
        Language::Yaml => yaml::line(lx, state),
        Language::Toml => toml::line(lx, state),
    }
}

/// Lines whose tokens stay cached between frames (visible lines repaint at every blink).
const LINE_CACHE: usize = 512;

/// Line start states of one document, valid up to the furthest line asked for.
#[derive(Clone, Debug, Default)]
pub struct Highlighter {
    language: Language,
    /// The state at the start of each line, computed for `states.len()` lines.
    states: Vec<LineState>,
    /// `states[..valid]` are exact; later ones are stale (but shifted with their lines).
    valid: usize,
    /// The last line an edit touched since `valid` last caught up: past it, a computed
    /// state equal to the cached one proves the rest of the cache exact.
    dirty_end: usize,
    scratch: Vec<Token>,
    /// Tokens of recently painted lines.
    lines: HashMap<usize, Vec<Token>>,
}

impl Highlighter {
    pub fn language(&self) -> Language {
        self.language
    }
    pub fn set_language(&mut self, language: Language) {
        if language != self.language {
            self.language = language;
            self.reset();
        }
    }
    /// Forgets every cached state (new text or language).
    pub fn reset(&mut self) {
        self.states.clear();
        self.valid = 0;
        self.dirty_end = 0;
        self.lines.clear();
    }

    /// Lines `line..=line + removed` became `line..=line + added`.
    pub fn edited(&mut self, line: usize, removed: usize, added: usize) {
        self.lines.clear();
        if self.language == Language::PlainText {
            return;
        }
        let known = self.states.len();
        if line + 1 < known {
            let hi = (line + 1 + removed).min(known);
            let fill = self.states[line];
            self.states
                .splice(line + 1..hi, std::iter::repeat_n(fill, added));
        } else if line < known && removed > 0 {
            self.states.truncate(line + 1);
        }
        self.valid = self.valid.min(line + 1);
        let shifted = if self.dirty_end > line + removed {
            self.dirty_end + added - removed
        } else if self.dirty_end >= line {
            line + added
        } else {
            self.dirty_end
        };
        self.dirty_end = shifted.max(line + added);
    }

    /// Makes the start states of lines `..=upto` exact.
    fn ensure(&mut self, buffer: &TextBuffer, upto: usize) {
        let upto = upto.min(buffer.line_count().saturating_sub(1));
        if self.states.is_empty() {
            self.states.push(LineState::default());
            self.valid = 1;
        }
        let mut i = self.valid.max(1);
        while i <= upto {
            self.scratch.clear();
            let state = tokenize_line(
                self.language,
                buffer.line(i - 1),
                self.states[i - 1],
                &mut self.scratch,
            );
            if i < self.states.len() {
                if i > self.dirty_end && self.states[i] == state {
                    // Converged: the cached states after this line still hold.
                    self.valid = self.states.len();
                    i = self.valid;
                    continue;
                }
                self.states[i] = state;
            } else {
                self.states.push(state);
            }
            i += 1;
            self.valid = i;
        }
    }

    /// The tokens of `line` into `out` (cleared first).
    pub fn line_tokens(&mut self, buffer: &TextBuffer, line: usize, out: &mut Vec<Token>) {
        self.line_tokens_in(buffer, line, 0..usize::MAX, out);
    }

    /// The tokens of `line` overlapping `window` (line bytes) into `out` (cleared first): a
    /// long line's visible part costs its own size, not the line's, once cached.
    pub fn line_tokens_in(
        &mut self,
        buffer: &TextBuffer,
        line: usize,
        window: std::ops::Range<usize>,
        out: &mut Vec<Token>,
    ) {
        out.clear();
        if self.language == Language::PlainText || line >= buffer.line_count() {
            return;
        }
        if !self.lines.contains_key(&line) {
            self.ensure(buffer, line);
            let mut tokens = Vec::new();
            tokenize_line(
                self.language,
                buffer.line(line),
                self.states[line],
                &mut tokens,
            );
            if self.lines.len() >= LINE_CACHE {
                self.lines.clear();
            }
            self.lines.insert(line, tokens);
        }
        let tokens = &self.lines[&line];
        let from = tokens.partition_point(|t| (t.end as usize) <= window.start);
        out.extend(
            tokens[from..]
                .iter()
                .take_while(|t| (t.start as usize) < window.end),
        );
    }

    /// The exact start state of `line` (tests and diagnostics).
    pub fn state_at(&mut self, buffer: &TextBuffer, line: usize) -> LineState {
        self.ensure(buffer, line);
        self.states[line.min(self.states.len() - 1)]
    }
}

#[cfg(test)]
mod tests;
