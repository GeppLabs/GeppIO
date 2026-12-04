//! Code folding: folding ranges per document version, each view's
//! collapsed regions, the lines they hide and the fold commands.
//!
//! - Ranges: indentation ranges (with the language's off-side
//!   rule and `#region` markers), plus language-aware ranges where the analysers have them
//!   cheaply: bracket pairs (TypeScript, JavaScript, JSON, CSS, Rust) and Markdown heading
//!   sections. JSON and CSS prefer their bracket ranges; the others keep the indentation
//!   range when both start on one line.
//! - A range `start..=end` (0-based lines) folds to its first line: `start + 1..=end` hide.
//! - [`Folds`] belongs to one view (folding is per editor). Its collapsed
//!   regions are kept as text offsets, so they move with edits like decorations, and are
//!   reconciled with the new ranges after a change ([`Commands::sync_folds`]).
//! - [`Hidden`] maps buffer lines to displayed rows.
use std::ops::Range;

use super::brackets::BracketIndex;
use super::buffer::TextBuffer;
use super::state::{Commands, Selection, TextEdit, map_offset};
use super::syntax::Language;

/// Folding ranges kept at most.
pub const MAX_REGIONS: usize = 5000;

/// A foldable range of lines: `start` stays visible, `start + 1..=end` hide when collapsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FoldRange {
    pub start: usize,
    pub end: usize,
}

/// The visible indentation of `line`, `None` when blank.
fn indent_level(line: &str, tab: usize) -> Option<usize> {
    let tab = tab.max(1);
    let mut indent = 0;
    for b in line.bytes() {
        match b {
            b' ' => indent += 1,
            b'\t' => indent = indent - indent % tab + tab,
            _ => return Some(indent),
        }
    }
    None
}

