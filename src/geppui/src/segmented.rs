//! Segmented control with a sliding indicator (a pill).
//!
//! A row of toggle buttons on a track. The pill marks the selected segment and is painted
//! above the labels: it is opaque and carries its own accent-coloured copy of every label,
//! aligned with the real ones and clipped to the pill, so while the pill slides the accent
//! colour travels with it and no other selection mark changes at once.
//!
//! - The pill animates its position and width with [`motion::SPRING`] over
//!   [`motion::duration::SEGMENTED`]; a new selection mid-flight retargets from the current
//!   position ([`Transition`]). The first placement does not animate; reduced motion moves it
//!   at once.
//! - Each segment is a toggle button (`aria-pressed`) with its full accessible name (also its
//!   tooltip), a focus ring and Enter/Space activation; ←/→ move the focus between segments.
//! - Geometry is computed from the shaped labels, so the pill, the labels and their copies
//!   share one layout ([`layout`]).
use std::rc::Rc;

use gpui::{
    App, ElementId, Font, FontStyle, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, TextRun, Window, div, prelude::FluentBuilder,
};

use crate::keymap::controls::segmented as segmented_keys;
use crate::{
    Accessible, AutomationId, appearance,
    button::{hover_listener, hover_state, toggled},
    css_weight, icon, metrics,
    motion::{self, Transition},
    pressable::tooltip,
};

/// Track height (with its 1px border), padding and the gap between segments, in CSS px.
pub const TRACK_HEIGHT: f32 = 26.0;
/// The track's inner padding around the segments, in CSS px.
pub const TRACK_PADDING: f32 = 2.0;
/// The gap between adjacent segments, in CSS px.
pub const SEGMENT_GAP: f32 = 2.0;
/// Segment and pill height, horizontal padding, icon size and the icon–label gap.
pub const SEGMENT_HEIGHT: f32 = 20.0;
/// A segment's horizontal padding on each side, in CSS px.
pub const SEGMENT_PADDING: f32 = 10.0;
/// A segment icon's size, in CSS px.
pub const ICON_SIZE: f32 = 14.0;
/// The gap between a segment's icon and its label, in CSS px.
pub const ICON_GAP: f32 = 6.0;
const LABEL_SIZE: f32 = 12.0;
const LABEL_WEIGHT: f32 = 600.0;

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One segment: a short visible label, an optional icon and the full name for assistive
/// technology and the tooltip.
#[derive(Clone, Debug)]
pub struct Segment {
    id: SharedString,
    label: SharedString,
    icon: Option<SharedString>,
    name: Option<SharedString>,
    italic: bool,
}

impl Segment {
    /// `id` is the segment's element id (and its focus handle's, see
    /// [`crate::focus::handle`]).
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            name: None,
            italic: false,
        }
    }
    /// A leading icon by asset name.
    pub fn icon(mut self, name: impl Into<SharedString>) -> Self {
        self.icon = Some(name.into());
        self
    }
    /// The accessible name and tooltip (the label by default).
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// An italic label (for example, a segment shown only for a while).
    pub fn italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }
}

/// Segment boxes along the track, in CSS px from the track's inner (padding) edge.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// Left edge and width of each segment.
    pub segments: Vec<(f32, f32)>,
    /// The track's inner width (padding included, border excluded).
    pub width: f32,
}

/// A segment's width for a label of `label` CSS px.
pub fn segment_width(label: f32, icon: bool) -> f32 {
    2.0 * SEGMENT_PADDING + label + if icon { ICON_SIZE + ICON_GAP } else { 0.0 }
}

/// Places segments of the given widths: padding, then the segments with their gaps.
pub fn layout(widths: &[f32]) -> Layout {
    let mut x = TRACK_PADDING;
    let mut segments = Vec::with_capacity(widths.len());
    for (i, w) in widths.iter().enumerate() {
        if i > 0 {
            x += SEGMENT_GAP;
        }
        segments.push((x, *w));
        x += w;
    }
    Layout {
        segments,
        width: x + TRACK_PADDING,
    }
}

/// The pill's animated box and what it marks.
struct Indicator {
    x: Transition,
    width: Transition,
    selected: Option<SharedString>,
    placed: bool,
}

impl Indicator {
    /// Moves the pill to `(x, w)` for the segment `id` at frame time `now`.
    fn aim(&mut self, id: &SharedString, (x, w): (f32, f32), now: f64, reduced: bool) {
        let (x, w) = (f64::from(x), f64::from(w));
        let moved = self.x.target() != x || self.width.target() != w;
        let other = self.selected.as_ref() != Some(id);
        let running = self.x.animating(now) || self.width.animating(now);
        if !self.placed || reduced || (moved && !other && !running) {
            // The first placement, reduced motion and a layout change of the same segment
            // (a neighbour came or went) do not slide.
            self.x.jump(x);
            self.width.jump(w);
        } else if moved {
            let d = motion::duration::SEGMENTED;
            self.x.set(now, x, d, motion::SPRING);
            self.width.set(now, w, d, motion::SPRING);
        }
        self.placed = true;
        self.selected = Some(id.clone());
    }
}

