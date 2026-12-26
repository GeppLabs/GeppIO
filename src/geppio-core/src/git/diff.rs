//! The two-column comparison of "Comparação Git" (HEAD → disk): a line diff, then a character
//! diff inside each pair of changed lines, with
//! [`similar`] (Myers, bounded by a deadline so a large file cannot stall it).
//!
//! Lines split on CRLF, CR and LF, so the last line of a text that
//! ends with a break is empty; a leading BOM is not shown. Rows
//! align both sides: equal lines pair up, a replaced block pairs its lines in order and the
//! shorter side gets filler rows, and a pure deletion or insertion has filler on the other
//! side.

use std::ops::Range;
use std::time::Instant;

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

/// One displayed line of one side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    /// 1-based line number in its text.
    pub number: usize,
    pub text: String,
    /// Removed (left) or inserted (right): the line background.
    pub changed: bool,
    /// Byte ranges of `text` with the character background.
    pub highlights: Vec<Range<usize>>,
}

/// One aligned row; `None` is a filler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRow {
    pub left: Option<DiffLine>,
    pub right: Option<DiffLine>,
}

/// The comparison of two texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideBySide {
    pub rows: Vec<DiffRow>,
    /// Whether any line differs.
    pub changed: bool,
}

/// The text's lines, split on CRLF, CR and LF.
pub fn model_lines(text: &str) -> Vec<&str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                lines.push(&text[start..i]);
                i += if bytes.get(i + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = i;
            }
            b'\n' => {
                lines.push(&text[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    lines.push(&text[start..]);
    lines
}

fn line(number: usize, text: &str, changed: bool, highlights: Vec<Range<usize>>) -> DiffLine {
    DiffLine {
        number,
        text: text.to_owned(),
        changed,
        highlights,
    }
}

/// The whole line as one highlight (an unpaired removed or inserted line), none if empty.
fn whole(text: &str) -> Vec<Range<usize>> {
    if text.is_empty() {
        Vec::new()
    } else {
        std::iter::once(0..text.len()).collect()
    }
}

/// Characters the comparison never paints raw ("Trojan Source"):
/// the bidirectional controls and letters, zero-width and format characters, every control
/// character but the tab, and the separators of lines and paragraphs.
pub fn invisible(c: char) -> bool {
    matches!(
        c,
        '\0'..='\u{0008}'
            | '\u{000A}'..='\u{001F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
            | '\u{070F}'
            | '\u{200B}'..='\u{200D}'
            | '\u{FEFF}'
            | '\u{00AD}'
            | '\u{007F}'..='\u{009F}'
    )
}

/// A piece of a displayed line: text painted as it is, or one character that the view shows as
/// a highlighted escape. The text itself is never changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Escape(char),
}

impl Piece<'_> {
    /// An escape's label (`U+202E`).
    pub fn label(c: char) -> String {
        format!("U+{:04X}", c as u32)
    }
}

/// Splits `text` into plain runs and escaped characters: those that are [`invisible`], and those
/// that are `hidden` in this line.
pub fn pieces(text: &str, hidden: impl Fn(char) -> bool) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if invisible(c) || hidden(c) {
            if at > start {
                out.push(Piece::Text(&text[start..at]));
            }
            out.push(Piece::Escape(c));
            start = at + c.len_utf8();
        }
    }
    if start < text.len() {
        out.push(Piece::Text(&text[start..]));
    }
    out
}

/// The changed character spans of a pair of lines, as byte ranges of each.
pub fn char_changes(
    old: &str,
    new: &str,
    deadline: Option<Instant>,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let a: Vec<char> = old.chars().collect();
    let b: Vec<char> = new.chars().collect();
    let offsets = |s: &str| -> Vec<usize> {
        let mut v: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        v.push(s.len());
        v
    };
    let (oa, ob) = (offsets(old), offsets(new));
    let mut left: Vec<Range<usize>> = Vec::new();
    let mut right: Vec<Range<usize>> = Vec::new();
    let push = |side: &mut Vec<Range<usize>>, range: Range<usize>| {
        if range.is_empty() {
            return;
        }
        match side.last_mut() {
            Some(last) if last.end == range.start => last.end = range.end,
            _ => side.push(range),
        }
    };
    for op in capture_diff_slices_deadline(Algorithm::Myers, &a, &b, deadline) {
        match op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete {
                old_index, old_len, ..
            } => push(&mut left, oa[old_index]..oa[old_index + old_len]),
            DiffOp::Insert {
                new_index, new_len, ..
            } => push(&mut right, ob[new_index]..ob[new_index + new_len]),
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                push(&mut left, oa[old_index]..oa[old_index + old_len]);
                push(&mut right, ob[new_index]..ob[new_index + new_len]);
            }
        }
    }
    (left, right)
}

