//! The sample widgets of the test-only build (`GEPPIO_TEST_SAMPLES`): synthetic content with
//! fixed English texts, drawn by their fixture name, and the Properties sample's state. Only a
//! build with the `automation` feature has this module; geometry and type are measured at
//! 1280×800.
use geppio_app_core::surfaces::{Offer, Presentation, Showing, Surface, SurfaceId, Widget};
use geppio_core::layout::Region;
use geppio_core::workbench::samples::{self, WIDGETS};
use geppui::{Accessible, AutomationId, Metrics, TextField, Theme, css_weight, icon, spaced_text};
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, Hsla, IntoElement, ParentElement, Rgba,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::workbench::Workbench;

/// The samples as surfaces: each has the name of its fixture for its id, and draws a picture of
/// its own while it is dragged.
pub(crate) fn entries() -> impl Iterator<Item = Surface<Workbench>> {
    let types = WIDGETS.into_iter().zip(samples::types());
    types.map(|((fixture, _, _), declared)| {
        let scrolls = false;
        let draw = move |wb: &mut Workbench,
                         showing: &Showing,
                         _: &mut Window,
                         cx: &mut Context<Workbench>| {
            wb.sample_content(fixture, showing, cx)
        };
        let id = SurfaceId::new_static(fixture);
        Surface::of_widget(id, Widget { declared, scrolls }, draw).with(Offer::Picture)
    })
}

/// The catalog icon of a sample type (`host:<fixture>`).
pub fn glyph(type_id: &str) -> Option<&'static str> {
    Some(match type_id.strip_prefix("host:")? {
        "summary" | "chart" => "chart-bar",
        "queue" => "queue-list",
        "library" => "folder",
        "notes" => "clipboard-document-list",
        "activity" => "clock",
        "properties" => "adjustments-horizontal",
        _ => return None,
    })
}

/// Interactive state of the Properties sample (not stored).
#[derive(Clone, Debug, PartialEq)]
pub struct Properties {
    pub name: String,
    pub comfortable: bool,
    pub details: bool,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            name: "My workspace".to_owned(),
            comfortable: false,
            details: true,
        }
    }
}

/// The samples' state the workbench holds: the Properties sample and its live name field.
pub struct SampleState {
    pub properties: Properties,
    /// "Example name" of the visible Properties frame outside Edit.
    pub name_field: Entity<TextField>,
}

impl SampleState {
    pub fn new(cx: &mut Context<Workbench>) -> Self {
        let properties = Properties::default();
        let name_field = cx.new(|cx| {
            let mut field = TextField::new("properties-name", cx)
                .font(10.0, 14.0)
                .label("Example name");
            field.set_text(&properties.name, cx);
            field
        });
        cx.subscribe(&name_field, |this, field, event, cx| {
            if *event == geppui::TextFieldEvent::Changed && !this.editing() {
                this.samples.properties.name = field.read(cx).text().to_owned();
                cx.notify();
            }
        })
        .detach();
        Self {
            properties,
            name_field,
        }
    }
}

impl Workbench {
    /// The content of the sample `key`.
    fn sample_content(
        &mut self,
        key: &str,
        showing: &Showing,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (m, t, locked) = (showing.m, showing.t, showing.at.locked());
        let bottom = match showing.at {
            Presentation::Widget { region, .. } => region == Region::Bottom,
            Presentation::Picture { compact } => compact,
            _ => false,
        };
        let fit = Fit::new(bottom, showing.width.into());
        let props = self.samples.properties.clone();
        let name = (showing.at.live() && !locked && key == "properties")
            .then(|| self.samples.name_field.clone().into_any_element());
        let on_props = self.props_handler(cx);
        content(key, fit, m, t, &props, on_props, name, locked)
    }

    /// Updates the Properties sample; content is inert while editing.
    fn props_handler(
        &self,
        cx: &mut Context<Self>,
    ) -> impl Fn(Properties, &mut gpui::App) + Clone + 'static {
        let view = cx.entity().downgrade();
        let inert = self.editing();
        move |p, cx| {
            if inert {
                return;
            }
            let _ = view.update(cx, |this, cx| {
                this.samples.properties = p;
                cx.notify();
            });
        }
    }
}

struct Ink {
    m: Metrics,
    t: Theme,
}