/// `rest` starts with `word` followed by a word boundary.
fn word_at_start(rest: &str, word: &str) -> bool {
    rest.strip_prefix(word).is_some_and(|after| {
        !after
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// A `#region` (true) or `#endregion` (false) marker line of `language`.
pub fn region_marker(language: Language, line: &str) -> Option<bool> {
    let text = line.trim_start();
    let (body, hash_optional, close) = match language {
        Language::TypeScript | Language::JavaScript => (text.strip_prefix("//")?, true, None),
        Language::Markdown | Language::Html => (text.strip_prefix("<!--")?, true, Some("-->")),
        Language::Css => (text.strip_prefix("/*")?, false, Some("*/")),
        Language::PowerShell => {
            let rest = text.strip_prefix('#')?;
            return if word_at_start(rest, "region") {
                Some(true)
            } else if word_at_start(rest, "endregion") {
                Some(false)
            } else {
                None
            };
        }
        _ => return None,
    };
    let body = body.trim_start();
    let body = match body.strip_prefix('#') {
        Some(rest) => rest,
        None if hash_optional => body,
        None => return None,
    };
    let start = if word_at_start(body, "region") {
        true
    } else if word_at_start(body, "endregion") {
        false
    } else {
        return None;
    };
    if let Some(close) = close
        && !body.contains(close)
    {
        return None;
    }
    Some(start)
}

/// Whether blank lines belong to the block above.
pub fn off_side(language: Language) -> bool {
    matches!(
        language,
        Language::PlainText | Language::Yaml | Language::Toml
    )
}

/// Indentation ranges, with region markers.
pub fn indent_ranges(
    buffer: &TextBuffer,
    tab: usize,
    off_side: bool,
    marker: impl Fn(&str) -> Option<bool>,
) -> Vec<FoldRange> {
    struct Previous {
        /// `-1` the sentinel, `-2` an end marker.
        indent: isize,
        end_above: usize,
        line: usize,
    }
    let count = buffer.line_count();
    let mut result = Vec::new();
    let mut previous = vec![Previous {
        indent: -1,
        end_above: count + 1,
        line: count + 1,
    }];
    // 1-based lines, bottom up.
    for line in (1..=count).rev() {
        let content = buffer.line(line - 1);
        let Some(indent) = indent_level(content, tab) else {
            if off_side && let Some(top) = previous.last_mut() {
                top.end_above = line;
            }
            continue;
        };
        let indent = indent as isize;
        match marker(content) {
            Some(true) => {
                let mut i = previous.len() - 1;
                while i > 0 && previous[i].indent != -2 {
                    i -= 1;
                }
                if i > 0 {
                    previous.truncate(i + 1);
                    let p = &mut previous[i];
                    result.push(FoldRange {
                        start: line - 1,
                        end: p.line - 1,
                    });
                    p.line = line;
                    p.indent = indent;
                    p.end_above = line;
                    continue;
                }
            }
            Some(false) => {
                previous.push(Previous {
                    indent: -2,
                    end_above: line,
                    line,
                });
                continue;
            }
            None => {}
        }
        if previous.last().is_some_and(|p| p.indent > indent) {
            while previous.len() > 1 && previous.last().is_some_and(|p| p.indent > indent) {
                previous.pop();
            }
            let end_above = previous.last().map_or(count + 1, |p| p.end_above);
            if end_above >= line + 2 {
                result.push(FoldRange {
                    start: line - 1,
                    end: end_above - 2,
                });
            }
        }
        match previous.last_mut() {
            Some(top) if top.indent == indent => top.end_above = line,
            _ => previous.push(Previous {
                indent,
                end_above: line,
                line,
            }),
        }
    }
    result.reverse();
    result
}

/// Bracket pair ranges: from the opening bracket's line to the line before the closing
/// one, when at least one line lies between (the JSON and CSS language services' rule).
pub fn bracket_ranges(index: &BracketIndex, buffer: &TextBuffer, openers: &[u8]) -> Vec<FoldRange> {
    let mut out: Vec<FoldRange> = index
        .pairs(openers)
        .filter_map(|(open, close)| {
            let (start, end) = (buffer.line_of(open), buffer.line_of(close));
            (end > start + 1).then(|| FoldRange {
                start,
                end: end - 1,
            })
        })
        .collect();
    out.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    out
}

/// Markdown heading sections: a heading to the line before the next heading of its level
/// or higher (one trailing blank line left out).
pub fn heading_ranges(headings: &[(usize, u8)], buffer: &TextBuffer) -> Vec<FoldRange> {
    let last = buffer.line_count().saturating_sub(1);
    headings
        .iter()
        .enumerate()
        .filter_map(|(i, &(line, level))| {
            let next = headings[i + 1..]
                .iter()
                .find(|&&(_, l)| l <= level)
                .map_or(last + 1, |&(l, _)| l);
            let mut end = next.saturating_sub(1);
            if end > line && buffer.line(end).trim().is_empty() {
                end -= 1;
            }
            (end > line).then_some(FoldRange { start: line, end })
        })
        .collect()
}

/// `preferred` and `other` as one properly nested list, at most one range per start line
/// (the preferred one), sorted by start.
pub fn merge(preferred: &[FoldRange], other: &[FoldRange]) -> Vec<FoldRange> {
    let mut all: Vec<(FoldRange, u8)> = preferred
        .iter()
        .map(|&r| (r, 0))
        .chain(other.iter().map(|&r| (r, 1)))
        .collect();
    all.sort_by_key(|&(r, rank)| (r.start, rank, std::cmp::Reverse(r.end)));
    let mut out: Vec<FoldRange> = Vec::with_capacity(all.len());
    let mut stack: Vec<FoldRange> = Vec::new();
    for (r, _) in all {
        if r.end <= r.start || out.last().is_some_and(|last| last.start == r.start) {
            continue;
        }
        while stack.last().is_some_and(|top| top.end < r.start) {
            stack.pop();
        }
        if stack.last().is_none_or(|top| top.end >= r.end) {
            out.push(r);
            stack.push(r);
            if out.len() == MAX_REGIONS {
                break;
            }
        }
    }
    out
}

/// The folding ranges of a document.
pub fn compute_ranges(
    language: Language,
    buffer: &TextBuffer,
    tab: usize,
    index: Option<&BracketIndex>,
) -> Vec<FoldRange> {
    let indent = indent_ranges(buffer, tab, off_side(language), |line| {
        region_marker(language, line)
    });
    let Some(index) = index else {
        return merge(&indent, &[]);
    };
    match language {
        Language::Json => merge(&bracket_ranges(index, buffer, b"{["), &indent),
        Language::Css => merge(&bracket_ranges(index, buffer, b"{"), &indent),
        Language::TypeScript | Language::JavaScript | Language::Rust => {
            merge(&indent, &bracket_ranges(index, buffer, b"{[("))
        }
        Language::Markdown => merge(&heading_ranges(&index.headings, buffer), &indent),
        _ => merge(&indent, &[]),
    }
}

/// Whether a language's folding ranges read the bracket index.
pub fn uses_brackets(language: Language) -> bool {
    matches!(
        language,
        Language::Json
            | Language::Css
            | Language::TypeScript
            | Language::JavaScript
            | Language::Rust
            | Language::Markdown
    )
}

/// The lines a view hides, as sorted, disjoint `first..=last` runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hidden {
    runs: Vec<(usize, usize)>,
}

impl Hidden {
    /// From collapsed `(start, end)` regions: `start + 1..=end` hide.
    pub fn from_regions(regions: &[(usize, usize)]) -> Self {
        let mut runs: Vec<(usize, usize)> = regions
            .iter()
            .filter(|(s, e)| e > s)
            .map(|&(s, e)| (s + 1, e))
            .collect();
        runs.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
        for (a, b) in runs {
            match merged.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        Self { runs: merged }
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// The run hiding `line`, if any.
    pub fn run(&self, line: usize) -> Option<(usize, usize)> {
        let i = self.runs.partition_point(|r| r.0 <= line);
        let r = *self.runs.get(i.checked_sub(1)?)?;
        (line <= r.1).then_some(r)
    }

    pub fn is_hidden(&self, line: usize) -> bool {
        self.run(line).is_some()
    }

    /// The displayed row of `line` (a hidden line shows as its fold's first line).
    pub fn row(&self, line: usize) -> usize {
        let mut hidden = 0;
        for &(a, b) in &self.runs {
            if a > line {
                break;
            }
            if line <= b {
                return a - 1 - hidden;
            }
            hidden += b - a + 1;
        }
        line - hidden
    }

    /// The line shown at displayed row `row`.
    pub fn line(&self, row: usize) -> usize {
        let mut line = row;
        for &(a, b) in &self.runs {
            if a > line {
                break;
            }
            line += b - a + 1;
        }
        line
    }

    /// Displayed rows of a text of `lines` lines.
    pub fn rows(&self, lines: usize) -> usize {
        let hidden: usize = self
            .runs
            .iter()
            .filter(|r| r.0 < lines)
            .map(|&(a, b)| b.min(lines - 1) + 1 - a)
            .sum();
        lines - hidden
    }

    /// The first visible line at or after `line`.
    pub fn visible_at_or_after(&self, line: usize) -> usize {
        self.run(line).map_or(line, |r| r.1 + 1)
    }
}

/// One folding region with its state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub start: usize,
    pub end: usize,
    pub collapsed: bool,
}

impl Region {
    fn contains(&self, line: usize) -> bool {
        self.start <= line && line <= self.end
    }
}

/// The innermost region containing `line`.
fn region_at(regions: &[Region], line: usize) -> Option<usize> {
    let to = regions.partition_point(|r| r.start <= line);
    (0..to).rev().find(|&i| regions[i].end >= line)
}

/// Every region containing `line`, innermost first (`getAllRegionsAtLine`).
fn regions_at(regions: &[Region], line: usize) -> Vec<usize> {
    let to = regions.partition_point(|r| r.start <= line);
    (0..to)
        .rev()
        .filter(|&i| regions[i].contains(line))
        .collect()
}

/// The regions nested inside region `i`.
fn regions_inside(regions: &[Region], i: usize) -> impl Iterator<Item = usize> + '_ {
    let end = regions[i].end;
    (i + 1..regions.len()).take_while(move |&k| regions[k].start < end)
}

/// One view's collapsed regions, as offsets that move with edits: the end of the region's
/// first line and the end of its last line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folds {
    regions: Vec<(usize, usize)>,
    /// The document version the regions were last reconciled with.
    synced: u64,
}

impl Folds {
    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// The collapsed regions as `(start, end)` lines, sorted.
    pub fn lines(&self, buffer: &TextBuffer) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = self
            .regions
            .iter()
            .map(|&(a, b)| (buffer.line_of(a), buffer.line_of(b)))
            .filter(|(s, e)| e > s)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The hidden lines.
    pub fn hidden(&self, buffer: &TextBuffer) -> Hidden {
        if self.regions.is_empty() {
            return Hidden::default();
        }
        Hidden::from_regions(&self.lines(buffer))
    }

    /// Collapses exactly `lines` (`(start, end)` pairs).
    pub fn set_lines(&mut self, lines: &[(usize, usize)], buffer: &TextBuffer) {
        let last = buffer.line_count().saturating_sub(1);
        self.regions = lines
            .iter()
            .filter(|(s, e)| e > s && *e <= last)
            .map(|&(s, e)| (buffer.line_end(s), buffer.line_end(e)))
            .collect();
    }

    /// Follows a change (`edits` in descending order, read in the text before it).
    pub fn follow(&mut self, edits: &[TextEdit]) {
        if self.regions.is_empty() {
            return;
        }
        let map = |offset: usize, left: bool| {
            map_offset(
                edits
                    .iter()
                    .rev()
                    .map(|e| (e.range.start, e.range.end, e.text.len())),
                offset,
                left,
            )
        };
        for r in &mut self.regions {
            *r = (map(r.0, false), map(r.1, true).max(map(r.0, false)));
        }
    }

    pub(crate) fn synced(&self) -> u64 {
        self.synced
    }
    pub(crate) fn mark_synced(&mut self, version: u64) {
        self.synced = version;
    }
}

/// `ranges` with the collapsed state of `collapsed` (`(start, end)` lines): a collapsed
/// region marks the range starting on its line (unless its size changed while a selection
/// starts inside it), and one no range starts on stays as a recovered region.
pub fn regions(
    ranges: &[FoldRange],
    collapsed: &[(usize, usize)],
    selection_starts: &[usize],
) -> Vec<Region> {
    let starts_inside = |a: usize, b: usize| selection_starts.iter().any(|&l| a <= l && l <= b);
    let mut all: Vec<Region> = ranges
        .iter()
        .map(|r| Region {
            start: r.start,
            end: r.end,
            collapsed: false,
        })
        .collect();
    let mut recovered = Vec::new();
    for &(s, e) in collapsed {
        let at = all.partition_point(|r| r.start < s);
        match all.get_mut(at) {
            Some(r) if r.start == s => {
                r.collapsed = r.end == e || !starts_inside(s + 1, r.end + 1);
            }
            _ if !starts_inside(s + 1, e) => recovered.push(FoldRange { start: s, end: e }),
            _ => {}
        }
    }
    if recovered.is_empty() {
        return all;
    }
    // Recovered regions first, so they win a shared start line.
    let ranges: Vec<FoldRange> = all
        .iter()
        .map(|r| FoldRange {
            start: r.start,
            end: r.end,
        })
        .collect();
    let merged = merge(&recovered, &ranges);
    merged
        .into_iter()
        .map(|r| Region {
            start: r.start,
            end: r.end,
            collapsed: recovered.contains(&r)
                || all
                    .iter()
                    .any(|a| a.start == r.start && a.end == r.end && a.collapsed),
        })
        .collect()
}

/// What a fold command does to the regions at the selections' start lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldAction {
    /// Ctrl+Shift+[: the innermost expanded region (`setCollapseStateUp`).
    Fold,
    /// Ctrl+Shift+]: the innermost region, if collapsed (`setCollapseStateLevelsDown`, 1).
    Unfold,
    /// Ctrl+K Ctrl+L: the innermost region.
    Toggle,
    /// Ctrl+K Ctrl+[ and Ctrl+K Ctrl+]: the innermost region and every region inside it.
    FoldRecursively,
    UnfoldRecursively,
    /// Ctrl+K Ctrl+0 and Ctrl+K Ctrl+J: every region.
    FoldAll,
    UnfoldAll,
}

