//! The empty state of a list, a panel or a view: an optional icon, a title, an optional
//! detail and an optional action, centred in a column.
//!
//! The title is a 13px bold heading in the text colour; the detail a 12px muted sentence 6px
//! below it; the icon 28px in the accent colour, 12px above the title; the action, a
//! caller's element such as a [`crate::Button`], 12px below the text. With an id the title
//! is a level-2 heading named `{id}-title` and the detail a paragraph named `{id}-detail`
//! (each can take another id); without one they are plain text.
use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::{Accessible, AutomationId, icon, metrics};

/// An empty state; build it with [`empty_state`].
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    detail: Option<SharedString>,
    icon: Option<SharedString>,
    ids: Option<(SharedString, SharedString)>,
    action: Option<AnyElement>,
    padding: f32,
}

/// An empty state titled `title`, with 29px above and below.
pub fn empty_state(title: impl Into<SharedString>) -> EmptyState {
    EmptyState {
        title: title.into(),
        detail: None,
        icon: None,
        ids: None,
        action: None,
        padding: 29.0,
    }
}

impl EmptyState {
    /// The sentence below the title.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    /// An icon above the title.
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    /// Names the title `{id}-title` and the detail `{id}-detail`, with their roles.
    pub fn id(self, id: impl Into<SharedString>) -> Self {
        let id: SharedString = id.into();
        self.ids(format!("{id}-title"), format!("{id}-detail"))
    }
    /// Names the title and the detail with these ids, with their roles.
    pub fn ids(mut self, title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Self {
        self.ids = Some((title.into(), detail.into()));
        self
    }
    /// An action below the text: the caller's element (a button) with its own id.
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
    /// The space above and below, CSS pixels (29 by default).
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let (title_id, detail_id) = match self.ids {
            Some((title, detail)) => (Some(title), Some(detail)),
            None => (None, None),
        };
        let title = div()
            .text_size(m.px(13.0))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(t.text);
        let title = match title_id {
            Some(id) => title
                .automation_id(id)
                .accessible(Role::Heading, self.title.clone())
                .aria_level(2)
                .child(self.title)
                .into_any_element(),
            None => title.child(self.title).into_any_element(),
        };
        let detail = self.detail.map(|detail| {
            let line = div().mt(m.px(6.0));
            match &detail_id {
                Some(id) => line
                    .automation_id(id.clone())
                    .accessible(Role::Paragraph, detail.clone())
                    .child(detail)
                    .into_any_element(),
                None => line.child(detail).into_any_element(),
            }
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .py(m.px(self.padding))
            .text_size(m.px(12.0))
            .text_color(t.text_muted)
            .when_some(self.icon, |el, name| {
                el.child(
                    div()
                        .mb(m.px(12.0))
                        .child(icon(&name, m).size(28.0).color(t.accent)),
                )
            })
            .child(title)
            .children(detail)
            .when_some(self.action, |el, action| {
                el.child(div().mt(m.px(12.0)).child(action))
            })
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, IntoElement, ParentElement, Render, Role, Styled, TestAppContext, Window, div,
    };

    use super::empty_state;
    use crate::button;
    use crate::testing::ViewTest;

    struct Empty {
        named: bool,
        opened: usize,
    }

    impl Render for Empty {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let state = empty_state("No results")
                .icon("magnifying-glass")
                .detail("Try another word.")
                .action(button("results-reset").label("Reset").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.opened += 1;
                        cx.notify();
                    },
                )));
            div().size_full().child(if self.named {
                state.id("results-empty")
            } else {
                state
            })
        }
    }

    #[gpui::test]
    fn an_empty_state_names_its_text_and_runs_its_action(cx: &mut TestAppContext) {
        let mut view = ViewTest::open(cx, (320.0, 240.0), |_, _| Empty {
            named: true,
            opened: 0,
        });
        let shown = view.elements();
        let find = |id: &str| shown.iter().find(|e| e.id == id).cloned();
        let title = find("results-empty-title").expect("the title is named");
        assert_eq!(
            (title.role, title.name.as_deref()),
            (Some(Role::Heading), Some("No results"))
        );
        let detail = find("results-empty-detail").expect("the detail is named");
        assert_eq!(detail.role, Some(Role::Paragraph));
        view.click("results-reset");
        view.update(|_, window, cx| {
            let reset = crate::focus::handle("results-reset", window, cx);
            window.focus(&reset, cx);
        });
        view.press("enter");
        assert_eq!(view.read(|v, _| v.opened), 2, "by pointer and by keyboard");
    }

    #[gpui::test]
    fn an_empty_state_without_an_id_is_plain_text(cx: &mut TestAppContext) {
        let mut view = ViewTest::open(cx, (320.0, 240.0), |_, _| Empty {
            named: false,
            opened: 0,
        });
        assert_eq!(view.ids(), vec!["results-reset"]);
    }
}
