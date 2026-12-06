//! Keyboard gestures of a [`BoardView`]. A held key is one gesture, as a pointer drag is
//! from press to release: its first step picks the widget up, every step (the key's
//! auto-repeat included) is one more frame solved from the scene at pickup, and
//! [`KeyInput::End`] (the key coming up, another key going down, the grip losing the
//! focus) commits it as one intention; Escape ([`KeyInput::Cancel`]) restores the scene at
//! pickup. A step that changes nothing emits nothing (the host draws nothing) and, while
//! the gesture has changed nothing, leaves the model's gesture closed, so a key that
//! changes nothing commits nothing. In a stack whose moves are placed at release, a move
//! goes from place to place showing the insertion line and is placed when the key comes
//! up.
use geppui::Rect;
use geppui_board::{Gesture, Pointer};

use super::release::settled_announcement;
use super::{BoardView, Scene};
use crate::announce::Announcement;
use crate::chrome::Press;
use crate::drag::DragKind;
use crate::keyboard::{FAR_STEPS, KeyInput, Places, reveal};
use crate::scroll::{ScrollDirection, scroll_to};
use crate::{BoardEvent, BoardModel, WidgetFrame};

/// The gesture a held key is making.
pub(super) struct Hold<A> {
    /// The widget.
    id: String,
    /// Its area.
    area: A,
    /// A move or a resize by one edge.
    kind: DragKind,
    /// Whether the model's gesture is open (only while the gesture changed something).
    picked: bool,
    /// The travel of the last step that changed the scene.
    travel: (f64, f64),
    /// The scene at pickup.
    before: Vec<WidgetFrame<A>>,
    /// The widget's rectangle after the last step that changed it.
    rect: Rect,
    /// In a stack placed at release: its places and the place the widget goes to.
    stack: Option<(Places, usize)>,
    /// Escape cancelled it: steps wait for the key to come up.
    cancelled: bool,
}

