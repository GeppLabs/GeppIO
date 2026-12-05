//! A framed text input: the box around a [`TextField`] (border, radius, fill, the focus ring
//! while the field holds the focus, an optional leading icon) and an optional clear button.
//!
//! The frame itself is decoration: the field keeps its own automation id, role and name.
//! The clear button is a [`crate::pressable`](mod@crate::pressable) element named `{field id}-clear`, a button
//! with the [`crate::Labels::clear`] name and tooltip, shown while the field has text. It
//! does not take the focus: a click clears the text as an edit (one undo step and
//! [`crate::TextFieldEvent::Changed`]) and leaves the focus in the field. A field built with
//! [`TextField::search`] draws a clear button of its own with the same id: give a framed
//! field one or the other, not both.
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Entity, Focusable, IntoElement, ParentElement, RenderOnce,
    SharedString, StyleRefinement, Styled, Window, div,
    prelude::{FluentBuilder, Refineable},
    px,
};

use crate::pressable::{FocusRing, pressable};
use crate::{TextField, icon, labels, metrics};

/// The frame of a text field; build it with [`input_frame`]. A host's styles refine the
/// frame's own, and its children follow the field (a validation bubble).
#[derive(IntoElement)]
pub struct InputFrame {
    field: Entity<TextField>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    icon: Option<SharedString>,
    clear: bool,
    height: f32,
    radius: f32,
    padding: f32,
    gap: f32,
    weight: Option<f32>,
}

/// The frame of `field`: 36px tall, 8px radius, 11px padding, without an icon or a clear
/// button.
pub fn input_frame(field: &Entity<TextField>) -> InputFrame {
    InputFrame {
        field: field.clone(),
        style: StyleRefinement::default(),
        children: Vec::new(),
        icon: None,
        clear: false,
        height: 36.0,
        radius: 8.0,
        padding: 11.0,
        gap: 9.0,
        weight: None,
    }
}

impl InputFrame {
    /// A leading 16px muted icon (a magnifier for a search), 9px before the field.
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    /// Whether the frame shows its clear button while the field has text.
    pub fn clearable(mut self, clear: bool) -> Self {
        self.clear = clear;
        self
    }
    /// Height and corner radius in CSS pixels (36 and 8 by default).
    pub fn height(mut self, height: f32, radius: f32) -> Self {
        self.height = height;
        self.radius = radius;
        self
    }
    /// Horizontal padding in CSS pixels (11 by default).
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }
    /// The CSS weight of the field's text, when the frame sets one.
    pub fn weight(mut self, weight: f32) -> Self {
        self.weight = Some(weight);
        self
    }
}

impl Styled for InputFrame {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for InputFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for InputFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let field = self.field.read(cx);
        let focused = field.is_focused(window);
        let empty = field.text().is_empty();
        let clear_id = SharedString::from(format!("{}-clear", field.id()));
        let clear = (self.clear && !empty).then(|| {
            let field = self.field.clone();
            let name = labels(cx).clear.clone();
            let on_click = Rc::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let focus = field.focus_handle(cx);
                field.update(cx, |field, cx| field.clear(cx));
                window.focus(&focus, cx);
            });
            let (button, state) = pressable(clear_id)
                .name(name.clone())
                .tooltip(Some(name))
                .focusable(false)
                .ring(FocusRing::None)
                .track_hover()
                .click_handler(Some(on_click))
                .build(window, cx);
            button
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(m.px(20.0))
                .rounded(m.px(5.0))
                .when(state.hovered, |el| el.bg(t.control_hover))
                .child(icon("x-mark", m).size(14.0).color(t.text_muted))
        });
        let mut frame = div()
            .flex()
            .items_center()
            .gap(m.px(self.gap))
            .h(m.px(self.height))
            .px(m.px(self.padding))
            .rounded(m.px(self.radius))
            .border(m.border(1.0))
            .border_color(t.input_border)
            .bg(t.input)
            .when_some(self.weight, |el, weight| {
                el.font_weight(crate::css_weight(weight))
            })
            .when(focused, |el| {
                el.shadow(vec![
                    gpui::BoxShadow::new(px(0.0), px(0.0), t.ring).spread_radius(m.px(2.0)),
                ])
            })
            .when_some(self.icon, |el, name| {
                el.child(icon(&name, m).size(16.0).color(t.text_muted))
            })
            .child(div().flex_1().min_w_0().child(self.field.clone()))
            .children(clear);
        frame.style().refine(&self.style);
        frame.children(self.children)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
        ParentElement, Render, Role, Styled, TestAppContext, Window, div, px,
    };

    use super::input_frame;
    use crate::testing::ViewTest;
    use crate::{TextField, TextFieldEvent};

    struct Search {
        field: Entity<TextField>,
        changes: usize,
    }

    impl Render for Search {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .on_key_down(|e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "tab" {
                        window.focus_next(cx);
                    }
                })
                .p(px(20.0))
                .w(px(260.0))
                .child(
                    input_frame(&self.field)
                        .icon("magnifying-glass")
                        .clearable(true),
                )
        }
    }

    fn open(cx: &mut TestAppContext) -> ViewTest<Search> {
        ViewTest::open(cx, (320.0, 120.0), |window, cx| {
            let field = cx.new(|cx| TextField::new("find", cx).label("Find"));
            cx.subscribe(&field, |this: &mut Search, _, e: &TextFieldEvent, _| {
                if *e == TextFieldEvent::Changed {
                    this.changes += 1;
                }
            })
            .detach();
            window.focus(&field.focus_handle(cx), cx);
            Search { field, changes: 0 }
        })
    }

    fn text(view: &ViewTest<Search>) -> String {
        view.read(|v, cx| v.field.read(cx).text().to_owned())
    }

    #[gpui::test]
    fn the_clear_button_shows_with_text_and_clears_as_an_edit(cx: &mut TestAppContext) {
        let mut view = open(cx);
        assert!(
            !view.exists("find-clear"),
            "an empty field has nothing to clear"
        );
        view.type_text("abc");
        assert!(view.exists("find-clear"));
        let clear = view
            .elements()
            .into_iter()
            .find(|e| e.id == "find-clear")
            .expect("the clear button is in the accessibility tree");
        assert_eq!(
            (clear.role, clear.name.as_deref()),
            (Some(Role::Button), Some("Clear"))
        );
        view.click("find-clear");
        assert_eq!(text(&view), "");
        assert_eq!(view.read(|v, _| v.changes), 4, "three keys and the clear");
        assert!(
            view.update(|v, window, cx| v.field.read(cx).is_focused(window)),
            "the focus stays in the field"
        );
        view.press("ctrl-z");
        assert_eq!(text(&view), "abc", "clearing is one undo step");
    }

    #[gpui::test]
    fn the_clear_button_takes_no_focus(cx: &mut TestAppContext) {
        let mut view = open(cx);
        view.type_text("x");
        assert!(view.exists("find-clear"));
        view.press("tab");
        assert!(
            view.update(|v, window, cx| v.field.read(cx).is_focused(window)),
            "the field is the only tab stop"
        );
    }
}
