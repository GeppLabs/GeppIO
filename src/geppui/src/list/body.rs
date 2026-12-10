//! The element that lays out and paints the shown rows: it picks them at prepaint from the
//! scroll position and the row index, builds them through the provider in one call, and
//! takes the wheel and the pointer.
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, DispatchPhase, Element, ElementId,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Role, ScrollEvent, SharedString, Style,
    Styled, Window, div, point, prelude::FluentBuilder, px, relative, size,
};

use super::keys::{Move, Shared};
use super::{Input, OVERSCAN, RowHeights, RowState};
use crate::{Accessible, AutomationId, metrics};

/// The shown rows of a list.
pub(crate) struct ListBody {
    pub list: SharedString,
    pub shared: Shared,
    pub row_role: Role,
    pub activate_on_click: bool,
    pub input: Input,
    /// The cursor's row stays in view when the viewport shrinks
    /// ([`super::List::keep_cursor_in_view`]).
    pub keep_cursor: bool,
}

/// What prepaint hands to paint: the rows laid out, and the hitbox.
pub(crate) struct Laid {
    rows: Vec<AnyElement>,
    hitbox: Hitbox,
}

impl Element for ListBody {
    type RequestLayoutState = ();
    type PrepaintState = Laid;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            ..Style::default()
        };
        style.flex_basis = relative(0.0).into();
        style.min_size.width = px(0.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Laid {
        let m = metrics(window, cx);
        let scale = f32::from(m.px(1.0)).max(f32::EPSILON);
        let rows = self.shared.rows.clone();
        let focused = self.shared.focus.is_focused(window);
        let (states, first, visible_end, mode) = {
            let mut s = self.shared.state.0.borrow_mut();
            s.sync(rows.as_ref());
            s.bounds = bounds;
            s.scale = scale;
            let before = s.viewport;
            s.viewport = f64::from(f32::from(bounds.size.height) / scale);
            if self.keep_cursor && s.viewport < before {
                s.keep_cursor(before);
            }
            s.settle_scroll();
            let count = s.heights.count();
            let (first, end) = match s.heights.at(s.scroll) {
                Some(first) => {
                    let bottom = s.scroll + s.viewport;
                    let last = s.heights.at((bottom - 0.01).max(s.scroll)).unwrap_or(first);
                    (first, last + 1)
                }
                None => (0, 0),
            };
            let rendered = first.saturating_sub(OVERSCAN)..(end + OVERSCAN).min(count);
            let cursor = s.cursor.map(|(_, i)| i);
            let states: Vec<RowState> = rendered
                .clone()
                .map(|index| {
                    let key = rows.key(index);
                    RowState {
                        index,
                        key,
                        selected: s.selected.contains(&key),
                        cursor: cursor == Some(index),
                        focused,
                    }
                })
                .collect();
            s.visible = first..end;
            s.rendered = rendered;
            s.drawn.clear();
            s.drawn.extend(states.iter().map(|row| row.key));
            (states, first, end, s.mode)
        };
        let contents = if states.is_empty() {
            Vec::new()
        } else {
            rows.render(&states, window, cx)
        };
        let total = rows.count();
        let width = bounds.size.width;
        let mut laid = Vec::with_capacity(states.len());
        let mut changed = false;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (row, content) in states.iter().zip(contents) {
                let mut element = self.row(row, total, content, mode, m).into_any_element();
                let height = match mode {
                    RowHeights::Measured(_) => AvailableSpace::MinContent,
                    _ => {
                        let s = self.shared.state.0.borrow();
                        AvailableSpace::Definite(px(s.heights.height(row.index) as f32 * scale))
                    }
                };
                let measured = element.layout_as_root(
                    size(AvailableSpace::Definite(width), height),
                    window,
                    cx,
                );
                let top = {
                    let mut s = self.shared.state.0.borrow_mut();
                    if let RowHeights::Measured(estimate) = mode {
                        let css = f32::from(measured.height) / scale;
                        // A row at the estimate (within half a device pixel, so a fractional
                        // zoom's rounding counts as the estimate) is kept no more.
                        let css = if (css - estimate).abs() * scale < 0.5 {
                            s.measured.remove(&row.key);
                            estimate
                        } else {
                            s.measured.insert(row.key, (css, row.index));
                            css
                        };
                        let delta = s.heights.set(row.index, css);
                        if delta != 0.0 {
                            changed = true;
                            // A row above the viewport keeps the rows below it in place.
                            if row.index < first {
                                s.scroll += delta;
                            }
                        }
                    }
                    s.heights.top(row.index) - s.scroll
                };
                let origin = point(bounds.origin.x, bounds.origin.y + px(top as f32 * scale));
                element.prepaint_at(origin, window, cx);
                laid.push(element);
            }
        });
        {
            let mut s = self.shared.state.0.borrow_mut();
            let into = s.scroll - s.heights.top(first);
            s.anchor = states
                .iter()
                .find(|row| row.index == first)
                .map(|row| (row.key, first, into));
        }
        if changed {
            // Measured rows moved the ones after them: lay them out again at the next frame.
            window.request_animation_frame();
        }
        let _ = visible_end;
        Laid {
            rows: laid,
            hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        laid: &mut Laid,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Registered before the rows paint, so a control inside a row sees the pointer first.
        if self.input != Input::None {
            self.listen(bounds, &laid.hitbox, window);
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for row in &mut laid.rows {
                row.paint(window, cx);
            }
        });
    }
}