/// Applies `action` at `lines` to `regions`; returns whether any state changed.
pub fn apply(regions: &mut [Region], action: FoldAction, lines: &[usize]) -> bool {
    let mut toggle: Vec<usize> = Vec::new();
    match action {
        FoldAction::FoldAll | FoldAction::UnfoldAll => {
            let collapse = action == FoldAction::FoldAll;
            toggle.extend((0..regions.len()).filter(|&i| regions[i].collapsed != collapse));
        }
        _ => {
            for &line in lines {
                match action {
                    FoldAction::Fold => {
                        if let Some(&i) = regions_at(regions, line)
                            .iter()
                            .find(|&&i| !regions[i].collapsed)
                        {
                            toggle.push(i);
                        }
                    }
                    FoldAction::Unfold => {
                        if let Some(i) = region_at(regions, line).filter(|&i| regions[i].collapsed)
                        {
                            toggle.push(i);
                        }
                    }
                    FoldAction::Toggle => toggle.extend(region_at(regions, line)),
                    FoldAction::FoldRecursively | FoldAction::UnfoldRecursively => {
                        let collapse = action == FoldAction::FoldRecursively;
                        if let Some(i) = region_at(regions, line) {
                            if regions[i].collapsed != collapse {
                                toggle.push(i);
                            }
                            toggle.extend(
                                regions_inside(regions, i)
                                    .filter(|&k| regions[k].collapsed != collapse),
                            );
                        }
                    }
                    FoldAction::FoldAll | FoldAction::UnfoldAll => {}
                }
            }
        }
    }
    toggle.sort_unstable();
    toggle.dedup();
    for &i in &toggle {
        regions[i].collapsed = !regions[i].collapsed;
    }
    !toggle.is_empty()
}

