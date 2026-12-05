//! The Plugins panel under the title bar's Plugins button. No plugin runs in this version:
//! the panel shows its heading and says that plugins arrive in a future version, and offers
//! nothing else. Escape or a click outside closes it; focus stays on, and returns to, its
//! button.
use geppui::popover;
use gpui::{AnyElement, Context, IntoElement, ParentElement};

use crate::i18n::{Msg, Tr};
use crate::workbench::Workbench;

/// What the panel says until plugins arrive.
pub const COMING: Msg = Msg::PluginsComing;

impl Workbench {
    /// The panel: an empty state laid out as the notification center's (a 13px bold heading
    /// over a 12px muted sentence, centred, 29px above and below).
    pub(crate) fn plugins_popover(&self, tr: Tr, cx: &mut Context<Self>) -> AnyElement {
        let heading = tr.t(Msg::PluginsTitle);
        let sentence = tr.t(COMING);
        popover("plugins-panel", &self.panels.plugins_anchor)
            .width(378.0)
            .contained()
            .on_dismiss(self.close_handler(cx))
            .on_escape(self.close_handler(cx))
            .child(
                geppui::empty_state(heading)
                    .detail(sentence)
                    .ids("plugins-heading", "plugins-empty"),
            )
            .into_any_element()
    }
}