impl Ink {
    fn text(&self, size: f32, line: f32, weight: f32, color: Hsla, value: &'static str) -> Div {
        self.raw(size, line, weight, color, value.to_owned())
    }
    fn raw(&self, size: f32, line: f32, weight: f32, color: Hsla, value: String) -> Div {
        div()
            .text_size(self.m.px(size))
            .line_height(self.m.px(line))
            .font_weight(css_weight(weight))
            .text_color(color)
            .child(SharedString::from(value))
    }
    fn caption(&self, value: &'static str, line: f32) -> Div {
        self.text(9.0, line, 400.0, self.t.text_muted, value)
    }
    fn tight(
        &self,
        size: f32,
        line: f32,
        weight: f32,
        spacing_px: f32,
        color: Hsla,
        value: &'static str,
    ) -> AnyElement {
        spaced_text(value, self.m)
            .size(size, line)
            .weight(css_weight(weight))
            .color(color)
            .letter_spacing_em(spacing_px / size)
            .into_any_element()
    }
}

/// The frame a sample is drawn in. Every frame (and drag picture) is an inline-size
/// container, and two container queries adapt the samples to its content box (the width
/// minus the 1px border): `@container (max-width: 220px)` and `@container (max-width: 209px)`
/// (which wins where both apply).
#[derive(Clone, Copy, Debug)]
struct Fit {
    /// The Bottom variants (`[data-owner-region="bottom"]`).
    bottom: bool,
    /// The width of its content box in CSS pixels.
    width: f64,
}

impl Fit {
    fn new(bottom: bool, width: f64) -> Self {
        Self { bottom, width }
    }
    fn within(self, max: f64) -> bool {
        self.width <= max
    }
    /// `@container (max-width: 220px)`.
    fn narrow(self) -> bool {
        self.within(220.0)
    }
    /// `@container (max-width: 209px)`.
    fn tight(self) -> bool {
        self.within(209.0)
    }
}

/// A sample's content by fixture name. `fit.bottom` selects the Bottom variants. `name`: the
/// live "Example name" field of the visible frame; copies (drag pictures, the docked Sidebar
/// under the floating one) show its text.
#[allow(clippy::too_many_arguments)]
fn content(
    id: &str,
    fit: Fit,
    m: Metrics,
    t: Theme,
    props: &Properties,
    on_props: impl Fn(Properties, &mut gpui::App) + Clone + 'static,
    name: Option<AnyElement>,
    locked: bool,
) -> AnyElement {
    let k = Ink { m, t };
    match id {
        "summary" => summary(&k, fit).into_any_element(),
        "queue" => queue(&k).into_any_element(),
        "library" => library(&k, fit).into_any_element(),
        "notes" => notes(&k, fit).into_any_element(),
        "activity" => activity(&k).into_any_element(),
        "properties" => properties(&k, fit, props, on_props, name, locked).into_any_element(),
        _ => chart(&k, fit.bottom, fit.tight()).into_any_element(),
    }
}

fn summary(k: &Ink, fit: Fit) -> Div {
    let (m, t, compact) = (k.m, k.t, fit.bottom);
    // Bottom: 4px 8px padding, a 14px statement and 3px gaps. A tight container: 10px
    // padding, a 16px statement and a 10/12 block eyebrow.
    let (px, py, size, gap) = if compact {
        (8.0, 4.0, 14.0, 3.0)
    } else if fit.tight() {
        (10.0, 10.0, 16.0, 7.0)
    } else {
        (17.0, 13.0, 20.0, 7.0)
    };
    let line = (size * 1.2f32 * 100.0).round() / 100.0;
    let (eyebrow, eyebrow_line) = if fit.tight() && !compact {
        (10.0, 12.0)
    } else {
        (13.0, 17.0)
    };
    div()
        .px(m.px(px))
        .py(m.px(py))
        .child(k.text(
            eyebrow,
            eyebrow_line,
            400.0,
            t.text,
            "WORKSPACE UNDER CONSTRUCTION",
        ))
        .child(
            div()
                .my(m.px(gap))
                .child(k.tight(size, line, 500.0, -0.5, t.text, "Your next"))
                .child(k.tight(size, line, 500.0, -0.5, t.text, "workspace.")),
        )
        .child(div().mt(m.px(gap)).child(k.text(
            9.0,
            12.0,
            400.0,
            t.text_muted,
            "7 sample widgets.",
        )))
}

