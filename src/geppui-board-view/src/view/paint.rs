//! What a [`BoardView`] draws: each frame of an area as a positioned box with its automation
//! id, the consumer's content and frame, and the edit chrome in edit mode; and the overlays
//! above the areas while a gesture or a flight runs.
use geppui::{AutomationId, Rect};
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, Window};

use super::{BoardView, Scene};
use crate::WidgetFrame;
use crate::content::{FrameState, Place, Shown, WidgetContent};
use crate::drag::{DragKind, flipped};
use crate::geometry::{to_content, to_window};
use crate::render::{self, Chrome};

impl<A: Copy + PartialEq> BoardView<A> {
    /// The frames of `area` among `frames` (the model's), as the board draws them now: in
    /// content coordinates following a running FLIP, hidden while a picture or a flight
    /// stands for them, with their state and entering offset.
    pub fn shown(&self, area: A, scene: &Scene<A>, frames: &[WidgetFrame<A>]) -> Vec<Shown<A>> {
        frames
            .iter()
            .filter(|f| f.area == area)
            .map(|f| self.shown_frame(f, scene))
            .collect()
    }

    fn shown_frame(&self, f: &WidgetFrame<A>, scene: &Scene<A>) -> Shown<A> {
        let port = scene.port(f.area);
        let scroll = scene.scroll(f.area);
        let live = to_window(port, scroll, f.rect);
        let rect = to_content(port, scroll, flipped(&self.flips, &f.id, live, scene.now));
        let held = self
            .drag
            .as_ref()
            .is_some_and(|g| g.lifted && g.kind == DragKind::Move && g.id == f.id);
        let flying = self
            .flight
            .as_ref()
            .is_some_and(|fl| fl.widget.as_deref() == Some(f.id.as_str()));
        let state = FrameState {
            editing: self.editing,
            selected: self.editing && self.selected.as_deref() == Some(f.id.as_str()),
            blocked: self.editing && self.blocked.as_deref() == Some(f.id.as_str()),
            hidden: held || flying,
        };
        Shown {
            id: f.id.clone(),
            area: Some(f.area),
            rect,
            place: Place::Board,
            state,
            entering: self
                .entering
                .as_ref()
                .and_then(|e| e.offset(&f.id, scene.now)),
        }
    }

    /// The box of one frame on the board inside its area's port element: positioned at
    /// `shown.rect`, named by its automation id ([`crate::BoardIds::frame`]) and hover group,
    /// holding `body` (the consumer's frame, sized to the rectangle) and, in edit mode,
    /// `chrome`.
    pub fn frame_element(
        &self,
        shown: &Shown<A>,
        body: AnyElement,
        chrome: Option<Chrome>,
        scene: &Scene<A>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mut el = render::frame_box(
            scene.m,
            shown.rect,
            self.ids.group(&shown.id),
            shown.entering,
            shown.state.hidden,
        )
        .automation_id(self.ids.frame(&shown.id))
        .child(body);
        if self.editing
            && let Some(c) = chrome
        {
            let t = geppui::theme(cx);
            el = el.children(render::chrome_with(&self.ids, c, scene.m, &t, window, cx));
        }
        el.into_any_element()
    }

    /// Every frame of `area`, drawn with `content`'s widget content, frame and (in edit
    /// mode) chrome.
    pub fn frames(
        &self,
        area: A,
        scene: &Scene<A>,
        frames: &[WidgetFrame<A>],
        content: &mut impl WidgetContent<A>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        self.shown(area, scene, frames)
            .into_iter()
            .map(|shown| {
                let inner = content.content(&shown, window, cx);
                let body = content.frame(&shown, inner, window, cx);
                let chrome = if self.editing {
                    content.chrome(&shown)
                } else {
                    None
                };
                self.frame_element(&shown, body, chrome, scene, window, cx)
            })
            .collect()
    }

    /// The overlays above the areas, in paint order: the origin placeholder, drop zones,
    /// guides (named [`crate::BoardIds::guide`]), the picture with its label (`label`
    /// names the gesture) and the flight. A picture or a flight shows `content`'s widget
    /// in its frame, at the picture's size; a spacing guide reads its measure from
    /// `geppui::Labels`.
    pub fn overlays(
        &mut self,
        scene: &Scene<A>,
        viewport: (f32, f32),
        label: Option<&str>,
        content: &mut impl WidgetContent<A>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let (m, now) = (scene.m, scene.now);
        let t = geppui::theme(cx);
        let mut out = Vec::new();
        if let Some(g) = self.drag.clone() {
            if g.lifted && !g.resizing() {
                for a in &g.zones {
                    let over = self.zones.sample(*a, now);
                    out.push(render::drop_zone(m, &t, scene.port(*a), over).into_any_element());
                }
            }
            if let Some(area) = g.area {
                let labels = geppui::labels(cx);
                for (i, gd) in render::guides_in(scene.port(area), &g.guides)
                    .iter()
                    .enumerate()
                {
                    out.push(
                        render::guide(m, &t, labels, gd)
                            .automation_id(self.ids.guide(i + 1))
                            .into_any_element(),
                    );
                }
            }
            if g.lifted && g.kind == DragKind::Move {
                out.insert(0, render::origin(m, &t, g.origin).into_any_element());
            }
            if g.lifted && !g.resizing() {
                let r = g.picture(now, scene.reduced);
                let shown = Shown {
                    id: g.id.clone(),
                    area: g.area,
                    rect: r,
                    place: Place::Picture,
                    state: FrameState {
                        editing: self.editing,
                        ..FrameState::default()
                    },
                    entering: None,
                };
                let body = drawn(content, &shown, window, cx);
                out.push(render::picture(m, &t, r, body, false).into_any_element());
                if let Some(text) = label {
                    out.push(render::label(m, &t, g.pointer, viewport, text).into_any_element());
                }
            }
        }
        if let Some(f) = &self.flight {
            let r: Rect = f.rect(now);
            let shown = Shown {
                id: f.widget.clone().unwrap_or_default(),
                area: f.data,
                rect: r,
                place: Place::Flight,
                state: FrameState {
                    editing: self.editing,
                    ..FrameState::default()
                },
                entering: None,
            };
            let body = drawn(content, &shown, window, cx);
            let mut el = render::picture(m, &t, r, body, true);
            if let Some(o) = f.opacity(now) {
                el = el.opacity(o);
            }
            out.push(el.into_any_element());
        }
        out
    }
}

/// `shown`'s content inside the consumer's frame.
fn drawn<A>(
    content: &mut impl WidgetContent<A>,
    shown: &Shown<A>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let inner = content.content(shown, window, cx);
    content.frame(shown, inner, window, cx)
}
