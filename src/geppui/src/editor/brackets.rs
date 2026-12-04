//! Bracket pairs: `()`, `[]` and `{}` (the
//! language's set) outside strings, comments and regular expressions, as the tokenizer
//! marks them. A closing bracket closes the nearest open bracket of its kind; the open
//! brackets above that one stay unclosed, and a closing bracket without an open one is
//! unexpected. Every bracket knows its nesting level (all kinds count together) for pair colourization.
//!
//! The per-line facts (brackets and Markdown heading levels) are cached with the tokenizer
//! state they were read in: an edit only re-reads its lines and the lines whose state it
//! changed, so the document index of a large file is rebuilt in one cheap pass.
use std::ops::Range;
use std::rc::Rc;

use super::buffer::TextBuffer;
use super::syntax::{Highlighter, Language, LineState, Token, TokenKind, tokenize_line};

/// The opening brackets a language pairs (the language configuration).
pub fn opening_brackets(language: Language) -> &'static [u8] {
    match language {
        Language::Json => b"{[",
        Language::Html => b"{(",
        _ => b"{[(",
    }
}

/// Whether the language colours its bracket pairs (`colorizedBracketPairs`; plain text has
/// none).
pub fn colorizes(language: Language) -> bool {
    language != Language::PlainText
}

/// 0 for `()`, 1 for `[]`, 2 for `{}`, with whether it opens.
fn kind_of(byte: u8) -> Option<(u8, bool)> {
    match byte {
        b'(' => Some((0, true)),
        b')' => Some((0, false)),
        b'[' => Some((1, true)),
        b']' => Some((1, false)),
        b'{' => Some((2, true)),
        b'}' => Some((2, false)),
        _ => None,
    }
}

fn opener(kind: u8) -> u8 {
    b"([{"[kind as usize]
}

/// Whether brackets inside a token of `kind` are text (the ignored token kinds).
fn ignored(language: Language, kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Comment
            | TokenKind::String
            | TokenKind::Escape
            | TokenKind::Regex
            | TokenKind::Link
    ) || (language == Language::Json && kind == TokenKind::Property)
}

/// One bracket of a line: its byte column, kind and direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineBracket {
    column: u32,
    kind: u8,
    open: bool,
}

/// What one line contributes, and the tokenizer state it was read in.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LineFacts {
    state: LineState,
    brackets: Vec<LineBracket>,
    /// A Markdown ATX heading's level (0 otherwise).
    heading: u8,
}

/// The facts of `line` read in `state`.
fn read_line(
    language: Language,
    line: &str,
    state: LineState,
    scratch: &mut Vec<Token>,
) -> LineFacts {
    let allowed = opening_brackets(language);
    let mut brackets = Vec::new();
    let eligible = |byte: u8| kind_of(byte).filter(|(kind, _)| allowed.contains(&opener(*kind)));
    let mut heading = 0;
    if language == Language::PlainText {
        for (i, &byte) in line.as_bytes().iter().enumerate() {
            if let Some((kind, open)) = eligible(byte) {
                brackets.push(LineBracket {
                    column: i as u32,
                    kind,
                    open,
                });
            }
        }
    } else {
        scratch.clear();
        tokenize_line(language, line, state, scratch);
        let mut token = 0;
        for (i, &byte) in line.as_bytes().iter().enumerate() {
            let Some((kind, open)) = eligible(byte) else {
                continue;
            };
            while token < scratch.len() && (scratch[token].end as usize) <= i {
                token += 1;
            }
            let inside = scratch
                .get(token)
                .filter(|t| (t.start as usize) <= i)
                .is_some_and(|t| ignored(language, t.kind));
            if !inside {
                brackets.push(LineBracket {
                    column: i as u32,
                    kind,
                    open,
                });
            }
        }
        if language == Language::Markdown
            && let Some(first) = scratch.first()
            && first.kind == TokenKind::Heading
        {
            let text = line.trim_start_matches(' ');
            if line.len() - text.len() <= 3 {
                heading = text.bytes().take_while(|&b| b == b'#').count().min(6) as u8;
            }
        }
    }
    LineFacts {
        state,
        brackets,
        heading,
    }
}

/// One bracket of the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bracket {
    pub offset: usize,
    /// 0 for `()`, 1 for `[]`, 2 for `{}`.
    pub kind: u8,
    pub open: bool,
    /// Nesting level (the open brackets around it); a pair shares one level.
    pub level: u32,
    /// The index of its partner, if paired.
    pub pair: Option<usize>,
}

impl Bracket {
    /// A closing bracket with no open bracket to close.
    pub fn unexpected(&self) -> bool {
        !self.open && self.pair.is_none()
    }
}

