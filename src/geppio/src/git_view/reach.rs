//! How far Git's comparison scrolls sideways ([`super`]): to the end of its widest line.
use std::{cell::Cell, rc::Rc};

use geppio_core::git::diff::{DiffLine, SideBySide};

use super::line_text::expand_tabs;

/// Consolas' advance at the comparison's 14px (1126/2048 em), CSS px.
const ADVANCE: f32 = 14.0 * 1126.0 / 2048.0;
/// The scroll allowed beyond the last column: four of them.
const BEYOND: f32 = 4.0 * ADVANCE;

/// The width of the widest line, CSS px. Only the lines on the screen are laid out, so that of any
/// other one is what its columns take. The box of a character that nobody sees takes more than a
/// column, and so does a letter that this font does not have: a line that needs more room than
/// there is has it from the moment it is drawn.
#[derive(Clone)]
pub struct Reach(Rc<Cell<f32>>);

impl Reach {
    pub(super) fn of(diff: &SideBySide) -> Self {
        let columns = |line: &DiffLine| expand_tabs(&line.text, 0).1;
        let rows = diff.rows.iter();
        let lines = rows.flat_map(|row| row.left.iter().chain(row.right.iter()));
        let widest = lines.map(columns).max().unwrap_or(0);
        Self(Rc::new(Cell::new(widest as f32 * ADVANCE)))
    }

    /// What there is to scroll over, CSS px.
    pub(super) fn extent(&self) -> f32 {
        self.0.get() + BEYOND
    }

    /// A line was drawn, `width` wide. Whether there is more to scroll over now.
    pub(super) fn drawn(&self, width: f32) -> bool {
        let more = width > self.extent();
        if more {
            self.0.set(width);
        }
        more
    }
}
