//! Line commands: delete, move and copy lines, insert a line above or
//! below, expand the selection by lines, indent and outdent lines, and toggle line and block
//! comments. Each is one change and one undo step over every selection.
use super::commands::{Op, Pos, keep, leading_whitespace};
use super::history::EditKind;
use super::state::{Commands, EditorChange, Selection};
use super::words;

impl Commands<'_> {
    /// The line blocks `(first, last)` the selections cover, ascending and merged when they
    /// touch; a selection ending at a line start leaves that line out.
    fn line_blocks(&self) -> Vec<(usize, usize)> {
        let b = &self.doc.buffer;
        let mut blocks: Vec<(usize, usize)> = self
            .cur
            .all()
            .iter()
            .map(|sel| {
                let first = b.line_of(sel.start());
                let mut last = b.line_of(sel.end());
                if last > first && sel.end() == b.line_start(last) {
                    last -= 1;
                }
                (first, last)
            })
            .collect();
        blocks.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(blocks.len());
        for (first, last) in blocks {
            match merged.last_mut() {
                Some(prev) if first <= prev.1 + 1 => prev.1 = prev.1.max(last),
                _ => merged.push((first, last)),
            }
        }
        merged
    }

    /// The block holding `offset`, by index.
    fn block_of(blocks: &[(usize, usize)], line: usize) -> Option<usize> {
        let i = blocks.partition_point(|b| b.1 < line);
        (i < blocks.len() && blocks[i].0 <= line).then_some(i)
    }

    /// Ctrl+Shift+K: deletes the selected lines; each caret goes to the line that takes
    /// their place, at its column.
    pub fn delete_lines(&mut self) -> Option<EditorChange> {
        let b = &self.doc.buffer;
        let blocks = self.line_blocks();
        let count = b.line_count();
        let mut ops = Vec::with_capacity(blocks.len());
        for &(first, last) in &blocks {
            let range = if last + 1 < count {
                b.line_start(first)..b.line_start(last + 1)
            } else if first > 0 {
                b.line_end(first - 1)..b.len()
            } else {
                0..b.len()
            };
            ops.push(Op::new(range, ""));
        }
        let after = self
            .cur
            .all()
            .iter()
            .map(|sel| {
                let p = b.point(sel.head);
                let i = Self::block_of(&blocks, p.line).unwrap_or(0);
                let (first, last) = blocks[i];
                let caret = if last + 1 < count {
                    Pos::End(i, p.column.min(b.line_len(last + 1)))
                } else if first > 0 {
                    Pos::Old(
                        b.line_start(first - 1) + p.column.min(b.line_len(first - 1)),
                        true,
                    )
                } else {
                    Pos::End(i, 0)
                };
                (caret, caret)
            })
            .collect();
        self.apply_ops(ops, after, EditKind::Other)
    }

    /// Alt+Up/Down: moves the selected lines past the line above or below.
    pub fn move_lines(&mut self, down: bool) -> Option<EditorChange> {
        let b = &self.doc.buffer;
        let count = b.line_count();
        let blocks: Vec<(usize, usize)> = self
            .line_blocks()
            .into_iter()
            .filter(|&(first, last)| if down { last + 1 < count } else { first > 0 })
            .collect();
        if blocks.is_empty() {
            return None;
        }
        let mut ops = Vec::with_capacity(blocks.len());
        for &(first, last) in &blocks {
            let block = &b.text()[b.line_start(first)..b.line_end(last)];
            if down {
                let next = b.line(last + 1);
                ops.push(Op::new(
                    b.line_start(first)..b.line_end(last + 1),
                    format!("{next}\n{block}"),
                ));
            } else {
                let previous = b.line(first - 1);
                ops.push(Op::new(
                    b.line_start(first - 1)..b.line_end(last),
                    format!("{block}\n{previous}"),
                ));
            }
        }
        let pos = |offset: usize, left: bool| {
            let line = b.line_of(offset);
            match Self::block_of(&blocks, line) {
                Some(i) => {
                    let (first, last) = blocks[i];
                    let rel = offset - b.line_start(first);
                    let shift = if down { b.line_len(last + 1) + 1 } else { 0 };
                    Pos::New(i, shift + rel)
                }
                None => {
                    // A selection end at the start of the line after its block.
                    let i = blocks.partition_point(|blk| blk.1 + 1 < line);
                    if down
                        && i < blocks.len()
                        && blocks[i].1 + 1 == line
                        && offset == b.line_start(line)
                    {
                        Pos::End(i, 1)
                    } else {
                        Pos::Old(offset, left)
                    }
                }
            }
        };
        let after = self
            .cur
            .all()
            .iter()
            .map(|s| (pos(s.anchor, !s.reversed()), pos(s.head, s.reversed())))
            .collect();
        self.apply_ops(ops, after, EditKind::Other)
    }

    /// Shift+Alt+Up/Down: duplicates the selected lines; the selections go to the lower copy
    /// (down) or stay on the upper one (up).
    pub fn copy_lines(&mut self, down: bool) -> Option<EditorChange> {
        let b = &self.doc.buffer;
        let blocks = self.line_blocks();
        let mut ops = Vec::with_capacity(blocks.len());
        for &(first, last) in &blocks {
            let block = &b.text()[b.line_start(first)..b.line_end(last)];
            if down {
                let at = b.line_end(last);
                ops.push(Op::new(at..at, format!("\n{block}")));
            } else {
                let at = b.line_start(first);
                ops.push(Op::new(at..at, format!("{block}\n")));
            }
        }
        let pos = |offset: usize, left: bool| {
            let line = b.line_of(offset);
            match Self::block_of(&blocks, line) {
                Some(i) => {
                    let rel = offset - b.line_start(blocks[i].0);
                    Pos::New(i, rel + usize::from(down))
                }
                None if offset == b.line_start(line) && line > 0 => {
                    match Self::block_of(&blocks, line - 1) {
                        Some(i) if down => Pos::End(i, 1),
                        Some(i) => Pos::End(i, 0),
                        None => Pos::Old(offset, left),
                    }
                }
                None => Pos::Old(offset, left),
            }
        };
        let after = self
            .cur
            .all()
            .iter()
            .map(|s| (pos(s.anchor, !s.reversed()), pos(s.head, s.reversed())))
            .collect();
        self.apply_ops(ops, after, EditKind::Other)
    }

    /// Ctrl+Enter / Ctrl+Shift+Enter: a new line below (or above) each caret's line with its
    /// indentation; the caret goes to it.
    pub fn insert_line(&mut self, below: bool) -> Option<EditorChange> {
        let b = &self.doc.buffer;
        let mut lines: Vec<(usize, usize)> = self
            .cur
            .all()
            .iter()
            .enumerate()
            .map(|(i, s)| (b.line_of(s.head), i))
            .collect();
        lines.sort_unstable();
        let mut ops: Vec<Op> = Vec::new();
        let mut op_of = vec![0usize; self.cur.len()];
        let mut indent_of = vec![0usize; self.cur.len()];
        let mut previous = None;
        for &(line, i) in &lines {
            let text = b.line(line);
            let indent = &text[..leading_whitespace(text)];
            indent_of[i] = indent.len();
            if previous != Some(line) {
                let (at, new) = if below {
                    (b.line_end(line), format!("\n{indent}"))
                } else {
                    (b.line_start(line), format!("{indent}\n"))
                };
                ops.push(Op::new(at..at, new));
                previous = Some(line);
            }
            op_of[i] = ops.len() - 1;
        }
        let after = (0..self.cur.len())
            .map(|i| {
                let caret = if below {
                    Pos::End(op_of[i], 0)
                } else {
                    Pos::New(op_of[i], indent_of[i])
                };
                (caret, caret)
            })
            .collect();
        self.apply_ops(ops, after, EditKind::Other)
    }

    /// Ctrl+L: selects each selection's lines with their line break; again, the next line too.
    pub fn expand_line_selection(&mut self) -> bool {
        let b = &self.doc.buffer;
        let sels = self
            .cur
            .all()
            .iter()
            .map(|sel| {
                let first = b.line_of(sel.start());
                let last = b.line_of(sel.end());
                let end = if last + 1 < b.line_count() {
                    b.line_start(last + 1)
                } else {
                    b.len()
                };
                Selection::new(b.line_start(first), end)
            })
            .collect();
        self.set_selections(sels)
    }

    /// Ctrl+]: indents every selected line by one stop.
    pub fn indent_lines(&mut self) -> Option<EditorChange> {
        self.shift_lines(false)
    }

    /// Ctrl+[: outdents every selected line by one stop.
    pub fn outdent_lines(&mut self) -> Option<EditorChange> {
        self.shift_lines(true)
    }

    /// Ctrl+/: comments the selected lines with the language's line comment at their
    /// smallest indentation, or uncomments them when every non-blank one is commented.
    /// Languages with block comments only wrap each selection (or caret line) instead.
    pub fn toggle_line_comment(&mut self) -> Option<EditorChange> {
        let language = self.doc.language();
        let Some(token) = language.line_comment() else {
            if language.block_comment().is_some() {
                return self.block_comment(true);
            }
            return None;
        };
        let b = &self.doc.buffer;
        let tab = self.doc.indent.size;
        let mut lines: Vec<usize> = self
            .line_blocks()
            .into_iter()
            .flat_map(|(first, last)| first..=last)
            .collect();
        lines.dedup();
        let content: Vec<usize> = lines
            .iter()
            .copied()
            .filter(|&l| !b.line(l).trim().is_empty())
            .collect();
        let targets = if content.is_empty() { &lines } else { &content };
        let commented = !content.is_empty()
            && content
                .iter()
                .all(|&l| b.line(l).trim_start().starts_with(token));
        let mut ops = Vec::with_capacity(targets.len());
        if commented {
            for &l in targets {
                let text = b.line(l);
                let at = leading_whitespace(text);
                let mut end = at + token.len();
                if text[end..].starts_with(' ') {
                    end += 1;
                }
                let start = b.line_start(l);
                ops.push(Op::new(start + at..start + end, ""));
            }
        } else {
            let column = targets
                .iter()
                .map(|&l| {
                    let text = b.line(l);
                    words::visible_column(text, leading_whitespace(text), tab)
                })
                .min()
                .unwrap_or(0);
            for &l in targets {
                let text = b.line(l);
                let at = b.line_start(l)
                    + words::column_for_visible(text, column, tab).min(leading_whitespace(text));
                ops.push(Op::new(at..at, format!("{token} ")));
            }
        }
        let after = self.cur.all().iter().map(|&s| keep(s)).collect();
        self.apply_ops(ops, after, EditKind::Other)
    }

    /// Shift+Alt+A: wraps each selection in the language's block comment, or unwraps it when
    /// it is (or sits right inside) one; a caret gets an empty comment around it.
    pub fn toggle_block_comment(&mut self) -> Option<EditorChange> {
        self.block_comment(false)
    }

    /// The block comment toggle; `lines` turns carets into their line's content (Ctrl+/ in a
    /// language without line comments).
    fn block_comment(&mut self, lines: bool) -> Option<EditorChange> {
        let (open, close) = self.doc.language().block_comment()?;
        let b = &self.doc.buffer;
        let text = b.text();
        let mut ops: Vec<Op> = Vec::new();
        let mut after = vec![(Pos::Old(0, true), Pos::Old(0, true)); self.cur.len()];
        for i in self.cur.sorted() {
            let sel = self.cur.all()[i];
            let mut range = sel.range();
            if lines && sel.is_empty() {
                let line = b.line_of(sel.head);
                let content = b.line(line);
                let start = b.line_start(line) + leading_whitespace(content);
                range = start..b.line_start(line) + content.trim_end().len();
            }
            // A caret wrapped through Ctrl+/ stays a caret.
            let caret = lines && sel.is_empty();
            let inner = &text[range.clone()];
            let trimmed = inner.trim();
            if trimmed.len() >= open.len() + close.len()
                && trimmed.starts_with(open)
                && trimmed.ends_with(close)
            {
                // The selection holds a whole comment: keep its contents.
                let lead = inner.len() - inner.trim_start().len();
                let start = range.start + lead;
                let end = start + trimmed.len();
                let mut body = &text[start + open.len()..end - close.len()];
                body = body.strip_prefix(' ').unwrap_or(body);
                body = body.strip_suffix(' ').unwrap_or(body);
                ops.push(Op::new(start..end, body));
                let n = ops.len() - 1;
                after[i] = if caret {
                    keep(sel)
                } else {
                    (Pos::New(n, 0), Pos::New(n, body.len()))
                };
                continue;
            }
            let before = &text[..range.start];
            let following = &text[range.end..];
            let open_at = before
                .strip_suffix(' ')
                .unwrap_or(before)
                .strip_suffix(open)
                .map(|rest| rest.len());
            let close_end = following
                .strip_prefix(' ')
                .unwrap_or(following)
                .strip_prefix(close)
                .map(|rest| text.len() - rest.len());
            if let (Some(a), Some(z)) = (open_at, close_end) {
                // The selection sits right inside a comment: remove its delimiters.
                ops.push(Op::new(a..range.start, ""));
                ops.push(Op::new(range.end..z, ""));
                let n = ops.len();
                after[i] = if sel.is_empty() {
                    (Pos::End(n - 2, 0), Pos::End(n - 2, 0))
                } else {
                    (Pos::End(n - 2, 0), Pos::New(n - 1, 0))
                };
                continue;
            }
            if range.is_empty() {
                ops.push(Op::new(range.clone(), format!("{open}  {close}")));
                let n = ops.len() - 1;
                after[i] = (Pos::New(n, open.len() + 1), Pos::New(n, open.len() + 1));
            } else {
                ops.push(Op::new(range.start..range.start, format!("{open} ")));
                ops.push(Op::new(range.end..range.end, format!(" {close}")));
                let n = ops.len();
                let (a, z) = (Pos::End(n - 2, 0), Pos::New(n - 1, 0));
                after[i] = if caret {
                    keep(sel)
                } else if !sel.reversed() {
                    (a, z)
                } else {
                    (z, a)
                };
            }
        }
        self.apply_ops(ops, after, EditKind::Other)
    }
}
