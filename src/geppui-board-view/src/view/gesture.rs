//! The pointer gestures of a [`BoardView`]: a press, the pointer's moves and the frames
//! while it holds a widget (edge scroll), the release (a commit, a transfer or a drop on one
//! of the consumer's targets) and a cancel. Each completed gesture leaves its
//! [`Announcement`].
use geppui::Rect;
use geppui_board::Gesture;

use super::{BoardView, Scene};
use crate::announce::Announcement;
use crate::drag::{Drag, DragKind, Flight, Landing};
use crate::geometry::{area_under, content_point, zone_at};
use crate::render::Press;
use crate::scroll::{EdgeScroll, ScrollDirection, scroll_state, scroll_to};
use crate::targets::{Held, target_at};
use crate::{BoardEvent, BoardModel, WidgetFrame};

impl<A: Copy + PartialEq> BoardView<A> {
    fn window_frames(&self, scene: &Scene<A>, frames: &[WidgetFrame<A>]) -> Vec<(String, Rect)> {
        frames
            .iter()
            .map(|f| (f.id.clone(), scene.window_rect(f)))
            .collect()
    }

    /// Runs `action` (an intention outside a gesture, such as undo) and plays the FLIP of
    /// every frame it moved. Returns what `action` returned.
    pub fn flip<M: BoardModel<A>, R>(
        &mut self,
        scene: &Scene<A>,
        model: &mut M,
        action: impl FnOnce(&mut M) -> R,
    ) -> R {
        let before = self.window_frames(scene, &model.frames());
        let result = action(model);
        let after = self.window_frames(scene, &model.frames());
        self.flips = crate::flips_between(
            &before,
            &after,
            scene.now,
            scene.reduced,
            None,
            &self.motion,
        );
        result
    }

    /// A left-button press on a frame's chrome at `pos`. A resize picks up at once; a move
    /// waits for the lift distance. Nothing happens outside edit mode or while a gesture or
    /// a flight runs.
    pub fn press(
        &mut self,
        press: &Press,
        pos: (f32, f32),
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        if !self.editing || self.busy() {
            return Vec::new();
        }
        let Some(f) = model.frames().into_iter().find(|f| f.id == press.id) else {
            return Vec::new();
        };
        let scroll = scene.scroll(f.area);
        let mut drag = Drag::press(
            press.kind.clone(),
            press.id.clone(),
            Some(f.area),
            pos,
            scene.window_rect(&f),
            scroll,
            (),
        )
        .on_handle(press.handle)
        .with_motion(self.motion);
        self.selected = Some(press.id.clone());
        self.announcement = None;
        let mut events = Vec::new();
        match press.kind {
            DragKind::Resize(d) => match model.pick_up(&press.id, f.area, Gesture::Resize(d)) {
                Ok(_) => {
                    drag.lift(Vec::new(), scene.now);
                    events.push(BoardEvent::Started {
                        id: press.id.clone(),
                        gesture: Gesture::Resize(d),
                    });
                }
                Err(refusal) => {
                    return vec![BoardEvent::Refused {
                        id: press.id.clone(),
                        refusal,
                    }];
                }
            },
            DragKind::Move => {}
            DragKind::External(_) => return Vec::new(),
        }
        self.drag = Some(drag);
        events
    }

    /// The pointer moved to `pos`; `pressed` is whether the left button is still down (a
    /// release the window never saw cancels).
    pub fn pointer_move(
        &mut self,
        pos: (f32, f32),
        pressed: bool,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        if !pressed {
            return self.cancel(scene, model);
        }
        let Some(mut g) = self.drag.take() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        if g.track(pos) && g.kind == DragKind::Move {
            let Some(area) = g.area else {
                return events;
            };
            match model.pick_up(&g.id, area, Gesture::Move) {
                Ok(zones) => {
                    g.lift(zones, scene.now);
                    events.push(BoardEvent::Started {
                        id: g.id.clone(),
                        gesture: Gesture::Move,
                    });
                }
                Err(refusal) => {
                    events.push(BoardEvent::Refused { id: g.id, refusal });
                    return events;
                }
            }
        }
        if g.lifted {
            let over = zone_at(pos, &g.zones, |a| scene.port(a));
            let d = geppui::motion::reduce(self.motion.zone_ms, scene.reduced);
            self.zones.hover(over, d, self.motion.zone_easing);
            if !g.resizing() {
                g.target = target_under(&g, scene, model);
            }
            if let Some(area) = g.area {
                let pointer = g.pointer_frame(scene.scroll(area), over);
                match model.preview(&g.id, area, g.kind.gesture(), pointer) {
                    Some(p) => {
                        self.blocked = p.blocked.then(|| g.id.clone());
                        events.push(BoardEvent::Preview {
                            id: g.id.clone(),
                            blocked: p.blocked,
                        });
                        g.guides = p.guides;
                    }
                    None => g.guides.clear(),
                }
            }
        }
        self.drag = Some(g);
        events
    }