/// Indicators a test reads back by control id.
#[cfg(any(test, feature = "test-support", feature = "automation"))]
#[derive(Default)]
struct IndicatorProbes(std::collections::HashMap<SharedString, Option<gpui::Entity<Indicator>>>);

#[cfg(any(test, feature = "test-support", feature = "automation"))]
impl gpui::Global for IndicatorProbes {}

/// Test builds: keeps the indicator of the segmented control `id` readable through
/// [`probed_indicator`].
#[cfg(any(test, feature = "test-support", feature = "automation"))]
pub fn probe_indicator(id: impl Into<SharedString>, cx: &mut App) {
    cx.default_global::<IndicatorProbes>()
        .0
        .entry(id.into())
        .or_insert(None);
}

/// Test builds: the pill at a frame, in CSS px from the track's inner edge.
#[cfg(any(test, feature = "test-support", feature = "automation"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IndicatorSample {
    /// The pill's left edge.
    pub x: f32,
    /// The pill's width.
    pub width: f32,
    /// The pill is moving.
    pub animating: bool,
}

/// Test builds: the probed control's pill at `now`. Read only: a new selection is applied
/// by the control itself when it renders.
#[cfg(any(test, feature = "test-support", feature = "automation"))]
pub fn probed_indicator(id: &str, now: f64, cx: &App) -> Option<IndicatorSample> {
    let state = cx
        .try_global::<IndicatorProbes>()?
        .0
        .get(id)?
        .as_ref()?
        .read(cx);
    if !state.placed {
        return None;
    }
    Some(IndicatorSample {
        x: state.x.value(now) as f32,
        width: state.width.value(now) as f32,
        animating: state.x.animating(now) || state.width.animating(now),
    })
}

/// The segmented control; build it with [`segmented`].
#[derive(IntoElement)]
pub struct SegmentedControl {
    id: SharedString,
    segments: Vec<Segment>,
    selected: Option<usize>,
    pressed: Option<Option<usize>>,
    label: Option<SharedString>,
    disabled: bool,
    disabled_tooltip: Option<SharedString>,
    on_select: Option<SelectHandler>,
}

/// A segmented control `id` over `segments`.
pub fn segmented(id: impl Into<SharedString>, segments: Vec<Segment>) -> SegmentedControl {
    SegmentedControl {
        id: id.into(),
        segments,
        selected: None,
        pressed: None,
        label: None,
        disabled: false,
        disabled_tooltip: None,
        on_select: None,
    }
}

impl SegmentedControl {
    /// The segment the pill marks.
    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index;
        self
    }
    /// The segment reported as pressed when it differs from the one the pill marks (while
    /// the host has not applied a selection yet).
    pub fn pressed(mut self, index: Option<usize>) -> Self {
        self.pressed = Some(index);
        self
    }
    /// The group's accessible name.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// Whether the control is disabled: dimmed, its segments not focusable and not
    /// selectable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// The tooltip of the track while it is disabled.
    pub fn disabled_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.disabled_tooltip = Some(text.into());
        self
    }
    /// Called with the activated segment's index (pointer, Enter or Space).
    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

