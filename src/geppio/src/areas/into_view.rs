//! A plugin's widget comes into view because its plugin asks for that (`ui.show`), as the answer to
//! something that the person did in it.
//!
//! - **Only as the answer to the last thing that they did,** within the time that an answer has. A
//!   request that comes later would take them from what they do now, and is passed over: the plugin
//!   was answered before, and hears nothing of it. The wheel counts here, though it moves no focus:
//!   an answer never takes back what they scrolled since.
//! - **What opens is what they would have opened:** the region of the widget, as by its own button,
//!   so it stays open, and is saved so. What is over all of Main goes back to its place, and the
//!   region scrolls as little as it needs.
//! - **A widget comes to no place by itself.** The layout is the person's, so what has no place in
//!   the composition in use opens nowhere, and GeppIO says where to add it.
//! - **Nothing of this happens** while the layout is edited, while something is dragged, or behind
//!   GeppIO Code.

use geppio_core::layout::Region;
use gpui::{Context, EventEmitter, point, px};

use super::placed::key_of;
use super::{AreaKey, Areas, acts};
use crate::i18n::{Msg, Text};
use crate::scene::Frame;
use crate::workbench::Workbench;

/// A plugin asks for its surface of this name to come into view, and it still counts.
pub(crate) struct ShowAsked(AreaKey);

impl EventEmitter<ShowAsked> for Areas {}

impl Areas {
    /// A plugin asks for `key` to come into view, for its answer to the act of this number, within
    /// so many milliseconds.
    pub(super) fn asks_show(key: AreaKey, (act, left_ms): (u64, u64), cx: &mut Context<Self>) {
        if left_ms > 0 && act == acts::last(cx) && !acts::scrolled(cx) {
            cx.emit(ShowAsked(key));
        }
    }
}

impl Workbench {
    /// Brings what was asked for into view, where the layout has it.
    pub(crate) fn brings_into_view(&mut self, asked: &ShowAsked, cx: &mut Context<Self>) {
        if self.editing() || self.dragging() || self.code_active() {
            return;
        }
        let ShowAsked(key) = asked;
        let (_, frames, _) = self.scene();
        let own = |frame: &&Frame| key_of(&frame.surface).as_ref() == Some(key);
        let Some(frame) = frames.iter().find(own) else {
            return self.says_no_place(key, cx);
        };
        match frame.region {
            Region::Main => self.maximize_uncovers(&frame.id, cx),
            Region::Sidebar if self.regions.sidebar_hidden() => self.toggle_sidebar(cx),
            Region::Bottom if self.regions.shown_bottom() <= 0.0 => self.toggle_bottom(cx),
            Region::Sidebar | Region::Bottom => {}
        }
        self.scrolls_to(frame);
        cx.notify();
    }

    /// Opens the Bottom or closes it, as its own button would.
    pub(crate) fn toggle_bottom(&mut self, cx: &mut Context<Self>) {
        if let Some(published) = self.regions.toggle_bottom() {
            self.publish(published, cx);
        }
        cx.notify();
    }

    /// The widget `key` has no place in the composition in use. What is not in the catalog has
    /// nowhere to go, and nothing is said of it.
    fn says_no_place(&mut self, key: &AreaKey, cx: &mut Context<Self>) {
        let Some(areas) = &self.plugins.areas else {
            return;
        };
        let mut listed = areas.read(cx).listed().iter();
        let Some(id) = listed.find(|own| own.key == *key).map(|own| own.id.clone()) else {
            return;
        };
        let called = self.surface_called(&id);
        let message = Text::new(Msg::WidgetsNoPlace).arg(called);
        // Said once for as long as it shows, however often they press; a press after that has it there
        // again.
        let now = geppui::now(cx);
        if self.toasts.lives(now) {
            self.toasts.show(&message, now);
        } else {
            self.toasts.show_again(&message, now);
        }
        cx.notify();
    }

    /// Scrolls the region of `frame` until it is in view. The Bottom does not scroll.
    fn scrolls_to(&self, frame: &Frame) {
        let (m, own) = (self.metrics, frame.rect);
        let (port, at) = (self.ports.port(frame.region), self.scroll(frame.region));
        let x = scrolled(at.0, port.w, own.x, own.w);
        let y = scrolled(at.1, port.h, own.y, own.h);
        match frame.region {
            Region::Main => self.main_scroll.set_offset(point(-m.px(x), -m.px(y))),
            Region::Sidebar => self.sidebar_scroll.set_offset(point(px(0.0), -m.px(y))),
            Region::Bottom => {}
        }
    }
}

/// How far a port with `room` is scrolled, from `at`, for what begins at `start` and is `long` to be
/// in it: as little as that needs. Of what is longer than the port the beginning shows, but where the
/// port has nothing else already it stays as it is.
fn scrolled(at: f32, room: f32, start: f32, long: f32) -> f32 {
    let fills = start <= at && start + long >= at + room;
    if fills {
        at
    } else if start < at || long > room {
        start
    } else {
        at.max(start + long - room)
    }
}

#[cfg(test)]
mod tests {
    use super::scrolled;

    #[test]
    fn a_region_scrolls_no_more_than_it_needs() {
        // Where it is, the port, and what is to be in it: from where on, and how long.
        for (at, own, to) in [
            // It is in view.
            (0.0, (0.0, 100.0), 0.0),
            (50.0, (50.0, 300.0), 50.0),
            (50.0, (200.0, 100.0), 50.0),
            // Its end, or its beginning, is out of view.
            (0.0, (250.0, 100.0), 50.0),
            (80.0, (20.0, 100.0), 20.0),
            // It is longer than the port.
            (0.0, (40.0, 500.0), 40.0),
            (300.0, (40.0, 500.0), 40.0),
            // And the port is full of it.
            (40.0, (40.0, 500.0), 40.0),
            (100.0, (40.0, 500.0), 100.0),
            (240.0, (40.0, 500.0), 240.0),
            (241.0, (40.0, 500.0), 40.0),
        ] {
            assert_eq!(scrolled(at, 300.0, own.0, own.1), to, "{at} {own:?}");
        }
    }
}