    /// Per frame while a gesture holds a widget: scrolls the area under a move (or a
    /// resize's own area along its axis) near its edges, then solves the frame again.
    /// Returns the events and whether it scrolled (keep requesting frames while it does).
    pub fn tick(
        &mut self,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> (Vec<BoardEvent<A>>, bool) {
        let Some(g) = self.drag.as_ref().filter(|g| g.lifted) else {
            return (Vec::new(), false);
        };
        let target = if g.resizing() {
            g.area
        } else {
            self.zones.over()
        };
        let Some(area) = target.and_then(|k| scene.area(k)) else {
            return (Vec::new(), false);
        };
        let Some(handle) = &area.handle else {
            return (Vec::new(), false);
        };
        let (horizontal, vertical) = match &g.kind {
            DragKind::Resize(d) => (d.horizontal(), d.vertical()),
            _ => (true, true),
        };
        let r = area.container();
        let pointer = g.pointer;
        let (x, y) = pointer;
        let mut scrolled = false;
        let mut unscrolled = 0.0;
        let axes = [
            (
                ScrollDirection::Horizontal,
                area.edge_x.filter(|_| horizontal),
            ),
            (ScrollDirection::Vertical, area.edge_y.filter(|_| vertical)),
        ];
        for (axis, edge) in axes {
            let Some(edge) = edge else { continue };
            let (at, start, end, across) = match axis {
                ScrollDirection::Horizontal => (x, r.x, r.right(), y >= r.y && y <= r.bottom()),
                ScrollDirection::Vertical => (y, r.y, r.bottom(), x >= r.x && x <= r.right()),
            };
            let proportional = matches!(edge, EdgeScroll::Proportional { .. });
            let delta = edge.delta(at, start, end);
            if delta == 0.0
                || (proportional && !across)
                || (proportional && axis == ScrollDirection::Horizontal && !g.toward(delta))
            {
                continue;
            }
            let (current, _) = scroll_state(handle, axis, scene.m);
            let next = scroll_to(handle, axis, current + delta, scene.m);
            if (next - current).abs() > 0.01 {
                scrolled = true;
            }
            if proportional && axis == ScrollDirection::Horizontal {
                unscrolled = delta - (next - current);
            }
        }
        if unscrolled != 0.0
            && let Some(live) = &mut self.drag
        {
            live.extend(unscrolled, geppui_board::policy::MAX_COORDINATE as f32);
        }
        if !scrolled && unscrolled == 0.0 {
            return (Vec::new(), false);
        }
        (self.pointer_move(pointer, true, scene, model), scrolled)
    }

    /// The left button came up at `pos`: a move over one of the consumer's targets drops
    /// there, otherwise it lands in the area under it (another area transfers, its own area
    /// commits); a resize commits; a short click on a grip is a click. The picture flies to
    /// its landing or back.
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
        if !g.lifted {
            return if g.handle && g.kind == DragKind::Move {
                vec![BoardEvent::Clicked { id: g.id }]
            } else {
                Vec::new()
            };
        }
        let Some(area) = g.area else {
            return Vec::new();
        };
        if g.kind == DragKind::Move
            && let Some((target, _)) = g.target.clone()
        {
            return self.drop_on_target(g, target, scene, model);
        }
        let before = self.window_frames(scene, &model.frames());
        let id = g.id.clone();
        let result = match &g.kind {
            DragKind::Resize(_) => model.commit().map(|()| None),
            DragKind::Move => {
                let keys: Vec<A> = scene.areas.iter().map(|a| a.key).collect();
                match area_under(g.pointer, keys, |a| scene.port(a)).filter(|a| *a != area) {
                    Some(to) => {
                        let at = content_point(scene.port(to), scene.scroll(to), g.pointer);
                        model.transfer(to, at).map(|()| Some(to))
                    }
                    None => model.commit().map(|()| None),
                }
            }
            DragKind::External(_) => return Vec::new(),
        };
        let frames = model.frames();
        let after = self.window_frames(scene, &frames);
        if let Ok(Some(_)) = result {
            self.flips = crate::flips_between(
                &before,
                &after,
                scene.now,
                scene.reduced,
                Some(&id),
                &self.motion,
            );
        }
        self.blocked = (result.is_err() && !g.resizing()).then(|| id.clone());
        let settled = frames.iter().find(|f| f.id == id);
        self.announcement = match (&result, settled) {
            (Ok(Some(to)), Some(f)) => Some(Announcement::Transferred {
                widget: id.clone(),
                area: *to,
                rect: f.rect,
            }),
            (Ok(None), Some(f)) => Some(settled_announcement(&g.kind, f)),
            (Ok(_), None) => None,
            (Err(refusal), _) => Some(Announcement::Refused {
                widget: id.clone(),
                refusal: refusal.clone(),
            }),
        };
        if g.kind == DragKind::Move {
            let landing = result
                .is_ok()
                .then(|| landed(&id, &after, &frames))
                .flatten();
            self.fly(&g, landing, scene);
        }
        vec![match result {
            Ok(Some(to)) => BoardEvent::Transferred { id, to },
            Ok(None) => BoardEvent::Committed { id },
            Err(refusal) => BoardEvent::Refused { id, refusal },
        }]
    }