fn library(k: &Ink, fit: Fit) -> Div {
    let (m, t) = (k.m, k.t);
    // Two columns; one in a narrow container; two again, denser, in a tight one.
    let (pad, gap, basis, min_h, tile_x, tile_y, tile_gap) = if fit.tight() {
        (8.0, 7.0, 0.45, 76.0, 6.0, 10.0, 7.0)
    } else if fit.narrow() {
        (14.0, 9.0, 1.0, 82.0, 11.0, 16.0, 12.0)
    } else {
        (14.0, 9.0, 0.45, 82.0, 11.0, 16.0, 12.0)
    };
    div()
        .p(m.px(pad))
        .flex()
        .flex_wrap()
        .gap(m.px(gap))
        .children(
            [
                ("archive-box", "Collections"),
                ("cube", "Components"),
                ("photo", "References"),
                ("document-text", "Documents"),
            ]
            .map(|(glyph, label)| {
                div()
                    .flex_basis(gpui::relative(basis))
                    .flex_grow(1.0)
                    .min_w_0()
                    .min_h(m.px(min_h))
                    .px(m.px(tile_x))
                    .py(m.px(tile_y))
                    .flex()
                    .flex_col()
                    .gap(m.px(tile_gap))
                    .rounded(m.px(7.0))
                    .border(m.border(1.0))
                    .border_color(t.border)
                    .bg(t.input)
                    .child(icon(glyph, m).size(20.0).color(t.text_muted))
                    .child(k.text(9.0, 12.0, 400.0, t.text, label))
            }),
        )
}

fn notes(k: &Ink, fit: Fit) -> Div {
    let (m, t) = (k.m, k.t);
    div()
        .p(m.px(if fit.narrow() { 10.0 } else { 18.0 }))
        .child(k.text(13.0, 17.0, 400.0, t.text, "LABORATORY NOTES"))
        .child(
            div()
                .my(m.px(9.0))
                .text_size(m.px(if fit.tight() { 16.0 } else { 19.0 }))
                .line_height(m.px(if fit.tight() { 22.4 } else { 26.6 }))
                .font_weight(css_weight(500.0))
                .text_color(t.text)
                .child("A foundation before the tools."),
        )
        .child(div().my(m.px(12.0)).child(k.text(
            11.0,
            19.8,
            400.0,
            t.text_muted,
            "This space tests widget organization, density and behavior.",
        )))
        .child(
            div()
                .my(m.px(17.0))
                .pl(m.px(10.0))
                .border_l(m.border(2.0))
                .border_color(t.accent)
                .child(k.text(
                    11.0,
                    19.8,
                    400.0,
                    t.text,
                    "The layout changes only in editing mode.",
                )),
        )
        .child(div().my(m.px(12.0)).child(k.text(
            11.0,
            19.8,
            400.0,
            t.text_muted,
            "The header is fixed. Sidebar, Main area and Bottom panel are peer regions.",
        )))
        .child(k.caption("Sample text for testing reading and scrolling.", 14.4))
}

fn activity(k: &Ink) -> Div {
    let (m, t) = (k.m, k.t);
    div()
        .px(m.px(15.0))
        .py(m.px(2.0))
        .children((0..18).map(|i| {
            let title = [
                "Composition loaded",
                "Reference available",
                "New possibility",
            ][i % 3];
            div()
                .flex()
                .gap(m.px(10.0))
                .py(m.px(14.0))
                .border_b(m.border(1.0))
                .border_color(t.border)
                .child(
                    div()
                        .mt(m.px(5.0))
                        .size(m.px(5.0))
                        .flex_none()
                        .rounded_full()
                        .bg(t.text_muted),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        // An inline strong inside a 13px block: the line box is 17px tall.
                        .child(k.text(10.0, 17.0, 500.0, t.text, title))
                        .child(div().mt(m.px(4.0)).child(k.raw(
                            9.0,
                            14.4,
                            400.0,
                            t.text_muted,
                            format!("Sample record {:02} - simulated activity.", i + 1),
                        ))),
                )
        }))
}

