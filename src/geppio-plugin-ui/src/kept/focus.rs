//! The focus of what a person acts on: which nodes can have it, and which of them were drawn.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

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
    /// What had a place in which this draw put another control. One of them may have the focus.
    replaced: Vec<FocusHandle>,
}

struct Own {
    handle: FocusHandle,
    /// Which text the place was for, where that matters ([`Focuses::drawn_for`]).
    nth: u32,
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
        self.replaced.clear();
    }

    /// `place` is drawn now and can have the focus: its handle, which `make` gives the first time.
    pub(crate) fn drawn(
        &mut self,
        place: Place,
        make: impl FnOnce() -> FocusHandle,
    ) -> FocusHandle {
        self.drawn_for(0, place, make)
    }

    /// The same of a control that is there for one text, the one of number `nth`. For another one it has
    /// a focus of its own, so nobody presses it who came to it for the text before.
    pub(crate) fn drawn_for(
        &mut self,
        nth: u32,
        place: Place,
        make: impl FnOnce() -> FocusHandle,
    ) -> FocusHandle {
        let drawn = self.draw;
        let anew = || Own {
            handle: make(),
            nth,
            drawn,
        };
        let own = match self.of.entry(place) {
            Entry::Occupied(had) if had.get().nth == nth => {
                let own = had.into_mut();
                own.drawn = drawn;
                own
            }
            Entry::Occupied(mut had) => {
                self.replaced.push(had.insert(anew()).handle);
                had.into_mut()
            }
            Entry::Vacant(own) => own.insert(anew()),
        };
        own.handle.clone()
    }

    /// The focus of `place`, if this draw showed it.
    pub(crate) fn of(&self, place: &Place) -> Option<FocusHandle> {
        let own = self.of.get(place)?;
        (own.drawn == self.draw).then(|| own.handle.clone())
    }

    /// Whether `place`, which had the focus as this draw began, does not have it to keep: the draw did not
    /// show it, or put another control there.
    pub(crate) fn has_left(&self, place: &Place, window: &Window) -> bool {
        self.of(place).is_none() || self.replaced.iter().any(|own| own.is_focused(window))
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