/// Every bracket of a document version, in text order, with the Markdown headings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BracketIndex {
    pub brackets: Vec<Bracket>,
    /// `(line, level)` of every Markdown heading.
    pub headings: Vec<(usize, u8)>,
}

impl BracketIndex {
    /// Pairs the brackets of `lines` (each with its line start).
    fn build<'a>(lines: impl Iterator<Item = (usize, usize, &'a LineFacts)>) -> Self {
        let mut brackets: Vec<Bracket> = Vec::new();
        let mut headings = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        for (line, start, facts) in lines {
            if facts.heading > 0 {
                headings.push((line, facts.heading));
            }
            for b in facts.brackets.iter().copied() {
                let index = brackets.len();
                let offset = start + b.column as usize;
                if b.open {
                    brackets.push(Bracket {
                        offset,
                        kind: b.kind,
                        open: true,
                        level: stack.len() as u32,
                        pair: None,
                    });
                    stack.push(index);
                    continue;
                }
                match stack.iter().rposition(|&j| brackets[j].kind == b.kind) {
                    Some(at) => {
                        stack.truncate(at + 1);
                        let open = stack.pop().unwrap_or(0);
                        brackets[open].pair = Some(index);
                        brackets.push(Bracket {
                            offset,
                            kind: b.kind,
                            open: false,
                            level: brackets[open].level,
                            pair: Some(open),
                        });
                    }
                    None => brackets.push(Bracket {
                        offset,
                        kind: b.kind,
                        open: false,
                        level: stack.len() as u32,
                        pair: None,
                    }),
                }
            }
        }
        Self { brackets, headings }
    }

    /// The brackets inside `range` (offsets), in text order.
    pub fn within(&self, range: Range<usize>) -> &[Bracket] {
        let from = self.brackets.partition_point(|b| b.offset < range.start);
        let to = self.brackets.partition_point(|b| b.offset < range.end);
        &self.brackets[from..to]
    }

    fn index_at(&self, offset: usize) -> Option<usize> {
        let i = self.brackets.partition_point(|b| b.offset < offset);
        (self.brackets.get(i)?.offset == offset).then_some(i)
    }

    /// The pair touching the caret at `offset` a paired bracket
    /// just before or just after it, the right one first. Returns both brackets' offsets,
    /// the opening one first.
    pub fn match_at(&self, offset: usize) -> Option<(usize, usize)> {
        let candidates = [Some(offset), offset.checked_sub(1)];
        candidates
            .into_iter()
            .flatten()
            .filter_map(|at| self.index_at(at))
            .find_map(|i| {
                let b = self.brackets[i];
                let other = self.brackets[b.pair?].offset;
                Some(if b.open {
                    (b.offset, other)
                } else {
                    (other, b.offset)
                })
            })
    }

    /// The innermost pair around `offset` its opening
    /// bracket ends at or before `offset` and its closing one starts at or after it.
    pub fn enclosing(&self, offset: usize) -> Option<(usize, usize)> {
        let mut i = self.brackets.partition_point(|b| b.offset < offset);
        while i > 0 {
            i -= 1;
            let b = self.brackets[i];
            match (b.open, b.pair) {
                (true, Some(close)) if self.brackets[close].offset >= offset => {
                    return Some((b.offset, self.brackets[close].offset));
                }
                // A closed pair before the caret: skip it as a whole.
                (false, Some(open)) => i = open,
                _ => {}
            }
        }
        None
    }

    /// The pairs as `(opening offset, closing offset)` whose opening is one of `openers`.
    pub fn pairs<'a>(&'a self, openers: &'a [u8]) -> impl Iterator<Item = (usize, usize)> + 'a {
        self.brackets.iter().filter_map(move |b| {
            let close = b
                .pair
                .filter(|_| b.open && openers.contains(&opener(b.kind)))?;
            Some((b.offset, self.brackets[close].offset))
        })
    }
}

/// The per-line cache and the index of the last version asked for.
#[derive(Clone, Debug, Default)]
pub struct BracketCache {
    lines: Vec<Option<LineFacts>>,
    index: Option<(u64, Rc<BracketIndex>)>,
    scratch: Vec<Token>,
}

impl BracketCache {
    /// Forgets everything (new text or language).
    pub fn reset(&mut self) {
        self.lines.clear();
        self.index = None;
    }

    /// Lines `line..=line + removed` became `line..=line + added`.
    pub fn edited(&mut self, line: usize, removed: usize, added: usize) {
        self.index = None;
        let known = self.lines.len();
        if line >= known {
            return;
        }
        let hi = (line + 1 + removed).min(known);
        self.lines[line] = None;
        self.lines
            .splice(line + 1..hi, std::iter::repeat_n(None, added));
    }