impl<A: Copy + PartialEq> BoardView<A> {
    /// A key of the focused grip of `press.id` ([`crate::KeyboardChrome::on_key`]).
    /// `None` when the board does not take it (an Escape with no keyboard gesture: pass the
    /// key on); otherwise what happened, empty when nothing changed (nothing to draw).
    pub fn key(
        &mut self,
        press: &Press,
        input: KeyInput,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Option<Vec<BoardEvent<A>>> {
        match input {
            KeyInput::End => Some(self.end_keys(scene, model)),
            KeyInput::Cancel if self.keys.is_some() => Some(self.cancel_keys(model)),
            KeyInput::Cancel => None,
            KeyInput::Step { x, y, far } => Some(self.step(press, (x, y), far, scene, model)),
        }
    }

    /// Whether a keyboard gesture is in progress, and on which widget.
    pub fn keys_on(&self) -> Option<&str> {
        self.keys.as_ref().map(|h| h.id.as_str())
    }

    fn step(
        &mut self,
        press: &Press,
        (x, y): (f64, f64),
        far: bool,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        if !self.editing || self.drag.is_some() || self.flight.is_some() {
            return Vec::new();
        }
        if matches!(press.kind, DragKind::External(_)) {
            return Vec::new();
        }
        let mut events = Vec::new();
        if self
            .keys
            .as_ref()
            .is_some_and(|h| h.id != press.id || h.kind != press.kind)
        {
            events = self.end_keys(scene, model);
        }
        if self.keys.as_ref().is_some_and(|h| h.cancelled) {
            return events;
        }
        if self.keys.is_none() {
            let before = model.frames();
            let Some(f) = before.iter().find(|f| f.id == press.id).cloned() else {
                return events;
            };
            let stack = match (&press.kind, scene.area(f.area)) {
                (DragKind::Move, Some(area)) if model.places_at_release(f.area) => {
                    let others: Vec<Rect> = before
                        .iter()
                        .filter(|o| o.area == f.area && o.id != f.id)
                        .map(|o| o.rect)
                        .collect();
                    Places::of(area.arrangement, f.rect, &others).map(|p| {
                        let own = p.own;
                        (p, own)
                    })
                }
                _ => None,
            };
            self.keys = Some(Hold {
                id: f.id.clone(),
                area: f.area,
                kind: press.kind.clone(),
                picked: false,
                travel: (0.0, 0.0),
                before,
                rect: f.rect,
                stack,
                cancelled: false,
            });
        }
        let Some(area) = self.keys.as_ref().map(|h| h.area) else {
            return events;
        };
        let step = scene.area(area).map_or(1.0, |a| a.step) * if far { FAR_STEPS } else { 1.0 };
        let changed = if self.keys.as_ref().is_some_and(|h| h.stack.is_some()) {
            self.step_place((x, y), if far { FAR_STEPS } else { 1.0 }, model)
        } else {
            self.step_offset((x * step, y * step), scene, model)
        };
        match changed {
            Ok(true) => {
                self.announcement = None;
                if let Some(h) = &self.keys {
                    events.push(BoardEvent::Preview {
                        id: h.id.clone(),
                        blocked: false,
                    });
                }
            }
            Ok(false) => {}
            Err(refused) => events.push(refused),
        }
        events
    }

    /// Opens the model's gesture for the hold, if it is not open yet.
    fn pick(&mut self, model: &mut impl BoardModel<A>) -> Result<(), BoardEvent<A>> {
        let Some(h) = self.keys.as_mut() else {
            return Ok(());
        };
        if h.picked {
            return Ok(());
        }
        match model.pick_up(&h.id, h.area, gesture(&h.kind)) {
            Ok(_) => {
                h.picked = true;
                Ok(())
            }
            Err(refusal) => {
                let id = h.id.clone();
                self.keys = None;
                self.announcement = Some(Announcement::Refused {
                    widget: id.clone(),
                    refusal: refusal.clone(),
                });
                Err(BoardEvent::Refused { id, refusal })
            }
        }
    }

    /// One step of `(dx, dy)` CSS px of a move or a resize solved by the model from the
    /// scene at pickup. Whether the step changed the widget.
    fn step_offset(
        &mut self,
        (dx, dy): (f64, f64),
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Result<bool, BoardEvent<A>> {
        if dx == 0.0 && dy == 0.0 {
            return Ok(false);
        }
        self.pick(model)?;
        let Some(h) = self.keys.as_mut() else {
            return Ok(false);
        };
        let travel = (h.travel.0 + dx, h.travel.1 + dy);
        let pointer = Pointer {
            dx: travel.0,
            dy: travel.1,
            over_origin: false,
        };
        let solved = model.preview(&h.id, h.area, gesture(&h.kind), pointer);
        let frames = model.frames();
        let rect = frames.iter().find(|f| f.id == h.id).map(|f| f.rect);
        let changed = solved.is_some_and(|p| !p.blocked) && rect.is_some_and(|r| r != h.rect);
        if changed {
            h.travel = travel;
            if let Some(rect) = rect {
                h.rect = rect;
                reveal_in(scene, h.area, rect);
            }
        }
        // Back where it started (or never moved): the model's gesture closes until a step
        // changes something.
        if frames == h.before {
            model.cancel();
            h.picked = false;
            h.travel = (0.0, 0.0);
            h.rect = frames
                .iter()
                .find(|f| f.id == h.id)
                .map_or(h.rect, |f| f.rect);
        }
        Ok(changed)
    }

    /// One step of a move in a stack placed at release: `by` places along the stack, shown
    /// by the insertion line. Whether the place changed.
    fn step_place(
        &mut self,
        (x, y): (f64, f64),
        by: f64,
        model: &mut impl BoardModel<A>,
    ) -> Result<bool, BoardEvent<A>> {
        let Some((at, next, own)) = self.keys.as_ref().and_then(|h| {
            let (places, at) = h.stack.as_ref()?;
            let along = places.along(x, y);
            Some((*at, places.next(*at, along * by), places.own))
        }) else {
            return Ok(false);
        };
        if next == at {
            return Ok(false);
        }
        if next != own {
            self.pick(model)?;
        }
        let Some(h) = self.keys.as_mut() else {
            return Ok(false);
        };
        if let Some((places, place)) = &mut h.stack {
            *place = next;
            let probe = places.probe(next, (h.rect.x as f64, h.rect.y as f64));
            self.insertion = (next != own)
                .then(|| model.insertion(h.area, probe))
                .flatten()
                .map(|line| (h.area, line as f32));
        }
        if next == own && h.picked {
            model.cancel();
            h.picked = false;
        }
        Ok(true)
    }

    /// Ends the gesture the keys are making ([`KeyInput::End`]): one intention when it
    /// changed the scene, nothing otherwise.
    pub fn end_keys(
        &mut self,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let Some(h) = self.keys.take() else {
            return Vec::new();
        };
        self.insertion = None;
        if h.cancelled || !h.picked {
            return Vec::new();
        }
        let id = h.id.clone();
        let result = match &h.stack {
            Some((places, place)) => {
                let probe = places.probe(*place, (h.rect.x as f64, h.rect.y as f64));
                let before = Self::window_frames(scene, &model.frames());
                let result = model.transfer(h.area, probe);
                let after = Self::window_frames(scene, &model.frames());
                self.flips = crate::flips_between(
                    &before,
                    &after,
                    scene.now,
                    scene.reduced,
                    None,
                    &self.motion,
                );
                result.map(|()| Some(h.area))
            }
            None => {
                if model.frames() == h.before {
                    model.cancel();
                    return Vec::new();
                }
                model.commit().map(|()| None)
            }
        };
        let frames = model.frames();
        self.announcement = match (&result, frames.iter().find(|f| f.id == id)) {
            (Ok(_), Some(f)) => Some(settled_announcement(&h.kind, f)),
            (Ok(_), None) => None,
            (Err(refusal), _) => Some(Announcement::Refused {
                widget: id.clone(),
                refusal: refusal.clone(),
            }),
        };
        vec![match result {
            Ok(Some(to)) => BoardEvent::Transferred { id, to },
            Ok(None) => BoardEvent::Committed { id },
            Err(refusal) => BoardEvent::Refused { id, refusal },
        }]
    }

    /// Escape on a keyboard gesture: the scene at pickup returns, and the held key's further
    /// steps wait for it to come up.
    pub(super) fn cancel_keys(&mut self, model: &mut impl BoardModel<A>) -> Vec<BoardEvent<A>> {
        let Some(h) = self.keys.as_mut() else {
            return Vec::new();
        };
        if h.cancelled {
            return Vec::new();
        }
        h.cancelled = true;
        self.insertion = None;
        if !h.picked {
            return Vec::new();
        }
        h.picked = false;
        model.cancel();
        let id = h.id.clone();
        self.announcement = Some(Announcement::Cancelled { widget: id.clone() });
        vec![BoardEvent::Cancelled { id }]
    }

    /// Forgets the keyboard gesture after a cancel that no key-up follows (a window blur,
    /// leaving edit mode).
    pub(super) fn drop_keys(&mut self) {
        self.keys = None;
    }
}

/// The model gesture of a keyboard gesture's kind.
fn gesture(kind: &DragKind) -> Gesture {
    match kind {
        DragKind::Resize(d) => Gesture::Resize(*d),
        _ => Gesture::Move,
    }
}

/// Scrolls `area` to reveal `rect` (its content coordinates).
fn reveal_in<A: Copy + PartialEq>(scene: &Scene<A>, area: A, rect: Rect) {
    let Some(view) = scene.area(area) else {
        return;
    };
    let Some(handle) = &view.handle else {
        return;
    };
    let scroll = view.scroll(scene.m);
    let (x, y) = reveal(rect, scroll, (view.port.w, view.port.h));
    if view.edge_x.is_some() && x != scroll.0 {
        scroll_to(handle, ScrollDirection::Horizontal, x, scene.m);
    }
    if view.edge_y.is_some() && y != scroll.1 {
        scroll_to(handle, ScrollDirection::Vertical, y, scene.m);
    }
}
