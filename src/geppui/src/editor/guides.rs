//! Indentation guides: how many guides each line shows and which run of one level
//! is active around the caret.
use super::buffer::TextBuffer;

/// Visible indentation, `None` for a blank line.
fn indent_of(line: &str, tab: usize) -> Option<usize> {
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

/// The guides of a blank line between content lines indented `above` and `below`
/// (`_getIndentLevelForWhitespaceLine`).
fn blank_level(off_side: bool, above: Option<usize>, below: Option<usize>, size: usize) -> usize {
    let (Some(above), Some(below)) = (above, below) else {
        return 0;
    };
    if above < below {
        1 + above / size
    } else if above == below || off_side {
        below.div_ceil(size)
    } else {
        1 + below / size
    }
}

/// The guide level of every line in `first..=last` (`getLinesIndentGuides`): a content line
/// shows its indentation in steps of `size`, a blank line takes its level from the content
/// lines around it (found once for the whole window).
pub fn line_levels(
    b: &TextBuffer,
    tab: usize,
    size: usize,
    off_side: bool,
    first: usize,
    last: usize,
) -> Vec<usize> {
    let size = size.max(1);
    let count = b.line_count();
    if count == 0 || first >= count {
        return Vec::new();
    }
    let last = last.min(count - 1);
    let indents: Vec<Option<usize>> = (first..=last).map(|l| indent_of(b.line(l), tab)).collect();
    // The nearest content line above the window, then each blank run's next content line.
    let mut above = (0..first).rev().find_map(|l| indent_of(b.line(l), tab));
    let mut below: Option<(usize, Option<usize>)> = None;
    let mut out = Vec::with_capacity(indents.len());
    for (i, indent) in indents.iter().enumerate() {
        if let Some(indent) = *indent {
            above = Some(indent);
            out.push(indent.div_ceil(size));
            continue;
        }
        if below.is_none_or(|(at, _)| at <= i) {
            below = Some(match indents[i + 1..].iter().position(Option::is_some) {
                Some(k) => (i + 1 + k, indents[i + 1 + k]),
                None => (
                    indents.len(),
                    (last + 1..count).find_map(|l| indent_of(b.line(l), tab)),
                ),
            });
        }
        out.push(blank_level(
            off_side,
            above,
            below.and_then(|(_, b)| b),
            size,
        ));
    }
    out
}

/// The active guide around `line`: its first and last lines and its level, 0 for none
/// (`getActiveIndentGuide`; at a block's first line the block below is active, at its last
/// line the block above). The run stays inside `min..=max` (the visible lines).
pub fn active_guide(
    b: &TextBuffer,
    tab: usize,
    size: usize,
    off_side: bool,
    line: usize,
    min: usize,
    max: usize,
) -> (usize, usize, usize) {
    let count = b.line_count();
    if line >= count {
        return (line, line, 0);
    }
    let (lo, hi) = (
        min.min(line).saturating_sub(1),
        max.max(line).saturating_add(1).min(count - 1),
    );
    let levels = line_levels(b, tab, size, off_side, lo, hi);
    let level_at = |l: usize| levels[l - lo];
    let (min, max) = (min.min(line).max(lo), max.max(line).min(hi));
    let initial = level_at(line);
    if line < hi && level_at(line + 1) == initial + 1 {
        return extend(&level_at, line + 1, initial + 1, min, max, false);
    }
    if line > lo && level_at(line - 1) == initial + 1 {
        return extend(&level_at, line - 1, initial + 1, min, max, true);
    }
    if initial == 0 {
        return (line, line, 0);
    }
    extend(&level_at, line, initial, min, max, false)
}

/// Grows a run of lines at `level` or deeper around `from` (only upward with `up_only`).
fn extend(
    level_at: &dyn Fn(usize) -> usize,
    from: usize,
    level: usize,
    min: usize,
    max: usize,
    up_only: bool,
) -> (usize, usize, usize) {
    let (mut start, mut end) = (from, from);
    while start > min && level_at(start - 1) >= level {
        start -= 1;
    }
    while !up_only && end < max && level_at(end + 1) >= level {
        end += 1;
    }
    (start, end, level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_levels_and_the_active_block() {
        // Two-space indentation.
        let b = TextBuffer::new("export function f(v) {\n  return v\n}\n");
        assert_eq!(line_levels(&b, 2, 2, false, 0, 3), vec![0, 1, 0, 0]);
        // At the block's first line the block below is active.
        assert_eq!(active_guide(&b, 2, 2, false, 0, 0, 3), (1, 1, 1));
        assert_eq!(active_guide(&b, 2, 2, false, 1, 0, 3), (1, 1, 1));
        assert_eq!(
            active_guide(&b, 2, 2, false, 2, 0, 3),
            (1, 1, 1),
            "the block above"
        );
        // Blank lines inside a block take its level; nested blocks deepen.
        let b = TextBuffer::new("a {\n    b {\n\n        c\n    }\n}\n");
        assert_eq!(
            line_levels(&b, 4, 4, false, 0, 6),
            vec![0, 1, 2, 2, 1, 0, 0]
        );
        assert_eq!(active_guide(&b, 4, 4, false, 3, 0, 6), (2, 3, 2));
        assert_eq!(active_guide(&b, 4, 4, false, 5, 0, 6), (1, 4, 1));
        assert_eq!(active_guide(&b, 4, 4, false, 6, 0, 6).2, 0);
    }
}
