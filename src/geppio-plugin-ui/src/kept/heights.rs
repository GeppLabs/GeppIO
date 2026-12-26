//! How high the nodes were whose height depends on the width that they get: a text that goes on in
//! other lines, for one. What is beside something that scrolls needs it before it is laid out, so a
//! draw goes by what the one before saw ([`crate::draw`]).

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::Pixels;

/// The height of each of those nodes, by its id.
#[derive(Default)]
pub(crate) struct Heights {
    /// The number of the draw under way, or of the last one.
    draw: u64,
    of: HashMap<Arc<str>, (Rc<Cell<Pixels>>, u64)>,
}

impl Heights {
    /// Another draw begins. What the last one did not show is let go.
    pub(crate) fn begin(&mut self) {
        let last = self.draw;
        self.of.retain(|_, (_, drawn)| *drawn == last);
        self.draw += 1;
    }

    /// The height of the node `id`, which is drawn now: what the last draw saw of it, or `least`,
    /// which it has whatever its width.
    pub(crate) fn of(&mut self, id: &Arc<str>, least: Pixels) -> Rc<Cell<Pixels>> {
        let draw = self.draw;
        let new = || (Rc::new(Cell::new(least)), draw);
        let (height, drawn) = self.of.entry(id.clone()).or_insert_with(new);
        *drawn = draw;
        height.clone()
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.of.len()
    }
}