fn queue(k: &Ink) -> Div {
    let (m, t) = (k.m, k.t);
    let widths = [221.2 / 446.5, 88.02 / 446.5, 137.28 / 446.5];
    let cell = |w: f32| {
        div()
            .w(gpui::relative(w))
            .flex_none()
            .px(m.px(13.0))
            .py(m.px(12.0))
    };
    let header = ["Experiment", "Type", "Status"];
    let rows = [
        ("Organize a composition", "Layout", "Explore"),
        ("Try the panel", "Surface", "Available"),
        ("Change appearance", "Theme", "Available"),
        ("Third-party SDK", "Future", "Outside this foundation"),
    ];
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .pt(m.px(16.0))
                .px(m.px(14.0))
                .pb(m.px(10.0))
                .child(k.text(10.0, 14.0, 400.0, t.text_muted, "Simulated content"))
                .child(k.text(10.0, 14.0, 400.0, t.text_muted, "04 items")),
        )
        .child(
            div()
                .flex()
                .border_b(m.border(1.0))
                .border_color(t.border)
                .children(header.iter().zip(widths).map(|(label, w)| {
                    cell(w).child(
                        spaced_text(label.to_uppercase(), m)
                            .size(8.0, 11.0)
                            .weight(css_weight(500.0))
                            .color(t.text_muted)
                            .letter_spacing_em(0.8 / 8.0),
                    )
                })),
        )
        .children(rows.map(|(name, kind, status)| {
            div()
                .flex()
                .border_b(m.border(1.0))
                .border_color(t.border)
                .child(cell(widths[0]).child(k.text(10.0, 16.0, 400.0, t.text, name)))
                .child(cell(widths[1]).child(k.text(10.0, 16.0, 400.0, t.text, kind)))
                .child(
                    cell(widths[2]).child(
                        // The tag is inline: its padding does not grow the 16px line box.
                        div().h(m.px(16.0)).flex().items_center().child(
                            div()
                                .px(m.px(5.0))
                                .py(m.px(3.0))
                                .rounded(m.px(4.0))
                                .bg(t.input)
                                .whitespace_nowrap()
                                .child(k.text(8.0, 12.8, 400.0, t.text_muted, status)),
                        ),
                    ),
                )
        }))
        .child(
            div()
                .px(m.px(13.0))
                .py(m.px(8.0))
                .child(k.caption("Reference table - not a real task queue.", 14.4)),
        )
}

/// A labelled row (`grid-template-columns: 105px 1fr`); `stacked` is the narrow container's
/// single column with that gap.
fn field(
    k: &Ink,
    label: &'static str,
    height: f32,
    stacked: Option<f32>,
    control: AnyElement,
) -> Div {
    let m = k.m;
    let text = k.text(10.0, 14.0, 400.0, k.t.text, label);
    match stacked {
        Some(gap) => div()
            .flex()
            .flex_col()
            .gap(m.px(gap))
            .my(m.px(9.0))
            .child(text)
            .child(div().w_full().h(m.px(height)).child(control)),
        None => div()
            .flex()
            .items_center()
            .gap(m.px(10.0))
            .my(m.px(9.0))
            .child(div().w(m.px(105.0)).flex_none().child(text))
            .child(div().flex_1().h(m.px(height)).child(control)),
    }
}

