//! The end of a pointer gesture: the release (a commit, a transfer, a placement again in a
//! stack whose moves are placed at release, an insertion from outside the board or a drop
//! on one of the consumer's targets), a cancel, and the flight of the released picture.
use geppui::Rect;
use geppui_board::Refusal;

use super::{BoardView, Flown, Scene};
use crate::announce::Announcement;
use crate::drag::{Drag, DragKind, Flight, Landing};
use crate::geometry::{area_under, content_point, zone_at};
use crate::targets::Held;
use crate::{BoardEvent, BoardModel, WidgetFrame};

impl<A: Copy + PartialEq> BoardView<A> {
    /// The left button came up at `pos`: a gesture over one of the consumer's targets drops
    /// there; otherwise a move lands in the area under it (another area, or its own when it
    /// [places at release](BoardModel::places_at_release), transfers; else it commits), a
    /// resize commits, and a drag from outside the board is inserted into the drop zone
    /// under it. A short click on a grip is a click. The picture flies to its landing or
    /// back.
    pub fn release(
        &mut self,
        pos: (f32, f32),
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let Some(mut g) = self.drag.take() else {
            return Vec::new();
        };
        g.release_at(pos);
        self.zones.clear();
        self.insertion = None;
        if !g.lifted {
            return if g.handle && g.kind == DragKind::Move {
                vec![BoardEvent::Clicked { id: g.id }]
            } else {
                Vec::new()
            };
        }
        if !g.resizing()
            && let Some((target, _)) = g.target.clone()
        {
            return self.drop_on_target(g, target, scene, model);
        }
        if let DragKind::External(key) = g.kind.clone() {
            return self.insert(g, key, scene, model);
        }
        let Some(area) = g.area else {
            return Vec::new();
        };
        let id = g.id.clone();
        let result = match &g.kind {
            DragKind::Move => {
                let keys = scene.areas.iter().map(|a| a.key);
                let to = area_under(g.pointer, keys, |a| scene.port(a))
                    .filter(|a| *a != area || model.places_at_release(*a));
                match to {
                    Some(to) => {
                        let at = content_point(scene.port(to), scene.scroll(to), g.pointer);
                        let before = Self::window_frames(scene, &model.frames());
                        let result = model.transfer(to, at).map(|()| Some(to));
                        let after = Self::window_frames(scene, &model.frames());
                        self.flips = crate::flips_between(
                            &before,
                            &after,
                            scene.now,
                            scene.reduced,
                            Some(&id),
                            &self.motion,
                        );
                        result
                    }
                    None => model.commit().map(|()| None),
                }
            }
            _ => model.commit().map(|()| None),
        };
        let frames = model.frames();
        self.blocked = (result.is_err() && !g.resizing()).then(|| id.clone());
        let settled = frames.iter().find(|f| f.id == id);
        self.announcement = match (&result, settled) {
            (Ok(Some(to)), Some(f)) if *to != area => Some(Announcement::Transferred {
                widget: id.clone(),
                area: *to,
                rect: f.rect,
            }),
            (Ok(_), Some(f)) => Some(settled_announcement(&g.kind, f)),
            (Ok(_), None) => None,
            (Err(refusal), _) => Some(Announcement::Refused {
                widget: id.clone(),
                refusal: refusal.clone(),
            }),
        };
        if g.kind == DragKind::Move {
            let landing = result
                .is_ok()
                .then(|| landed(&id, scene, &frames))
                .flatten();
            self.fly(&g, landing, scene);
        }
        vec![match result {
            Ok(Some(to)) => BoardEvent::Transferred { id, to },
            Ok(None) => BoardEvent::Committed { id },
            Err(refusal) => BoardEvent::Refused { id, refusal },
        }]
    }

    /// A drag from outside the board released over no target: inserted into the drop zone
    /// under the pointer, or refused when there is none.
    fn insert(
        &mut self,
        g: Drag<A>,
        key: String,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let before: Vec<String> = model.frames().into_iter().map(|f| f.id).collect();
        let to = zone_at(g.pointer, &g.zones, |a| scene.port(a));
        let result = match to {
            Some(to) => {
                let at = content_point(scene.port(to), scene.scroll(to), g.pointer);
                model.insert(&key, to, at).map(|()| to)
            }
            None => {
                model.cancel();
                Err(Refusal::UnknownArea)
            }
        };
        let frames = model.frames();
        let placed = match &g.stands_for {
            Some(id) => frames.iter().find(|f| f.id == *id),
            None => frames.iter().find(|f| !before.contains(&f.id)),
        };
        let landing = match (&result, placed) {
            (Ok(_), Some(f)) => {
                self.announcement = Some(Announcement::Added {
                    widget: f.id.clone(),
                    area: f.area,
                    rect: f.rect,
                });
                landed(&f.id, scene, &frames)
            }
            (Ok(_), None) => None,
            (Err(refusal), _) => {
                self.announcement = Some(Announcement::Refused {
                    widget: key.clone(),
                    refusal: refusal.clone(),
                });
                None
            }
        };
        self.fly(&g, landing, scene);
        vec![match result {
            Ok(to) => BoardEvent::Inserted { key, to },
            Err(refusal) => BoardEvent::Refused { id: key, refusal },
        }]
    }