    /// A move released over the consumer's `target`: the move is closed without a change,
    /// then the model drops the widget there.
    fn drop_on_target(
        &mut self,
        g: Drag<A>,
        target: String,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        model.cancel();
        let before = self.window_frames(scene, &model.frames());
        let held = Held {
            id: &g.id,
            area: g.area,
            kind: &g.kind,
        };
        let result = model.drop_on(&target, &held);
        let frames = model.frames();
        let after = self.window_frames(scene, &frames);
        let id = g.id.clone();
        self.blocked = None;
        let landing = match &result {
            Ok(()) => {
                self.flips = crate::flips_between(
                    &before,
                    &after,
                    scene.now,
                    scene.reduced,
                    Some(&id),
                    &self.motion,
                );
                self.announcement = Some(Announcement::Dropped {
                    widget: id.clone(),
                    target: target.clone(),
                });
                landed(&id, &after, &frames)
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
    /// edit mode): the scene at pickup returns and a lifted move flies back.
    pub fn cancel(
        &mut self,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let Some(g) = self.drag.take() else {
            return Vec::new();
        };
        self.zones.clear();
        if !g.lifted {
            return Vec::new();
        }
        model.cancel();
        self.blocked = None;
        if g.kind == DragKind::Move {
            self.fly(&g, None, scene);
        }
        self.announcement = Some(Announcement::Cancelled {
            widget: g.id.clone(),
        });
        vec![BoardEvent::Cancelled { id: g.id }]
    }

    fn fly(&mut self, g: &Drag<A>, landing: Option<(Landing, A)>, scene: &Scene<A>) {
        if scene.reduced {
            return;
        }
        let (landing, area) = landing.map_or_else(
            || {
                (
                    Landing::Back {
                        widget: Some(g.id.clone()),
                        rect: g.origin,
                    },
                    g.area,
                )
            },
            |(landing, area)| (landing, Some(area)),
        );
        self.flight = Some(Flight::fly(
            g.picture(scene.now, scene.reduced),
            landing,
            area,
            scene.now,
            &self.motion,
        ));
    }
}

/// The drop target under a lifted move's pointer and whether it takes the widget: the
/// model is asked again only when the pointer enters another target.
fn target_under<A: Copy + PartialEq>(
    g: &Drag<A>,
    scene: &Scene<A>,
    model: &mut impl BoardModel<A>,
) -> Option<(String, bool)> {
    let keys = scene.areas.iter().map(|a| a.key);
    let area = area_under(g.pointer, keys, |a| scene.port(a))?;
    let targets = model.targets(area);
    let hit = target_at(g.pointer, scene.port(area), scene.scroll(area), &targets)?;
    if let Some((id, takes)) = &g.target
        && *id == hit.id
    {
        return Some((id.clone(), *takes));
    }
    let held = Held {
        id: &g.id,
        area: g.area,
        kind: &g.kind,
    };
    let takes = model.accepts(&hit.id, &held);
    Some((hit.id.clone(), takes))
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

/// Where the picture of `id` lands: its window rectangle among `after` and its area.
fn landed<A: Copy>(
    id: &str,
    after: &[(String, Rect)],
    frames: &[WidgetFrame<A>],
) -> Option<(Landing, A)> {
    let (widget, rect) = after.iter().find(|(w, _)| w == id)?;
    let area = frames.iter().find(|f| f.id == id)?.area;
    Some((
        Landing::Accepted {
            widget: widget.clone(),
            rect: *rect,
        },
        area,
    ))
}
