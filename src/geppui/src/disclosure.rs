//! A collapsible section: a focusable summary row led by a disclosure triangle, and content
//! shown only while open. The open state belongs
//! to the host, which flips it in [`Disclosure::on_toggle`].
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Hsla, InteractiveElement, IntoElement, ParentElement, PathBuilder,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
    point, prelude::FluentBuilder, px,
};

use crate::{Accessible, AutomationId, metrics};

type Toggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// The collapsible section; build it with [`disclosure`].
#[derive(IntoElement)]
pub struct Disclosure {
    id: SharedString,
    summary: SharedString,
    open: bool,
    text: (f32, f32),
    color: Option<Hsla>,
    on_toggle: Option<Toggle>,
    disabled: bool,
    children: Vec<AnyElement>,
}

/// A section titled `summary`, open or closed as the host says.
pub fn disclosure(
    id: impl Into<SharedString>,
    summary: impl Into<SharedString>,
    open: bool,
) -> Disclosure {
    Disclosure {
        id: id.into(),
        summary: summary.into(),
        open,
        text: (12.0, 16.0),
        color: None,
        on_toggle: None,
        disabled: false,
        children: Vec::new(),
    }
}

impl Disclosure {
    /// Font size and line height of the summary in CSS pixels (the triangle follows them).
    pub fn text(mut self, size: f32, line: f32) -> Self {
        self.text = (size, line);
        self
    }
    /// The summary's text and triangle colour (the theme text by default).
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
    /// A disclosure that cannot open yet: no focus and no activation (the host dims it).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Called with the requested open state when the summary is activated.
    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Disclosure {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

/// The closed (pointing right) and open (pointing down)
/// triangles: 0.55 × 0.66 em, centred a little below the middle of the line.
fn paint_triangle(
    bounds: Bounds<Pixels>,
    open: bool,
    em: Pixels,
    color: Hsla,
    window: &mut Window,
) {
    let (long, short) = (em * 0.66, em * 0.55);
    let (w, h) = if open { (long, short) } else { (short, long) };
    let left = bounds.origin.x;
    let top = bounds.origin.y + (bounds.size.height - h) / 2.0 + em * 0.06;
    let mut path = PathBuilder::fill();
    if open {
        path.move_to(point(left, top));
        path.line_to(point(left + w, top));
        path.line_to(point(left + w / 2.0, top + h));
    } else {
        path.move_to(point(left, top));
        path.line_to(point(left + w, top + h / 2.0));
        path.line_to(point(left, top + h));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

impl RenderOnce for Disclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let focus = crate::focus::handle(&self.id, window, cx);
        let color = self.color.unwrap_or(t.text);
        let (size, line) = self.text;
        let open = self.open;
        let em = m.px(size);
        let ring = t.ring;
        let summary = div()
            .automation_id(self.id.clone())
            .accessible_role(gpui::Role::DisclosureTriangle)
            .when(self.disabled, |el| el.accessible_disabled())
            .accessible_name(self.summary.clone())
            .accessible_expanded(open)
            .when(!self.disabled, |el| el.track_focus(&focus).cursor_pointer())
            .focus_visible(move |s| {
                s.shadow(vec![
                    gpui::BoxShadow::new(px(0.0), px(0.0), ring).spread_radius(px(2.0)),
                ])
            })
            .flex()
            .text_size(em)
            .line_height(m.px(line))
            .text_color(color)
            .when_some(self.on_toggle.filter(|_| !self.disabled), |el, toggle| {
                el.on_click(move |_, window, cx| toggle(&!open, window, cx))
            })
            // `::marker` is the triangle and a space: the text starts 1.08 em in.
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| paint_triangle(bounds, open, em, color, window),
                )
                .flex_none()
                .w(m.px(size * 1.08))
                .h(m.px(line)),
            )
            .child(div().flex_1().min_w_0().child(self.summary));
        div()
            .flex()
            .flex_col()
            .child(summary)
            .when(open, |el| el.children(self.children))
    }
}