fn properties(
    k: &Ink,
    fit: Fit,
    props: &Properties,
    on_props: impl Fn(Properties, &mut gpui::App) + Clone + 'static,
    name: Option<AnyElement>,
    locked: bool,
) -> Div {
    let (m, t) = (k.m, k.t);
    let boxed = |value: AnyElement| {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .px(m.px(8.0))
            .rounded(m.px(5.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .bg(t.canvas)
            .text_size(m.px(10.0))
            .text_color(t.text)
            .child(value)
    };
    let choose_density = {
        let (on_props, props) = (on_props.clone(), props.clone());
        move |value: &SharedString, _: &mut gpui::Window, cx: &mut gpui::App| {
            on_props(
                Properties {
                    comfortable: value.as_ref() == "comfortable",
                    ..props.clone()
                },
                cx,
            )
        }
    };
    let toggle_details = {
        let (on_props, props) = (on_props.clone(), props.clone());
        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            on_props(
                Properties {
                    details: !props.details,
                    ..props.clone()
                },
                cx,
            )
        }
    };
    let name = name.unwrap_or_else(|| {
        div()
            .child(SharedString::from(props.name.clone()))
            .into_any_element()
    });
    let stacked = if fit.tight() {
        Some(5.0)
    } else if fit.narrow() {
        Some(4.0)
    } else {
        None
    };
    let (px, py) = if fit.tight() {
        (10.0, 10.0)
    } else {
        (17.0, 13.0)
    };
    let density = if props.comfortable {
        "Comfortable"
    } else {
        "Compact"
    };
    div()
        .px(m.px(px))
        .py(m.px(py))
        .child(div().mb(m.px(11.0)).child(k.text(
            10.0,
            14.0,
            400.0,
            t.text_muted,
            "Sample controls. They do not perform external operations.",
        )))
        .child(field(
            k,
            "Example name",
            32.0,
            stacked,
            boxed(name).into_any_element(),
        ))
        .child(field(
            k,
            "View",
            34.0,
            stacked,
            if locked {
                // Inert while editing: the closed select, without its list.
                boxed(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(density)
                        .child(icon("chevron-down", m).size(12.0).color(t.text_muted))
                        .into_any_element(),
                )
                .into_any_element()
            } else {
                geppui::select(
                    "properties-density",
                    vec![
                        ("compact".into(), "Compact".into()),
                        ("comfortable".into(), "Comfortable".into()),
                    ],
                    if props.comfortable {
                        "comfortable"
                    } else {
                        "compact"
                    },
                )
                .label("View")
                .metrics(34.0, 10.0, 14.0)
                .boxed(5.0, t.canvas, t.border, 8.0)
                .on_change(choose_density)
                .into_any_element()
            },
        ))
        .child(
            div()
                .automation_id("properties-details")
                .accessible_role(gpui::Role::CheckBox)
                .accessible_name("Show example details")
                .accessible_toggled(props.details.into())
                .mt(m.px(15.0))
                .flex()
                .items_center()
                .gap(m.px(7.0))
                .when(!locked, |el| el.cursor_pointer().on_click(toggle_details))
                .child(
                    div()
                        .size(m.px(13.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(m.px(3.0))
                        .when(props.details, |el| el.bg(t.accent))
                        .when(!props.details, |el| {
                            el.border(m.border(1.0))
                                .border_color(t.input_border)
                                .bg(t.canvas)
                        })
                        .when(props.details, |el| {
                            el.child(icon("check", m).size(11.0).color(t.primary_foreground))
                        }),
                )
                .child(k.text(10.0, 14.0, 400.0, t.text, "Show example details")),
        )
        .child(div().mt(m.px(13.0)).child(k.text(
            9.0,
            12.0,
            400.0,
            t.text_muted,
            "Interacting with a field does not move the widget.",
        )))
}

/// The chart's bars: the accent mixed 55% into the input colour, in sRGB.
fn bar_color(t: &Theme) -> Hsla {
    let (a, b) = (Rgba::from(t.accent), Rgba::from(t.input));
    let mix = |x: f32, y: f32| x * 0.55 + y * 0.45;
    Rgba {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: 1.0,
    }
    .into()
}

fn chart(k: &Ink, compact: bool, tight: bool) -> Div {
    let (m, t) = (k.m, k.t);
    let heights = [
        30.0, 45.0, 37.0, 63.0, 52.0, 81.0, 74.0, 92.0, 64.0, 85.0, 97.0, 78.0,
    ];
    let (pad_y, pad_x, bars) = if compact {
        (4.0, 8.0, 79.31)
    } else if tight {
        (10.0, 10.0, 62.0)
    } else {
        (12.0, 16.0, 62.0)
    };
    let color = bar_color(&t);
    div()
        .px(m.px(pad_x))
        .py(m.px(pad_y))
        .child(
            div()
                .flex()
                .justify_between()
                .child(k.text(10.0, 14.0, 400.0, t.text, "Sample rhythm"))
                .child(k.text(10.0, 14.0, 700.0, t.accent, "+24%")),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap(m.px(5.0))
                .h(m.px(bars))
                .my(m.px(if compact { 2.0 } else { 9.0 }))
                .children(heights.map(|h| {
                    div()
                        .flex_1()
                        .h(gpui::relative(h / 100.0))
                        .rounded_t(m.px(2.0))
                        .bg(color)
                })),
        )
        .child(k.caption(
            "Does not represent memory, CPU or real metrics.",
            if compact { 11.7 } else { 14.4 },
        ))
}

#[cfg(test)]
mod tests {
    use super::Fit;

    #[test]
    fn fit_follows_the_container_queries() {
        assert!(!Fit::new(false, 221.0).narrow());
        assert!(Fit::new(false, 220.0).narrow() && !Fit::new(false, 220.0).tight());
        assert!(!Fit::new(false, 210.0).tight());
        assert!(Fit::new(false, 209.0).tight() && Fit::new(false, 209.0).narrow());
        // The floating Sidebar's frames (238px panel) are tight; the docked default is not.
        assert!(Fit::new(false, 203.0).tight());
        assert!(!Fit::new(false, 248.0).narrow());
    }

    #[test]
    fn every_sample_has_a_glyph() {
        for (fixture, _, _) in super::WIDGETS {
            assert!(
                super::glyph(&format!("host:{fixture}")).is_some(),
                "{fixture}"
            );
        }
        assert_eq!(super::glyph("host:file-editor"), None);
    }
}
