//! The focus of what a person acts on: which nodes can have it, and which of them were drawn.

use std::collections::HashMap;

use geppio_plugin_api::view::NodeKey;
use gpui::{FocusHandle, Window};

use crate::prepared::Same;

/// What can have the focus: a node, or an option of one that shows them side by side.
pub(crate) type Place = (Same, Option<NodeKey>);

/// The focus of each place that was drawn.
#[derive(Default)]
pub(crate) struct Focuses {
    /// The number of the draw under way, or of the last one.
    draw: u64,
    of: HashMap<Place, Own>,
}

struct Own {
    handle: FocusHandle,
    /// The draw that showed the place last.
    drawn: u64,
}

impl Focuses {
    /// Another draw begins. What the last one did not show is let go, but what has the focus: the
    /// draw is to say where that one goes.
    pub(crate) fn begin(&mut self, window: &Window) {
        let last = self.draw;
        self.of
            .retain(|_, own| own.drawn == last || own.handle.is_focused(window));
        self.draw += 1;
    }

    /// `place` is drawn now and can have the focus: its handle, which `make` gives the first time.
    pub(crate) fn drawn(
        &mut self,
        place: Place,
        make: impl FnOnce() -> FocusHandle,
    ) -> FocusHandle {
        let draw = self.draw;
        let own = self.of.entry(place).or_insert_with(|| Own {
            handle: make(),
            drawn: draw,
        });
        own.drawn = draw;
        own.handle.clone()
    }

    /// The focus of `place`, if this draw showed it.
    pub(crate) fn of(&self, place: &Place) -> Option<FocusHandle> {
        let own = self.of.get(place)?;
        (own.drawn == self.draw).then(|| own.handle.clone())
    }

    /// What has the focus though this draw did not show it: it is gone, hidden or disabled, or its
    /// row is out of view. It looks at every place, so it is asked once in a draw.
    pub(crate) fn lost(&self, window: &Window) -> Option<&Place> {
        let mut own = self.of.iter();
        own.find(|(_, own)| own.drawn != self.draw && own.handle.is_focused(window))
            .map(|(place, _)| place)
    }

    /// The place that has the focus, drawn or not. It looks at every place too.
    pub(crate) fn focused(&self, window: &Window) -> Option<&Place> {
        let mut own = self.of.iter();
        own.find(|(_, own)| own.handle.is_focused(window))
            .map(|(place, _)| place)
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.of.len()
    }
}