impl ListBody {
    /// The row's element around the provider's content: its id from its key, its role, name,
    /// description, selected state and place, and its height unless it is measured.
    fn row(
        &self,
        row: &RowState,
        total: usize,
        content: AnyElement,
        mode: RowHeights,
        m: crate::Metrics,
    ) -> impl IntoElement {
        let rows = &self.shared.rows;
        let a11y = rows.accessibility(row.index);
        let (position, size_of_set) = a11y.position.unwrap_or((row.index + 1, total));
        let height = match mode {
            RowHeights::Measured(_) => None,
            _ => Some(self.shared.state.0.borrow().heights.height(row.index) as f32),
        };
        div()
            .automation_id(SharedString::from(format!("{}-row-{}", self.list, row.key)))
            .accessible(self.row_role, rows.name(row.index))
            .when_some(rows.description(row.index), |el, description| {
                el.accessible_description(description)
            })
            .when(row.selected, |el| el.accessible_selected(true))
            .when(row.cursor, |el| el.accessible_active_descendant())
            .when_some(a11y.expanded, |el, expanded| {
                el.accessible_expanded(expanded)
            })
            .when_some(a11y.level, |el, level| el.accessible_level(level))
            .accessible_position(position, size_of_set)
            .w_full()
            // A row of a fixed height clips what its content would show past it.
            .when_some(height, |el, h| el.h(m.px(h)).overflow_hidden())
            .child(content)
    }

    /// The wheel scrolls; a press selects the row under the pointer (with Ctrl or Shift as
    /// the keys do), a double click (or a click, when asked) activates it, and the list takes
    /// the focus. When the rows changed since the last frame (a host change not drawn yet),
    /// the press acts on the row that frame drew under the pointer, found again by its key,
    /// and on none when that row went. A press on a row the cursor skips only takes the
    /// focus. An inert list takes the wheel alone.
    fn listen(&self, bounds: Bounds<Pixels>, hitbox: &Hitbox, window: &mut Window) {
        let line = window.line_height();
        let (shared, wheel) = (self.shared.clone(), hitbox.clone());
        window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !wheel.should_handle_scroll(window) {
                return;
            }
            let delta = f32::from(e.delta.pixel_delta(line).y);
            let moved = {
                let mut s = shared.state.0.borrow_mut();
                let before = s.scroll;
                let scale = f64::from(s.scale.max(f32::EPSILON));
                s.scroll = (s.scroll - f64::from(delta) / scale).clamp(0.0, s.max_scroll());
                s.scroll != before
            };
            if moved {
                cx.stop_propagation();
                shared.redraw(window, cx);
            }
        });
        if self.input != Input::All {
            return;
        }
        let (shared, press) = (self.shared.clone(), hitbox.clone());
        let on_click = self.activate_on_click;
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || e.button != MouseButton::Left
                || !press.is_hovered(window)
            {
                return;
            }
            let hit = {
                let s = shared.state.0.borrow();
                let y = f64::from(f32::from(e.position.y - bounds.origin.y) / s.scale) + s.scroll;
                let index = (y < s.heights.total()).then(|| s.heights.at(y)).flatten();
                index.map(|index| {
                    let drawn = index.checked_sub(s.rendered.start);
                    (
                        index,
                        drawn.and_then(|i| s.drawn.get(i).copied()),
                        s.revision,
                    )
                })
            };
            window.focus(&shared.focus, cx);
            let Some((index, drawn, synced)) = hit else {
                return;
            };
            let index = match drawn {
                Some(key) if synced != Some(shared.rows.revision()) => {
                    match shared.rows.index_of(key, index) {
                        Some(index) => index,
                        None => return,
                    }
                }
                _ => index,
            };
            if shared.rows.skips(index) {
                return;
            }
            let how = if e.modifiers.shift {
                Move::Extend
            } else if e.modifiers.control {
                Move::Toggle
            } else {
                Move::Select
            };
            shared.go(index, how, window, cx);
            // One click activates in that mode, a double click otherwise: never both.
            let activates = if on_click { 1 } else { 2 };
            if e.click_count == activates {
                shared.activate(index, window, cx);
            }
        });
    }
}
