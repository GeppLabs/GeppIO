//! Box (column) selection: one selection per line
//! between two visible columns, from Shift+Alt+drag or Ctrl+Shift+Alt+arrows. Lines are
//! counted in displayed rows, so folded lines take no selection.
use super::buffer::TextBuffer;
use super::folding::Hidden;
use super::state::Selection;
use super::words;

/// A column selection: from a line and visible column to another (0-based lines and
/// visible columns). The selections run from the `from` line to the `to` line, the first
/// one primary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnSelect {
    pub from_line: usize,
    pub from_column: usize,
    pub to_line: usize,
    pub to_column: usize,
}

/// On each displayed line the columns nearest to the two visible
/// columns; a line that ends before the box is skipped, and when every line is skipped each
/// gets a caret at its end.
pub fn column_select(
    b: &TextBuffer,
    hidden: &Hidden,
    tab: usize,
    data: ColumnSelect,
) -> Vec<Selection> {
    let (from_row, to_row) = (hidden.row(data.from_line), hidden.row(data.to_line));
    let reversed = from_row > to_row;
    let rows: Vec<usize> = if reversed {
        (to_row..=from_row).rev().collect()
    } else {
        (from_row..=to_row).collect()
    };
    let (from, to) = (data.from_column, data.to_column);
    let ltr = from < to;
    let rtl = from > to;
    let mut out = Vec::with_capacity(rows.len());
    for &row in &rows {
        let line = hidden.line(row);
        let text = b.line(line);
        let start = words::column_for_visible(text, from, tab);
        let end = words::column_for_visible(text, to, tab);
        let visible_start = words::visible_column(text, start, tab);
        let visible_end = words::visible_column(text, end, tab);
        if ltr && (visible_start > to || visible_end < from) {
            continue;
        }
        if rtl && (visible_end > from || visible_start < to) {
            continue;
        }
        let base = b.line_start(line);
        out.push(Selection::new(base + start, base + end));
    }
    if out.is_empty() {
        out = rows
            .iter()
            .map(|&row| Selection::caret(b.line_end(hidden.line(row))))
            .collect();
    }
    out
}

/// A keyboard step of a column selection (Ctrl+Shift+Alt+arrows, Page Up and Page Down).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnStep {
    Left,
    Right,
    Up(usize),
    Down(usize),
}

/// The column selection after `step` (left, right, up or down).
pub fn step(
    b: &TextBuffer,
    hidden: &Hidden,
    tab: usize,
    data: ColumnSelect,
    step: ColumnStep,
) -> ColumnSelect {
    let mut next = data;
    match step {
        ColumnStep::Left => next.to_column = data.to_column.saturating_sub(1),
        ColumnStep::Right => {
            let (a, z) = (
                hidden.row(data.from_line.min(data.to_line)),
                hidden.row(data.from_line.max(data.to_line)),
            );
            let widest = (a..=z)
                .map(|row| words::line_width(b.line(hidden.line(row)), tab))
                .max()
                .unwrap_or(0);
            if data.to_column < widest {
                next.to_column += 1;
            }
        }
        ColumnStep::Up(n) => {
            let row = hidden.row(data.to_line).saturating_sub(n.max(1));
            next.to_line = hidden.line(row);
        }
        ColumnStep::Down(n) => {
            let last = hidden.rows(b.line_count()).saturating_sub(1);
            let row = (hidden.row(data.to_line) + n.max(1)).min(last);
            next.to_line = hidden.line(row);
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(b: &TextBuffer, sels: &[Selection]) -> Vec<(usize, usize, usize, usize)> {
        sels.iter()
            .map(|s| {
                let (a, h) = (b.point(s.anchor), b.point(s.head));
                (a.line, a.column, h.line, h.column)
            })
            .collect()
    }

    #[test]
    fn box_selection_spans_the_visible_columns() {
        // Shift+Alt drag from line 1 column 1 to line 4 column 9.
        let b = TextBuffer::new(
            "import { valor } from './config'\n\nexport function main() {\n  return valor * 2\n}\n",
        );
        let none = Hidden::default();
        let data = ColumnSelect {
            from_line: 0,
            from_column: 0,
            to_line: 3,
            to_column: 8,
        };
        let sels = column_select(&b, &none, 4, data);
        assert_eq!(
            spans(&b, &sels),
            vec![(0, 0, 0, 8), (1, 0, 1, 0), (2, 0, 2, 8), (3, 0, 3, 8)]
        );
        // Right to left, bottom to top: lines shorter than the box are skipped.
        let data = ColumnSelect {
            from_line: 3,
            from_column: 30,
            to_line: 0,
            to_column: 20,
        };
        assert_eq!(
            spans(&b, &column_select(&b, &none, 4, data)),
            vec![(2, 24, 2, 20), (0, 30, 0, 20)]
        );
        // Past every line end: a caret at each end.
        let data = ColumnSelect {
            from_line: 1,
            from_column: 60,
            to_line: 3,
            to_column: 70,
        };
        assert_eq!(
            spans(&b, &column_select(&b, &none, 4, data)),
            vec![(1, 0, 1, 0), (2, 24, 2, 24), (3, 18, 3, 18)]
        );
        // Folded lines take no selection.
        let hidden = Hidden::from_regions(&[(2, 3)]);
        let data = ColumnSelect {
            from_line: 0,
            from_column: 0,
            to_line: 4,
            to_column: 1,
        };
        assert_eq!(
            spans(&b, &column_select(&b, &hidden, 4, data)),
            vec![(0, 0, 0, 1), (1, 0, 1, 0), (2, 0, 2, 1), (4, 0, 4, 1)]
        );
    }

    #[test]
    fn keyboard_steps_clamp() {
        let b = TextBuffer::new("abc\na\nabcdef");
        let none = Hidden::default();
        let data = ColumnSelect {
            from_line: 0,
            from_column: 1,
            to_line: 0,
            to_column: 1,
        };
        let down = step(&b, &none, 4, data, ColumnStep::Down(1));
        assert_eq!(down.to_line, 1);
        let down = step(&b, &none, 4, down, ColumnStep::Down(10));
        assert_eq!(down.to_line, 2, "clamped to the last line");
        let mut right = down;
        for _ in 0..10 {
            right = step(&b, &none, 4, right, ColumnStep::Right);
        }
        assert_eq!(right.to_column, 6, "up to the widest line");
        let left = step(&b, &none, 4, data, ColumnStep::Left);
        let left = step(&b, &none, 4, left, ColumnStep::Left);
        assert_eq!(left.to_column, 0);
        assert_eq!(step(&b, &none, 4, data, ColumnStep::Up(3)).to_line, 0);
    }
}
