//! The bar of something that scrolls, and whether it shows.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{Pixels, ScrollHandle, Size};

/// While this stays the same a bar that showed goes on showing: what is in the area, by a number
/// that changes with another tree, with values that it shows and with another tab, and the size of
/// the area.
pub(crate) type Stay = (u64, Size<Pixels>);

/// How far something was scrolled, and its bar.
///
/// The bar takes room from what scrolls, and what has less room can be lower for it: lines that
/// wrap fall in another way. A bar that went by the last draw alone would then come and go with
/// every draw, for ever. So it stays once it showed ([`Stay`]).
#[derive(Clone, Default)]
pub(crate) struct Bar {
    pub(crate) handle: ScrollHandle,
    of: Rc<Cell<Of>>,
}

#[derive(Clone, Copy, Default)]
struct Of {
    /// What it was laid out for last.
    laid: Option<Stay>,
    /// What it showed for.
    showed: Option<Stay>,
}

impl Bar {
    /// Whether what scrolls had more in it than it had room for, when it was laid out last.
    pub(crate) fn is_higher(&self) -> bool {
        f32::from(self.handle.max_offset().y) > 0.5
    }

    /// Whether the bar shows in the draw under way. Before the first layout of what is in the area
    /// now it goes by that of what was there before, and does not stay for that.
    pub(crate) fn draw(&self, stay: Stay) -> bool {
        let mut of = self.of.get();
        if self.is_higher() && of.laid == Some(stay) {
            of.showed = Some(stay);
            self.of.set(of);
        }
        self.shows(stay)
    }

    /// It was laid out. Whether the bar is to show in the next draw.
    pub(crate) fn laid_out(&self, stay: Stay) -> bool {
        let laid = Some(stay);
        self.of.update(|of| Of { laid, ..of });
        self.shows(stay)
    }

    fn shows(&self, stay: Stay) -> bool {
        self.is_higher() || self.of.get().showed == Some(stay)
    }
}