fn label_font(family: &crate::FontFamily, italic: bool) -> Font {
    Font {
        style: if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..family.font(css_weight(LABEL_WEIGHT))
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = crate::theme(cx);
        let m = metrics(window, cx);
        let now = appearance(cx).clock.now();
        let reduced = appearance(cx).reduced_motion;
        let family = crate::fonts(cx).ui.clone();
        // Each segment's width from its shaped label (the copies inside the pill reuse it).
        let widths: Vec<f32> = self
            .segments
            .iter()
            .map(|s| {
                let run = TextRun {
                    len: s.label.len(),
                    font: label_font(&family, s.italic),
                    color: t.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(
                    s.label.clone(),
                    m.px(LABEL_SIZE),
                    &[run],
                    None,
                );
                segment_width(m.css(line.width), s.icon.is_some())
            })
            .collect();
        let layout = layout(&widths);
        let key = ElementId::Name(SharedString::from(format!("{}::indicator", self.id)));
        let state = window.use_keyed_state(key, cx, |_, _| Indicator {
            x: Transition::new(0.0),
            width: Transition::new(0.0),
            selected: None,
            placed: false,
        });
        #[cfg(any(test, feature = "test-support", feature = "automation"))]
        if cx
            .try_global::<IndicatorProbes>()
            .is_some_and(|p| p.0.contains_key(&self.id))
        {
            cx.global_mut::<IndicatorProbes>()
                .0
                .insert(self.id.clone(), Some(state.clone()));
        }
        let selected = self
            .selected
            .filter(|&i| i < self.segments.len())
            .map(|i| (self.segments[i].id.clone(), layout.segments[i]));
        let pill = state.update(cx, |s, _| {
            let (id, target) = selected.as_ref()?;
            s.aim(id, *target, now, reduced);
            let x = s.x.sample(now) as f32;
            let w = s.width.sample(now) as f32;
            Some((x, w, s.x.animating(now) || s.width.animating(now)))
        });
        if pill.is_some_and(|(_, _, animating)| animating) {
            window.request_animation_frame();
        }
        let pressed = self.pressed.unwrap_or(self.selected);
        let selected_index = self.selected;
        let focus: Vec<_> = self
            .segments
            .iter()
            .map(|s| crate::focus::handle(&s.id, window, cx))
            .collect();
        let ring = t.ring;
        let line = (LABEL_SIZE * 1.33).round();
        let content = |seg: &Segment, color: gpui::Hsla| {
            div()
                .flex()
                .items_center()
                .gap(m.px(ICON_GAP))
                .h_full()
                .px(m.px(SEGMENT_PADDING))
                .text_color(color)
                .when_some(seg.icon.clone(), |el, name| {
                    el.child(icon(&name, m).size(ICON_SIZE).color(color))
                })
                .child(
                    div()
                        .whitespace_nowrap()
                        .when(seg.italic, |el| el.italic())
                        .child(seg.label.clone()),
                )
        };
        let mut buttons = Vec::with_capacity(self.segments.len());
        for (i, seg) in self.segments.iter().enumerate() {
            let (x, w) = layout.segments[i];
            let (hover, hovered, _) = hover_state(&seg.id, window, cx);
            let hovered = hovered && !self.disabled && selected_index != Some(i);
            let quiet = hover.read(cx).pressed;
            let name = seg.name.clone().unwrap_or_else(|| seg.label.clone());
            let color = if hovered { t.text } else { t.text_muted };
            let handler = self.on_select.clone().filter(|_| !self.disabled);
            buttons.push(
                div()
                    .automation_id(seg.id.clone())
                    .accessible_role(gpui::Role::Button)
                    .when(self.disabled, |el| el.accessible_disabled())
                    .accessible_name(name.clone())
                    .accessible_toggled(toggled(pressed == Some(i)))
                    .when(!self.disabled, |el| el.track_focus(&focus[i]))
                    .focus_visible(move |s| {
                        s.shadow(vec![
                            gpui::BoxShadow::new(gpui::px(0.0), gpui::px(0.0), ring)
                                .spread_radius(gpui::px(2.0)),
                        ])
                    })
                    .absolute()
                    .left(m.px(x))
                    .top(m.px(TRACK_PADDING))
                    .w(m.px(w))
                    .h(m.px(SEGMENT_HEIGHT))
                    .rounded(m.px(7.0))
                    .when(hovered, |el| el.bg(t.chrome_hover))
                    .when(!self.disabled, |el| el.cursor_pointer())
                    .on_hover(hover_listener(hover.clone()))
                    .on_any_mouse_down(crate::button::press_listener(hover))
                    .when(!quiet && !self.disabled, |el| el.tooltip(tooltip(name)))
                    .when_some(handler, |el, handler| {
                        el.on_click(move |_, window, cx| handler(i, window, cx))
                    })
                    .child(content(seg, color))
                    .into_any_element(),
            );
        }
        // The pill over the labels, with the accent copy of every label shifted back by the
        // pill's own offset: the copies stay on the real labels and only show inside it.
        let indicator = pill.map(|(x, w, _)| {
            div()
                .absolute()
                .left(m.px(x))
                .top(m.px(TRACK_PADDING))
                .w(m.px(w))
                .h(m.px(SEGMENT_HEIGHT))
                .rounded(m.px(7.0))
                .overflow_hidden()
                .bg(t.workspace)
                // Overflow clips to the box, not its radius: the fill keeps the corners.
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(m.px(7.0))
                        .bg(t.accent_soft),
                )
                .children(self.segments.iter().enumerate().map(|(i, seg)| {
                    let (sx, sw) = layout.segments[i];
                    div()
                        .absolute()
                        .left(m.px(sx - x))
                        .top_0()
                        .w(m.px(sw))
                        .h(m.px(SEGMENT_HEIGHT))
                        .child(content(seg, t.accent))
                }))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(m.px(7.0))
                        .border(m.border(1.0))
                        .border_color(t.accent_border),
                )
        });
        let keys = focus.clone();
        div()
            .automation_id(self.id.clone())
            .accessible_role(gpui::Role::Group)
            .when_some(self.label.clone(), |el, label| el.accessible_name(label))
            .relative()
            .flex_none()
            .w(m.px(layout.width + 2.0))
            .h(m.px(TRACK_HEIGHT))
            .rounded(m.px(9.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .bg(t.workspace)
            .text_size(m.px(LABEL_SIZE))
            .line_height(m.px(line))
            .font_weight(css_weight(LABEL_WEIGHT))
            .when(self.disabled, |el| el.opacity(0.5))
            .when_some(
                self.disabled_tooltip.clone().filter(|_| self.disabled),
                |el, text| el.tooltip(tooltip(text)),
            )
            .key_context(segmented_keys::CONTEXT)
            .on_action(steps::<segmented_keys::Previous>(&keys, -1))
            .on_action(steps::<segmented_keys::Next>(&keys, 1))
            .children(buttons)
            .children(indicator)
    }
}

/// A segment key that moves the focus `by` segments, wrapping around; with the focus on no
/// segment the key goes on.
fn steps<A: gpui::Action>(
    segments: &[gpui::FocusHandle],
    by: isize,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let segments = segments.to_vec();
    move |_, window, cx| {
        let Some(at) = segments.iter().position(|h| h.is_focused(window)) else {
            cx.propagate();
            return;
        };
        let next = (at as isize + by).rem_euclid(segments.len() as isize) as usize;
        window.focus(&segments[next], cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_measured_prototype() {
        // The prototype at 1600×900: labels of 50.53, 30.73 and 40.41 CSS px.
        let widths = [
            segment_width(50.53125, true),
            segment_width(30.734375, true),
            segment_width(40.40625, true),
        ];
        assert_eq!(widths, [90.53125, 70.734375, 80.40625]);
        let l = layout(&widths);
        assert_eq!(l.segments[0], (2.0, 90.53125));
        assert_eq!(l.segments[1], (94.53125, 70.734375));
        assert!((l.segments[2].0 - 167.2656).abs() < 1e-3 && l.segments[2].1 == 80.40625);
        // With the 1px border on each side: the measured 251.67px track.
        assert!((l.width + 2.0 - 251.6719).abs() < 1e-3);
        assert_eq!(layout(&[]).width, 4.0);
        assert_eq!(segment_width(30.0, false), 50.0);
    }

    fn indicator() -> Indicator {
        Indicator {
            x: Transition::new(0.0),
            width: Transition::new(0.0),
            selected: None,
            placed: false,
        }
    }

    #[test]
    fn the_pill_slides_continuously_and_retargets() {
        let (a, b, c) = (
            SharedString::from("a"),
            SharedString::from("b"),
            SharedString::from("c"),
        );
        let mut p = indicator();
        // The first placement does not animate.
        p.aim(&a, (2.0, 90.0), 0.0, false);
        assert_eq!(p.x.sample(0.0), 2.0);
        assert!(!p.x.animating(0.0));
        // A new selection slides over 420ms with the spring, without a jump.
        p.aim(&b, (94.0, 70.0), 100.0, false);
        let mut last = (2.0, 90.0);
        for frame in 0..=26 {
            let now = 100.0 + frame as f64 * 16.0;
            let (x, w) = (p.x.value(now), p.width.value(now));
            assert!(
                (x - last.0).abs() < 20.0 && (w - last.1).abs() < 6.0,
                "{frame}"
            );
            last = (x, w);
        }
        assert_eq!((p.x.value(520.0), p.width.value(520.0)), (94.0, 70.0));
        // The spring overshoots a little past the target.
        let peak = (0..42)
            .map(|f| p.x.value(100.0 + f as f64 * 10.0))
            .fold(0.0, f64::max);
        assert!(peak > 94.0 && peak < 104.0, "{peak}");
        // Interrupted mid-flight: it continues from where it is.
        p.aim(&c, (166.0, 80.0), 1000.0, false);
        let mid = p.x.value(1200.0);
        p.aim(&a, (2.0, 90.0), 1200.0, false);
        assert!((p.x.value(1200.0) - mid).abs() < 1e-9);
        assert!(p.x.animating(1300.0));
        // Reduced motion moves at once.
        p.aim(&b, (94.0, 70.0), 2000.0, true);
        assert_eq!((p.x.value(2000.0), p.width.value(2000.0)), (94.0, 70.0));
        assert!(!p.x.animating(2000.0));
        // The same segment moved by a layout change does not slide.
        p.aim(&b, (100.0, 70.0), 3000.0, false);
        assert_eq!(p.x.value(3000.0), 100.0);
    }
}