    /// The index of the document at `version`.
    pub fn index(
        &mut self,
        version: u64,
        buffer: &TextBuffer,
        syntax: &mut Highlighter,
    ) -> Rc<BracketIndex> {
        if let Some((v, index)) = &self.index
            && *v == version
        {
            return index.clone();
        }
        let language = syntax.language();
        let count = buffer.line_count();
        self.lines.resize(count, None);
        for line in 0..count {
            let state = if language == Language::PlainText {
                LineState::default()
            } else {
                syntax.state_at(buffer, line)
            };
            let fresh = !matches!(&self.lines[line], Some(f) if f.state == state);
            if fresh {
                self.lines[line] = Some(read_line(
                    language,
                    buffer.line(line),
                    state,
                    &mut self.scratch,
                ));
            }
        }
        let lines = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(line, facts)| Some((line, buffer.line_start(line), facts.as_ref()?)));
        let index = Rc::new(BracketIndex::build(lines));
        self.index = Some((version, index.clone()));
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_of(language: Language, text: &str) -> BracketIndex {
        let buffer = TextBuffer::new(text);
        let mut syntax = Highlighter::default();
        syntax.set_language(language);
        let mut cache = BracketCache::default();
        (*cache.index(1, &buffer, &mut syntax)).clone()
    }

    #[test]
    fn pairs_skip_strings_and_comments() {
        let text = "f(a, \"(\") { // }\n  x[1] /* ] */\n}";
        let index = index_of(Language::TypeScript, text);
        let shown: Vec<(usize, bool, Option<usize>)> = index
            .brackets
            .iter()
            .map(|b| (b.offset, b.open, b.pair))
            .collect();
        // ( ) { [ ] }: the string's "(", the comments' "}" and "]" are text.
        assert_eq!(
            shown.iter().map(|s| s.0).collect::<Vec<_>>(),
            vec![1, 8, 10, 20, 22, 32]
        );
        assert_eq!(index.match_at(1), Some((1, 8)), "after the caret");
        assert_eq!(index.match_at(11), Some((10, 32)), "before the caret");
        assert_eq!(
            index.match_at(9),
            Some((1, 8)),
            "the right one when only one pairs"
        );
        assert_eq!(index.match_at(5), None);
        assert_eq!(index.enclosing(5), Some((1, 8)), "inside the call");
        assert_eq!(index.enclosing(18), Some((10, 32)), "inside the block");
        assert_eq!(index.enclosing(21), Some((20, 22)));
        assert_eq!(index.enclosing(0), None);
        // Levels: the call's pair 0, the block 0, the index inside it 1.
        let levels: Vec<u32> = index.brackets.iter().map(|b| b.level).collect();
        assert_eq!(levels, vec![0, 0, 0, 1, 1, 0]);
    }

    #[test]
    fn mismatches_and_language_sets() {
        // "]" has no "[": unexpected; "(" stays open inside the braces.
        let index = index_of(Language::PlainText, "{ ( ] }");
        let b = &index.brackets;
        assert!(b[2].unexpected());
        assert_eq!(b[1].pair, None, "an unclosed parenthesis");
        assert_eq!(index.match_at(0), Some((0, 6)));
        // JSON pairs no parentheses; plain text pairs every kind, inside quotes too.
        let json = index_of(Language::Json, "{\"a(\": [1, (2)]}");
        assert_eq!(json.brackets.len(), 4);
        let plain = index_of(Language::PlainText, "\"(\"");
        assert_eq!(plain.brackets.len(), 1);
        assert!(!colorizes(Language::PlainText) && colorizes(Language::Json));
        // Markdown headings outside fences.
        let md = index_of(Language::Markdown, "# A\ntext\n```\n# no\n```\n## B");
        assert_eq!(md.headings, vec![(0, 1), (5, 2)]);
    }

    #[test]
    fn edits_reuse_unchanged_lines() {
        let mut buffer = TextBuffer::new("a {\n b\n}\n(c)");
        let mut syntax = Highlighter::default();
        syntax.set_language(Language::Rust);
        let mut cache = BracketCache::default();
        assert_eq!(cache.index(1, &buffer, &mut syntax).brackets.len(), 4);
        // Line 1 gains a bracket pair.
        buffer.replace(5..6, "[b]");
        syntax.edited(1, 0, 0);
        cache.edited(1, 0, 0);
        let index = cache.index(2, &buffer, &mut syntax);
        assert_eq!(index.brackets.len(), 6);
        assert_eq!(index.match_at(5), Some((5, 7)));
        // A block comment opened on line 0 hides the rest.
        buffer.replace(0..0, "/*");
        syntax.edited(0, 0, 0);
        cache.edited(0, 0, 0);
        assert_eq!(cache.index(3, &buffer, &mut syntax).brackets.len(), 0);
    }
}
