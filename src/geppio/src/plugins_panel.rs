//! The Plugins panel under the title bar's Plugins button. No plugin runs in this version:
//! the panel shows its heading and says that plugins arrive in a future version, and offers
//! nothing else. Escape or a click outside closes it; focus stays on, and returns to, its
//! button.
use geppui::{Accessible, AutomationId, popover};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
};

use crate::i18n::Tr;
use crate::workbench::Workbench;

/// What the panel says until plugins arrive.
pub const COMING: &str = "Plugins chegam em uma próxima versão.";

impl Workbench {
    /// The panel: an empty state laid out as the notification center's (a 13px bold heading
    /// over a 12px muted sentence, centred, 29px above and below).
    pub(crate) fn plugins_popover(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heading = tr.t("Plugins");
        let sentence = tr.t(COMING);
        popover("plugins-panel", &self.panels.plugins_anchor)
            .width(378.0)
            .contained()
            .on_dismiss(self.close_handler(cx))
            .on_escape(self.close_handler(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .py(m.px(29.0))
                    .text_size(m.px(12.0))
                    .text_color(t.text_muted)
                    .child(
                        div()
                            .automation_id("plugins-heading")
                            .accessible(gpui::Role::Heading, heading.clone())
                            .aria_level(2)
                            .text_size(m.px(13.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.text)
                            .child(heading),
                    )
                    .child(
                        div()
                            .automation_id("plugins-empty")
                            .accessible(gpui::Role::Paragraph, sentence.clone())
                            .mt(m.px(6.0))
                            .child(sentence),
                    ),
            )
            .into_any_element()
    }
}