/// Compares `original` (left) with `modified` (right).
pub fn side_by_side(original: &str, modified: &str, deadline: Option<Instant>) -> SideBySide {
    let old = model_lines(original);
    let new = model_lines(modified);
    let mut rows = Vec::new();
    let mut changed = false;
    for op in capture_diff_slices_deadline(Algorithm::Myers, &old, &new, deadline) {
        match op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                for k in 0..len {
                    rows.push(DiffRow {
                        left: Some(line(
                            old_index + k + 1,
                            old[old_index + k],
                            false,
                            Vec::new(),
                        )),
                        right: Some(line(
                            new_index + k + 1,
                            new[new_index + k],
                            false,
                            Vec::new(),
                        )),
                    });
                }
            }
            DiffOp::Delete {
                old_index, old_len, ..
            } => {
                changed = true;
                for (k, text) in old.iter().enumerate().skip(old_index).take(old_len) {
                    rows.push(DiffRow {
                        left: Some(line(k + 1, text, true, whole(text))),
                        right: None,
                    });
                }
            }
            DiffOp::Insert {
                new_index, new_len, ..
            } => {
                changed = true;
                for (k, text) in new.iter().enumerate().skip(new_index).take(new_len) {
                    rows.push(DiffRow {
                        left: None,
                        right: Some(line(k + 1, text, true, whole(text))),
                    });
                }
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                changed = true;
                for k in 0..old_len.max(new_len) {
                    let a = (k < old_len).then(|| old[old_index + k]);
                    let b = (k < new_len).then(|| new[new_index + k]);
                    let (left, right) = match (a, b) {
                        (Some(a), Some(b)) => {
                            let (l, r) = char_changes(a, b, deadline);
                            (
                                Some(line(old_index + k + 1, a, true, l)),
                                Some(line(new_index + k + 1, b, true, r)),
                            )
                        }
                        (Some(a), None) => (Some(line(old_index + k + 1, a, true, whole(a))), None),
                        (None, Some(b)) => (None, Some(line(new_index + k + 1, b, true, whole(b)))),
                        (None, None) => (None, None),
                    };
                    rows.push(DiffRow { left, right });
                }
            }
        }
    }
    SideBySide { rows, changed }
}

/// Under this diff editor width (CSS px) and
/// when space is limited, the comparison shows one inline editor.
pub const INLINE_BREAKPOINT: f32 = 900.0;

/// One line of the inline view: an unchanged line with both numbers, a removed line (its
/// original number) or an inserted line (its modified number).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineLine {
    Same {
        original: usize,
        modified: usize,
        line: DiffLine,
    },
    Removed(DiffLine),
    Inserted(DiffLine),
}