    /// A gesture released over the consumer's `target`: a move is closed without a change
    /// first, then the model drops the widget there.
    fn drop_on_target(
        &mut self,
        g: Drag<A>,
        target: String,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        if !g.external() {
            model.cancel();
        }
        let ids: Vec<String> = model.frames().into_iter().map(|f| f.id).collect();
        let before = Self::window_frames(scene, &model.frames());
        let held = Held {
            id: &g.id,
            area: g.area,
            kind: &g.kind,
        };
        let result = model.drop_on(&target, &held);
        let frames = model.frames();
        let after = Self::window_frames(scene, &frames);
        let id = g.id.clone();
        self.flips = crate::flips_between(
            &before,
            &after,
            scene.now,
            scene.reduced,
            None,
            &self.motion,
        );
        // The widget that lands: the moved one, the one an external drag stands for, or the
        // one it added.
        let placed = match (&g.kind, &g.stands_for) {
            (DragKind::External(_), Some(w)) => Some(w.clone()),
            (DragKind::External(_), None) => frames
                .iter()
                .find(|f| !ids.contains(&f.id))
                .map(|f| f.id.clone()),
            _ => Some(id.clone()),
        };
        let landing = match &result {
            Ok(()) => {
                self.announcement = Some(Announcement::Dropped {
                    widget: placed.clone().unwrap_or_else(|| id.clone()),
                    target: target.clone(),
                });
                placed.and_then(|w| landed(&w, scene, &frames))
            }
            Err(refusal) => {
                self.announcement = Some(Announcement::Refused {
                    widget: id.clone(),
                    refusal: refusal.clone(),
                });
                None
            }
        };
        self.fly(&g, landing, scene);
        vec![match result {
            Ok(()) => BoardEvent::Dropped { id, target },
            Err(refusal) => BoardEvent::Refused { id, refusal },
        }]
    }

    /// Ends a gesture without a drop (Escape, a lost button, a change of the areas, leaving
    /// edit mode), and a keyboard gesture in progress: the scene at pickup returns and a
    /// lifted picture flies back.
    pub fn cancel(
        &mut self,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let mut events = self.cancel_keys(model);
        self.drop_keys();
        let Some(g) = self.drag.take() else {
            return events;
        };
        self.zones.clear();
        self.insertion = None;
        if !g.lifted {
            return events;
        }
        model.cancel();
        self.blocked = None;
        if !g.resizing() {
            self.fly(&g, None, scene);
        }
        self.announcement = Some(Announcement::Cancelled {
            widget: g.stands_for.clone().unwrap_or_else(|| g.id.clone()),
        });
        events.push(BoardEvent::Cancelled { id: g.id });
        events
    }

    /// The flight of a released picture: to its landing, or back. A refused or cancelled
    /// drag from outside the board shrinks into its source unless it stands for a placed
    /// widget, which it flies back to.
    fn fly(&mut self, g: &Drag<A>, landing: Option<(Landing, A)>, scene: &Scene<A>) {
        if scene.reduced {
            return;
        }
        let (landing, area) = match landing {
            Some((landing, area)) => (landing, Some(area)),
            None if g.external() && g.stands_for.is_none() => {
                (Landing::Shrink { into: g.source }, None)
            }
            None => (
                Landing::Back {
                    widget: Some(g.stands_for.clone().unwrap_or_else(|| g.id.clone())),
                    rect: g.origin,
                },
                g.area,
            ),
        };
        let shown = Flown {
            shows: g.id.clone(),
            external: g.external(),
            area,
        };
        self.flight = Some(Flight::fly(
            g.picture(scene.now, scene.reduced),
            landing,
            shown,
            scene.now,
            &self.motion,
        ));
    }
}

/// The announcement of a widget committed where it is: a move or a resize.
pub(super) fn settled_announcement<A: Copy>(
    kind: &DragKind,
    f: &WidgetFrame<A>,
) -> Announcement<A> {
    let (widget, area, rect) = (f.id.clone(), f.area, f.rect);
    match kind {
        DragKind::Resize(_) => Announcement::Resized { widget, area, rect },
        _ => Announcement::Moved { widget, area, rect },
    }
}

/// Where the picture of `id` lands: its window rectangle now and its area.
fn landed<A: Copy + PartialEq>(
    id: &str,
    scene: &Scene<A>,
    frames: &[WidgetFrame<A>],
) -> Option<(Landing, A)> {
    let f = frames.iter().find(|f| f.id == id)?;
    let rect: Rect = scene.window_rect(f);
    Some((
        Landing::Accepted {
            widget: f.id.clone(),
            rect,
        },
        f.area,
    ))
}