/// The collapsed regions of `regions` as `(start, end)` lines.
pub fn collapsed(regions: &[Region]) -> Vec<(usize, usize)> {
    regions
        .iter()
        .filter(|r| r.collapsed)
        .map(|r| (r.start, r.end))
        .collect()
}

impl Commands<'_> {
    /// The view's regions now: the document's ranges with this view's collapsed state.
    pub fn fold_regions(&mut self) -> Vec<Region> {
        self.sync_folds();
        let ranges = self.doc.fold_ranges();
        let collapsed = self.cur.folds.lines(&self.doc.buffer);
        regions(&ranges[..], &collapsed, &[])
    }

    /// Reconciles the collapsed regions with the ranges of a changed document: a region
    /// whose range survived keeps its state, a selection that starts inside a changed region
    /// opens it, and a region no range matches stays as long as it is collapsed.
    pub fn sync_folds(&mut self) {
        let version = self.doc.version();
        if self.cur.folds.synced() == version {
            return;
        }
        self.cur.folds.mark_synced(version);
        if self.cur.folds.is_empty() {
            return;
        }
        let ranges = self.doc.fold_ranges();
        let b = &self.doc.buffer;
        let collapsed = self.cur.folds.lines(b);
        let starts: Vec<usize> = self
            .cur
            .all()
            .iter()
            .map(|s| b.line_of(s.start()))
            .collect();
        let next = regions(&ranges[..], &collapsed, &starts);
        let lines = self::collapsed(&next);
        self.cur.folds.set_lines(&lines, &self.doc.buffer);
        self.cur.folds.mark_synced(version);
    }

    /// Stores `regions`' collapsed state and moves selection ends out of hidden lines to
    /// the end of their fold's first line.
    fn store_folds(&mut self, regions: &[Region]) {
        let lines = collapsed(regions);
        self.cur.folds.set_lines(&lines, &self.doc.buffer);
        self.cur.folds.mark_synced(self.doc.version());
        let b = &self.doc.buffer;
        let hidden = self.cur.folds.hidden(b);
        if hidden.is_empty() {
            return;
        }
        let out = |offset: usize| match hidden.run(b.line_of(offset)) {
            Some((first, _)) => b.line_end(first - 1),
            None => offset,
        };
        let sels: Vec<Selection> = self
            .cur
            .all()
            .iter()
            .map(|s| Selection::new(out(s.anchor), out(s.head)))
            .collect();
        if sels.as_slice() != self.cur.all() {
            self.cur.set(sels, &self.doc.buffer);
        }
    }

    /// Runs a fold command at the selections' start lines.
    pub fn fold_action(&mut self, action: FoldAction) -> bool {
        let mut regions = self.fold_regions();
        let b = &self.doc.buffer;
        let lines: Vec<usize> = self
            .cur
            .all()
            .iter()
            .map(|s| b.line_of(s.start()))
            .collect();
        if !apply(&mut regions, action, &lines) {
            return false;
        }
        self.store_folds(&regions);
        true
    }

    /// A gutter chevron: toggles the region starting on `line`.
    pub fn toggle_fold_at(&mut self, line: usize) -> bool {
        let mut regions = self.fold_regions();
        let Some(i) = regions.iter().position(|r| r.start == line) else {
            return false;
        };
        regions[i].collapsed = !regions[i].collapsed;
        self.store_folds(&regions);
        true
    }

    /// Whether a region starts on `line`, and whether it is collapsed.
    pub fn fold_at(&mut self, line: usize) -> Option<bool> {
        self.fold_regions()
            .iter()
            .find(|r| r.start == line)
            .map(|r| r.collapsed)
    }

    /// Opens the collapsed regions hiding a selection's anchor.
    pub fn reveal_folds(&mut self) -> bool {
        if self.cur.folds.is_empty() {
            return false;
        }
        let b = &self.doc.buffer;
        let hidden = self.cur.folds.hidden(b);
        let anchors: Vec<usize> = self
            .cur
            .all()
            .iter()
            .map(|s| b.line_of(s.anchor))
            .filter(|&l| hidden.is_hidden(l))
            .collect();
        if anchors.is_empty() {
            return false;
        }
        let kept: Vec<(usize, usize)> = self
            .cur
            .folds
            .lines(b)
            .into_iter()
            .filter(|&(s, e)| !anchors.iter().any(|&l| s < l && l <= e))
            .collect();
        self.cur.folds.set_lines(&kept, &self.doc.buffer);
        true
    }
}