/// The inline view of a comparison: each change's removed lines above its inserted ones,
/// in order, with the unchanged lines between.
pub fn inline(diff: &SideBySide) -> Vec<InlineLine> {
    let mut out = Vec::with_capacity(diff.rows.len());
    let mut removed = Vec::new();
    let mut inserted = Vec::new();
    let flush =
        |out: &mut Vec<InlineLine>, removed: &mut Vec<DiffLine>, inserted: &mut Vec<DiffLine>| {
            out.extend(removed.drain(..).map(InlineLine::Removed));
            out.extend(inserted.drain(..).map(InlineLine::Inserted));
        };
    for row in &diff.rows {
        let left = row.left.as_ref().filter(|l| l.changed);
        let right = row.right.as_ref().filter(|r| r.changed);
        if left.is_some() || right.is_some() || row.left.is_none() || row.right.is_none() {
            removed.extend(left.cloned());
            inserted.extend(right.cloned());
            // An unchanged line beside a filler still shows once.
            if let (Some(line), None) | (None, Some(line)) = (
                row.left.as_ref().filter(|l| !l.changed),
                row.right.as_ref().filter(|r| !r.changed),
            ) {
                flush(&mut out, &mut removed, &mut inserted);
                out.push(InlineLine::Same {
                    original: line.number,
                    modified: line.number,
                    line: line.clone(),
                });
            }
            continue;
        }
        flush(&mut out, &mut removed, &mut inserted);
        if let (Some(left), Some(right)) = (&row.left, &row.right) {
            out.push(InlineLine::Same {
                original: left.number,
                modified: right.number,
                line: right.clone(),
            });
        }
    }
    flush(&mut out, &mut removed, &mut inserted);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inline_view_puts_removals_above_insertions() {
        let diff = side_by_side(
            "export function main() {\n  return 1\n}\n",
            "export function main() {\n  return 2\n}\n",
            None,
        );
        let view = inline(&diff);
        let shape: Vec<(char, Option<usize>, Option<usize>)> = view
            .iter()
            .map(|l| match l {
                InlineLine::Same {
                    original, modified, ..
                } => ('=', Some(*original), Some(*modified)),
                InlineLine::Removed(l) => ('-', Some(l.number), None),
                InlineLine::Inserted(l) => ('+', None, Some(l.number)),
            })
            .collect();
        assert_eq!(
            shape,
            [
                ('=', Some(1), Some(1)),
                ('-', Some(2), None),
                ('+', None, Some(2)),
                ('=', Some(3), Some(3)),
                ('=', Some(4), Some(4)),
            ]
        );
        // Insertions only: the later lines keep both numbers.
        let added = inline(&side_by_side("a\nb\n", "a\nx\ny\nb\n", None));
        assert!(matches!(added[1], InlineLine::Inserted(ref l) if l.number == 2));
        assert!(matches!(added[2], InlineLine::Inserted(ref l) if l.number == 3));
        assert!(matches!(
            added[3],
            InlineLine::Same {
                original: 2,
                modified: 4,
                ..
            }
        ));
    }

    /// A byte range (written as a struct so a one-element list reads as data).
    fn r(start: usize, end: usize) -> Range<usize> {
        Range { start, end }
    }

    fn shape(diff: &SideBySide) -> Vec<(Option<usize>, Option<usize>, bool)> {
        diff.rows
            .iter()
            .map(|r| {
                (
                    r.left.as_ref().map(|l| l.number),
                    r.right.as_ref().map(|l| l.number),
                    r.left
                        .as_ref()
                        .or(r.right.as_ref())
                        .is_some_and(|l| l.changed),
                )
            })
            .collect()
    }

    #[test]
    fn s79_one_changed_line_with_a_character_highlight() {
        let diff = side_by_side(
            "export function main() {\n  return 1\n}\n",
            "export function main() {\n  return 2\n}\n",
            None,
        );
        assert_eq!(
            shape(&diff),
            [
                (Some(1), Some(1), false),
                (Some(2), Some(2), true),
                (Some(3), Some(3), false),
                (Some(4), Some(4), false),
            ]
        );
        let row = &diff.rows[1];
        assert_eq!(row.left.as_ref().unwrap().highlights, [r(9, 10)]);
        assert_eq!(row.right.as_ref().unwrap().highlights, [r(9, 10)]);
        assert!(diff.changed);
    }

    #[test]
    fn insertions_deletions_and_fillers() {
        let diff = side_by_side("a\nb\nc", "a\nx\ny\nc\nd", None);
        assert_eq!(
            shape(&diff),
            [
                (Some(1), Some(1), false),
                (Some(2), Some(2), true),
                (None, Some(3), true),
                (Some(3), Some(4), false),
                (None, Some(5), true),
            ]
        );
        assert_eq!(diff.rows[4].right.as_ref().unwrap().highlights, [r(0, 1)]);
        // An addition (empty HEAD side) and a deletion (empty disk side).
        let added = side_by_side("", "novo\n", None);
        assert_eq!(
            shape(&added),
            [(None, Some(1), true), (Some(1), Some(2), false)]
        );
        let same = side_by_side("x\r\ny", "x\ny", None);
        assert!(!same.changed);
    }

    #[test]
    fn line_breaks_and_multibyte_highlights() {
        assert_eq!(model_lines("a\r\nb\rc\n"), ["a", "b", "c", ""]);
        assert_eq!(model_lines("\u{feff}x"), ["x"]);
        assert_eq!(model_lines(""), [""]);
        let (left, right) = char_changes("café 😀", "cafe 😀!", None);
        assert_eq!(left, [r(3, 5)]);
        assert_eq!(right, [r(3, 4), r(9, 10)]);
    }

    /// "Trojan Source": bidi overrides, isolates, marks, zero-width and format characters
    /// and C1 controls become escapes; everything else stays as it is.
    #[test]
    fn invisible_characters_are_escaped() {
        let line = "if (a\u{202E} b\u{2066}) {\u{200B}x\u{00AD}\u{0085}é😀";
        assert_eq!(
            pieces(line, |_| false),
            [
                Piece::Text("if (a"),
                Piece::Escape('\u{202E}'),
                Piece::Text(" b"),
                Piece::Escape('\u{2066}'),
                Piece::Text(") {"),
                Piece::Escape('\u{200B}'),
                Piece::Text("x"),
                Piece::Escape('\u{00AD}'),
                Piece::Escape('\u{0085}'),
                Piece::Text("é😀"),
            ]
        );
        for c in [
            '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{2067}', '\u{2068}', '\u{2069}',
            '\u{206A}', '\u{206F}', '\u{200E}', '\u{200F}', '\u{061C}', '\u{070F}', '\u{200C}',
            '\u{200D}', '\u{FEFF}', '\u{0080}', '\0', '\u{8}', '\u{B}', '\u{C}', '\u{1F}',
            '\u{7F}', '\u{2028}', '\u{2029}', '\u{009F}', '\u{FFF9}', '\u{FFFB}',
        ] {
            assert!(invisible(c), "{:04X}", c as u32);
        }
        for c in ['a', 'é', '\t', ' ', '\u{00A0}', '\u{2010}', '😀'] {
            assert!(!invisible(c), "{:04X}", c as u32);
        }
        assert_eq!(Piece::label('\u{202E}'), "U+202E");
        assert_eq!(pieces("plain", |_| false), [Piece::Text("plain")]);
        assert_eq!(pieces("", |_| true), []);
        let hidden = [
            Piece::Text("a"),
            Piece::Escape('\u{3164}'),
            Piece::Text("b"),
        ];
        assert_eq!(pieces("a\u{3164}b", |c| c == '\u{3164}'), hidden);
    }
}
