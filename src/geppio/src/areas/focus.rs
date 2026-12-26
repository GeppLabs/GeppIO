//! Where a plugin asks the focus to go, as the answer to something that the person did in it.
//!
//! It goes there within the time that an answer has, and from one area of the plugin to another:
//! never from anything of GeppIO's or of another plugin. That the act is still the last thing that
//! they did is for the area itself to see, now and as it is drawn ([`Surface::focus_on`]). An input
//! method takes keys that nobody counts, so the focus does not leave a field while one is at work
//! there.
//!
//! [`Surface::focus_on`]: geppio_plugin_ui::Surface::focus_on

use std::time::{Duration, Instant};

use geppio_plugin_api::view::Target;
use gpui::{Context, Focusable, Window};

use super::{AreaKey, Areas};

/// A move of the focus that a plugin asked for.
pub(super) struct Asked {
    pub(super) at: AreaKey,
    target: Target,
    /// The act that it answers.
    act: u64,
    pub(super) until: Instant,
    /// The tree that it was asked after, among those that came: the node may be in no earlier one.
    after: u64,
}

impl Areas {
    /// A plugin asks for the focus to go to `target` in the area `at`, for its answer to the act of
    /// this number, within so many milliseconds. The last of these alone counts.
    pub(super) fn asks_focus(
        &mut self,
        at: AreaKey,
        target: Target,
        (act, left_ms): (u64, u64),
        cx: &Context<Self>,
    ) {
        let owner = self.owners.get(&at.0);
        let area = owner.and_then(|owner| owner.areas.get(&at.1));
        self.focus = area.map(|area| Asked {
            target,
            act,
            until: cx.background_executor().now() + Duration::from_millis(left_ms),
            after: area.came,
            at,
        });
    }

    /// Moves the focus where it was asked to go, once the tree that came before that shows.
    pub(super) fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = &self.focus else {
            return;
        };
        let (installation, surface) = &asked.at;
        let owner = self.owners.get(installation);
        let area = owner.and_then(|owner| owner.areas.get(surface));
        let late = cx.background_executor().now() >= asked.until;
        if !late && area.is_some_and(|area| area.shown < asked.after) {
            return;
        }
        let Some(Asked { target, act, .. }) = self.focus.take().filter(|_| !late) else {
            return;
        };
        let (Some(owner), Some(to)) = (owner, area.and_then(|area| area.surface.as_ref())) else {
            return;
        };
        let mut own = owner
            .areas
            .values()
            .filter_map(|area| area.surface.as_ref());
        let from = own.find(|own| own.focus_handle(cx).contains_focused(window, cx));
        if from.is_some_and(|from| !from.composes(window, cx)) {
            to.focus_on(Some(target), act, window, cx);
        }
    }
}
