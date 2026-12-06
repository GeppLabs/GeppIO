//! What a [`BoardView`] draws: each frame of an area as a positioned box with its automation
//! id, the consumer's content and frame, and the edit chrome in edit mode; and the overlays
//! under and over the consumer's own layers while a gesture or a flight runs.
use geppui::AutomationId;
use gpui::{AnyElement, App, Div, IntoElement, ParentElement, Stateful, Styled, Window};

use super::{BoardView, Overlays, Scene};
use crate::WidgetFrame;
use crate::chrome::{self, Chrome};
use crate::content::{FrameState, Place, Shown, WidgetContent};
use crate::drag::{DragKind, flipped};
use crate::geometry::{to_content, to_window};
use crate::render;

impl<A: Copy + PartialEq> BoardView<A> {
    /// The frames of `area` among `frames` (the model's), as the board draws them now: in
    /// content coordinates following a running FLIP, hidden while a picture or a flight
    /// stands for them, with their state (the grip holding the focus included) and entering
    /// offset.
    pub fn shown(
        &self,
        area: A,
        scene: &Scene<A>,
        frames: &[WidgetFrame<A>],
        window: &Window,
        cx: &App,
    ) -> Vec<Shown<A>> {
        let focused = geppui::focus::focused(window, cx);
        frames
            .iter()
            .filter(|f| f.area == area)
            .map(|f| self.shown_frame(f, scene, focused.as_deref()))
            .collect()
    }

    fn shown_frame(&self, f: &WidgetFrame<A>, scene: &Scene<A>, focused: Option<&str>) -> Shown<A> {
        let port = scene.port(f.area);
        let scroll = scene.scroll(f.area);
        let live = to_window(port, scroll, f.rect);
        let rect = to_content(port, scroll, flipped(&self.flips, &f.id, live, scene.now));
        let held = self.drag.as_ref().is_some_and(|g| {
            g.lifted
                && match g.kind {
                    DragKind::Move => g.id == f.id,
                    DragKind::External(_) => g.stands_for.as_deref() == Some(f.id.as_str()),
                    DragKind::Resize(_) => false,
                }
        });
        let flying = self
            .flight
            .as_ref()
            .is_some_and(|fl| fl.widget.as_deref() == Some(f.id.as_str()));
        let state = FrameState {
            editing: self.editing,
            selected: self.editing && self.selected.as_deref() == Some(f.id.as_str()),
            blocked: self.editing && self.blocked.as_deref() == Some(f.id.as_str()),
            hidden: held || flying,
            focused: self.editing && focused.is_some_and(|c| c == self.ids.grip(&f.id).as_ref()),
        };
        Shown {
            id: f.id.clone(),
            external: false,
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
    /// holding `body` (the consumer's frame sized to the rectangle, and any control of its
    /// own drawn under the chrome) and, in edit mode, `chrome`; a keyboard gesture of the
    /// chrome's grip also ends when the grip loses the focus. The consumer may add controls
    /// drawn over the chrome and listeners to the box.
    pub fn frame_element(
        &self,
        shown: &Shown<A>,
        body: impl IntoIterator<Item = AnyElement>,
        chrome: Option<Chrome>,
        scene: &Scene<A>,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let mut el = render::frame_box(
            scene.m,
            shown.rect,
            self.ids.group(&shown.id),
            shown.entering,
            shown.state.hidden,
        )
        .automation_id(self.ids.frame(&shown.id))
        .children(body);
        if self.editing
            && let Some(c) = chrome
        {
            let t = geppui::theme(cx);
            let watch = Some(&self.watch);
            el = el.children(chrome::build(&self.ids, c, watch, scene.m, &t, window, cx));
        }
        el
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
        self.shown(area, scene, frames, window, cx)
            .into_iter()
            .map(|shown| {
                let inner = content.content(&shown, window, cx);
                let body = content.frame(&shown, inner, window, cx);
                let chrome = if self.editing {
                    content.chrome(&shown)
                } else {
                    None
                };
                self.frame_element(&shown, [body], chrome, scene, window, cx)
                    .into_any_element()
            })
            .collect()
    }

    /// The widgets drawn above the areas now, in paint order: the picture a move or a drag
    /// from outside the board holds (window coordinates), then a flight.
    pub fn floating(&self, scene: &Scene<A>) -> Vec<Shown<A>> {
        let state = FrameState {
            editing: self.editing,
            ..FrameState::default()
        };
        let picture = self
            .drag
            .as_ref()
            .filter(|g| g.lifted && !g.resizing())
            .map(|g| Shown {
                id: g.id.clone(),
                external: g.external(),
                area: g.area,
                rect: g.picture(scene.now, scene.reduced),
                place: Place::Picture,
                state,
                entering: None,
            });
        let flight = self.flight.as_ref().map(|f| Shown {
            id: f.data.shows.clone(),
            external: f.data.external,
            area: f.data.area,
            rect: f.rect(scene.now),
            place: Place::Flight,
            state,
            entering: None,
        });
        picture.into_iter().chain(flight).collect()
    }

    /// The overlays: under the consumer's own layers above the areas, the origin
    /// placeholder, drop zones, guides (named [`crate::BoardIds::guide`]) and a stack's
    /// insertion line; over everything, the picture with its label (`label` names the
    /// gesture) and the flight, each showing `content`'s widget in its frame at the
    /// picture's size. A spacing guide reads its measure from `geppui::Labels`.
    pub fn overlays(
        &mut self,
        scene: &Scene<A>,
        viewport: (f32, f32),
        label: Option<&str>,
        content: &mut impl WidgetContent<A>,
        window: &mut Window,
        cx: &mut App,
    ) -> Overlays {
        let (m, now) = (scene.m, scene.now);
        let t = geppui::theme(cx);
        let mut out = Overlays::default();
        if let Some(g) = self.drag.as_ref() {
            if g.lifted && g.kind == DragKind::Move {
                out.under
                    .push(render::origin(m, &t, g.origin).into_any_element());
            }
            if g.lifted && !g.resizing() {
                for a in g.zones.clone() {
                    let over = self.zones.sample(a, now);
                    let zone = render::drop_zone(m, &t, scene.port(a), over);
                    out.under.push(zone.into_any_element());
                }
            }
        }
        if let Some(g) = self.drag.as_ref()
            && let Some(area) = g.area
        {
            let labels = geppui::labels(cx);
            for (i, gd) in render::guides_in(scene.port(area), &g.guides)
                .iter()
                .enumerate()
            {
                let guide = render::guide(m, &t, labels, gd).automation_id(self.ids.guide(i + 1));
                out.under.push(guide.into_any_element());
            }
        }
        if let Some((area, line)) = self.insertion {
            let (port, scroll) = (scene.port(area), scene.scroll(area));
            let el = render::insertion_line(m, &t, port, line, scroll.1);
            out.under.push(el.into_any_element());
        }
        for shown in self.floating(scene) {
            let inner = content.content(&shown, window, cx);
            let body = content.frame(&shown, inner, window, cx);
            match shown.place {
                Place::Picture => {
                    out.over
                        .push(render::picture(m, &t, shown.rect, body, false).into_any_element());
                    if let (Some(text), Some(g)) = (label, &self.drag) {
                        let el = render::label(m, &t, g.pointer, viewport, text);
                        out.over.push(el.into_any_element());
                    }
                }
                _ => {
                    let mut el = render::picture(m, &t, shown.rect, body, true);
                    if let Some(o) = self.flight.as_ref().and_then(|f| f.opacity(now)) {
                        el = el.opacity(o);
                    }
                    out.over.push(el.into_any_element());
                }
            }
        }
        out
    }
}
