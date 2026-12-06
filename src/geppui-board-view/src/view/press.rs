//! A press on a frame's chrome or from outside the board (a catalog tile), and the pointer's
//! moves while it is held: the lift, the drop-zone hover, the drop target and the insertion
//! line under the pointer, and each preview frame.
use geppui::Rect;
use geppui_board::{BlockReason, Gesture, Refusal};

use super::{BoardView, Scene};
use crate::chrome::Press;
use crate::drag::{Drag, DragKind};
use crate::geometry::{content_point, zone_at};
use crate::targets::{Held, target_at};
use crate::{BoardEvent, BoardModel};

impl<A: Copy + PartialEq> BoardView<A> {
    /// A left-button press on a frame's chrome at `pos`. A resize picks up at once; a move
    /// waits for the lift distance. A keyboard gesture in progress ends first. Nothing
    /// happens outside edit mode or while a gesture or a flight runs.
    pub fn press(
        &mut self,
        press: &Press,
        pos: (f32, f32),
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let mut events = self.end_keys(scene, model);
        if !self.editing || self.busy() {
            return events;
        }
        let Some(f) = model.frames().into_iter().find(|f| f.id == press.id) else {
            return events;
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
                    events.push(BoardEvent::Refused {
                        id: press.id.clone(),
                        refusal,
                    });
                    return events;
                }
            },
            DragKind::Move => {}
            DragKind::External(_) => return events,
        }
        self.drag = Some(drag);
        events
    }

    /// A press from outside the board at `pos`: the drag `key` (a catalog tile) that may be
    /// dropped into `zones`. Its picture starts at `origin` (window CSS px); a refused drop
    /// shrinks back into `source`, or flies back to the placed widget it `stands_for` (with
    /// that widget's area), whose frame stays hidden meanwhile. It lifts after the lift
    /// distance like a move; with no zone it is refused then. Nothing happens outside edit
    /// mode or while a gesture or a flight runs.
    #[allow(clippy::too_many_arguments)]
    pub fn press_external(
        &mut self,
        key: &str,
        zones: Vec<A>,
        pos: (f32, f32),
        origin: Rect,
        source: Option<Rect>,
        stands_for: Option<(String, A)>,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Vec<BoardEvent<A>> {
        let events = self.end_keys(scene, model);
        if !self.editing || self.busy() {
            return events;
        }
        let (stands_for, area) = stands_for.map_or((None, None), |(id, a)| (Some(id), Some(a)));
        let mut drag = Drag::press(
            DragKind::External(key.to_owned()),
            key,
            area,
            pos,
            origin,
            (0.0, 0.0),
            (),
        )
        .from_source(source, stands_for)
        .with_motion(self.motion);
        drag.zones = zones;
        self.announcement = None;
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
        if g.track(pos) {
            match lift(&mut g, scene, model) {
                Ok(Some(started)) => events.push(started),
                Ok(None) => {}
                Err(refused) => {
                    events.push(refused);
                    return events;
                }
            }
        }
        if g.lifted {
            let over = zone_at(pos, &g.zones, |a| scene.port(a));
            let d = geppui::motion::reduce(self.motion.zone_ms, scene.reduced);
            self.zones.hover(over, d, self.motion.zone_easing);
            let resizing = g.resizing();
            if !resizing {
                g.target = target_under(&g, scene, model);
            }
            self.insertion = over
                .filter(|_| !resizing && g.target.is_none())
                .and_then(|area| {
                    let at = content_point(scene.port(area), scene.scroll(area), pos);
                    model.insertion(area, at).map(|line| (area, line as f32))
                });
            if let (Some(area), false) = (g.area, g.external()) {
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
}

/// Lifts a press that travelled the lift distance: a move picks up its widget, a drag from
/// outside the board goes live when it has zones. `Ok(None)` for a resize (live from its
/// press); `Err` with the refusal when it cannot lift (the drag ends).
fn lift<A: Copy + PartialEq>(
    g: &mut Drag<A>,
    scene: &Scene<A>,
    model: &mut impl BoardModel<A>,
) -> Result<Option<BoardEvent<A>>, BoardEvent<A>> {
    match g.kind.clone() {
        DragKind::Move => {
            let Some(area) = g.area else {
                return Err(BoardEvent::Refused {
                    id: g.id.clone(),
                    refusal: Refusal::UnknownArea,
                });
            };
            match model.pick_up(&g.id, area, Gesture::Move) {
                Ok(zones) => {
                    g.lift(zones, scene.now);
                    Ok(Some(BoardEvent::Started {
                        id: g.id.clone(),
                        gesture: Gesture::Move,
                    }))
                }
                Err(refusal) => Err(BoardEvent::Refused {
                    id: g.id.clone(),
                    refusal,
                }),
            }
        }
        DragKind::External(key) => {
            if g.zones.is_empty() {
                return Err(BoardEvent::Refused {
                    id: key,
                    refusal: Refusal::Blocked(BlockReason::Space),
                });
            }
            model.begin_external(&key);
            let zones = std::mem::take(&mut g.zones);
            g.lift(zones, scene.now);
            Ok(Some(BoardEvent::Started {
                id: key,
                gesture: Gesture::Insert,
            }))
        }
        DragKind::Resize(_) => Ok(None),
    }
}

/// The drop target under a lifted gesture's pointer and whether it takes the widget: the
/// model is asked again only when the pointer enters another target.
fn target_under<A: Copy + PartialEq>(
    g: &Drag<A>,
    scene: &Scene<A>,
    model: &mut impl BoardModel<A>,
) -> Option<(String, bool)> {
    let targets = model.targets();
    let hit = target_at(g.pointer, &targets, |a| (scene.port(a), scene.scroll(a)))?;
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
