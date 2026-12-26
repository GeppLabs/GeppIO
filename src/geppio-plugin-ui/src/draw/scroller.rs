//! What scrolls, in both of its forms.

use geppui::{Flow, ScrollArea};
use gpui::{App, IntoElement, RenderOnce, Window};

/// A scroll area, or a flow with the same id, in one component, as [`geppui::flow()`] asks for it: what
/// is open or scrolled in what is drawn is so still when that is laid flat with the next tree, or no
/// more.
#[derive(IntoElement)]
pub(crate) enum Scroller {
    Whole(ScrollArea),
    Flat(Flow),
}

impl RenderOnce for Scroller {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        match self {
            Self::Whole(own) => own.render(window, cx).into_any_element(),
            Self::Flat(own) => own.render(window, cx).into_any_element(),
        }
    }
}