/// `range` (offsets) moved through `edits` (descending, read before the change).
pub fn map_range(range: Range<usize>, edits: &[TextEdit]) -> Range<usize> {
    let map = |offset: usize, left: bool| {
        map_offset(
            edits
                .iter()
                .rev()
                .map(|e| (e.range.start, e.range.end, e.text.len())),
            offset,
            left,
        )
    };
    let start = map(range.start, false);
    start..map(range.end, true).max(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(start: usize, end: usize) -> FoldRange {
        FoldRange { start, end }
    }

    #[test]
    fn indentation_ranges_follow_indent_levels() {
        let text = "a\n  b\n  c\nd\n\n  e\n";
        let b = TextBuffer::new(text);
        // Not off-side: "d" folds everything below it, trailing blank lines included.
        assert_eq!(
            indent_ranges(&b, 4, false, |_| None),
            vec![r(0, 2), r(3, 6)]
        );
        // Off-side (plain text): blank lines belong to the block above.
        let b = TextBuffer::new("a\n  b\n\nc\n  d\n\n");
        assert_eq!(indent_ranges(&b, 4, true, |_| None), vec![r(0, 1), r(3, 4)]);
        assert_eq!(
            indent_ranges(&b, 4, false, |_| None),
            vec![r(0, 2), r(3, 6)]
        );
        // Nested blocks and a function with its closing brace outside.
        let b = TextBuffer::new("function f() {\n  if (x) {\n    y()\n  }\n}\n");
        assert_eq!(
            indent_ranges(&b, 4, false, |_| None),
            vec![r(0, 3), r(1, 2)]
        );
        // Region markers include their end line.
        let b = TextBuffer::new("// #region A\nx\ny\n// #endregion\nz");
        let ts = |l: &str| region_marker(Language::TypeScript, l);
        assert_eq!(indent_ranges(&b, 4, false, ts), vec![r(0, 3)]);
        assert_eq!(
            region_marker(Language::Markdown, "<!-- #region x -->"),
            Some(true)
        );
        assert_eq!(region_marker(Language::Markdown, "<!-- #region"), None);
        assert_eq!(
            region_marker(Language::Css, "/* #endregion */"),
            Some(false)
        );
        assert_eq!(region_marker(Language::Css, "/* region */"), None);
        assert_eq!(
            region_marker(Language::PowerShell, "  #region a"),
            Some(true)
        );
        assert_eq!(region_marker(Language::TypeScript, "// regional"), None);
    }

    #[test]
    fn bracket_and_heading_ranges_merge_with_indentation() {
        use super::super::brackets::BracketCache;
        use super::super::syntax::Highlighter;
        let index_of = |language: Language, text: &str| {
            let buffer = TextBuffer::new(text);
            let mut syntax = Highlighter::default();
            syntax.set_language(language);
            let mut cache = BracketCache::default();
            let index = (*cache.index(1, &buffer, &mut syntax)).clone();
            (buffer, index)
        };
        // JSON: objects and arrays to the line before their closing bracket.
        let (b, index) = index_of(Language::Json, "{\n\"a\": [\n1,\n2\n],\n\"b\": 1\n}");
        assert_eq!(bracket_ranges(&index, &b, b"{["), vec![r(0, 5), r(1, 3)]);
        assert_eq!(
            compute_ranges(Language::Json, &b, 4, Some(&index)),
            vec![r(0, 5), r(1, 3)],
            "unindented JSON still folds by brackets"
        );
        // TypeScript keeps the indentation range and fills gaps with brackets.
        let (b, index) = index_of(Language::TypeScript, "f(\na,\nb\n)\nif (x) {\n  y\n}");
        assert_eq!(
            compute_ranges(Language::TypeScript, &b, 4, Some(&index)),
            vec![r(0, 2), r(4, 5)]
        );
        // Markdown sections end before the next heading of their level, minus a blank line.
        let (b, index) = index_of(Language::Markdown, "# A\ntext\n## B\nmore\n\n# C\nend");
        assert_eq!(
            heading_ranges(&index.headings, &b),
            vec![r(0, 3), r(2, 3), r(5, 6)]
        );
        // Crossing ranges are dropped; one range per start line.
        assert_eq!(
            merge(&[r(0, 4), r(2, 6)], &[r(0, 2), r(3, 4)]),
            vec![r(0, 4), r(3, 4)]
        );
    }

    #[test]
    fn hidden_rows_map_both_ways() {
        let hidden = Hidden::from_regions(&[(1, 3), (2, 3), (6, 8)]);
        assert_eq!(hidden.runs, vec![(2, 3), (7, 8)]);
        assert!(hidden.is_hidden(3) && !hidden.is_hidden(4) && !hidden.is_hidden(1));
        let rows: Vec<usize> = (0..10).map(|l| hidden.row(l)).collect();
        assert_eq!(rows, vec![0, 1, 1, 1, 2, 3, 4, 4, 4, 5]);
        let lines: Vec<usize> = (0..6).map(|row| hidden.line(row)).collect();
        assert_eq!(lines, vec![0, 1, 4, 5, 6, 9]);
        assert_eq!(hidden.rows(10), 6);
        assert_eq!(hidden.rows(8), 5, "a run cut by the text end");
        assert_eq!(hidden.visible_at_or_after(2), 4);
    }

    #[test]
    fn fold_actions_follow_fold_levels() {
        let ranges = [r(0, 9), r(1, 4), r(2, 3), r(6, 8)];
        let mut regions = super::regions(&ranges, &[], &[]);
        // Fold at line 3: the innermost region (2..3); again: its parent.
        assert!(apply(&mut regions, FoldAction::Fold, &[3]));
        assert_eq!(collapsed(&regions), vec![(2, 3)]);
        assert!(apply(&mut regions, FoldAction::Fold, &[3]));
        assert_eq!(collapsed(&regions), vec![(1, 4), (2, 3)]);
        // Unfold at line 3 opens the innermost region only when it is collapsed.
        assert!(apply(&mut regions, FoldAction::Unfold, &[3]));
        assert_eq!(collapsed(&regions), vec![(1, 4)]);
        assert!(
            !apply(&mut regions, FoldAction::Unfold, &[5]),
            "region 0..9 is open"
        );
        assert!(apply(&mut regions, FoldAction::FoldAll, &[]));
        assert_eq!(collapsed(&regions).len(), 4);
        assert!(apply(&mut regions, FoldAction::UnfoldRecursively, &[1]));
        assert_eq!(collapsed(&regions), vec![(0, 9), (6, 8)]);
        assert!(apply(&mut regions, FoldAction::Toggle, &[7]));
        assert_eq!(collapsed(&regions), vec![(0, 9)]);
        assert!(apply(&mut regions, FoldAction::UnfoldAll, &[]));
        assert!(collapsed(&regions).is_empty());
        // A collapsed region no range matches stays (recovered); a selection inside a
        // region whose size changed opens it.
        let regions = super::regions(&[r(0, 5)], &[(2, 4), (0, 3)], &[]);
        assert_eq!(collapsed(&regions), vec![(0, 5), (2, 4)]);
        let regions = super::regions(&[r(0, 5)], &[(0, 3)], &[2]);
        assert!(collapsed(&regions).is_empty());
    }
}
