//! Keyboard steps of a [`BoardView`]: an arrow on a focused grip moves the widget, on a
//! focused resize zone resizes it, each step one intention.
use geppui_board::{BlockReason, Gesture, Pointer, Refusal};

use super::gesture::settled_announcement;
use super::{BoardView, Scene};
use crate::announce::Announcement;
use crate::drag::DragKind;
use crate::render::Press;
use crate::scroll::{ScrollDirection, scroll_to};
use crate::{BoardEvent, BoardModel, keyboard};

impl<A: Copy + PartialEq> BoardView<A> {
    /// An arrow step `(dx, dy)` on a focused grip (move) or resize zone
    /// ([`crate::OnStep`]): one step as one intention, without snapping; the area scrolls
    /// to reveal the widget. `None` outside edit mode or while a gesture is running.
    pub fn step(
        &mut self,
        press: &Press,
        (dx, dy): (f64, f64),
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Option<Vec<BoardEvent<A>>> {
        if !self.editing || self.busy() {
            return None;
        }
        let gesture = match press.kind {
            DragKind::Move => Gesture::Move,
            DragKind::Resize(d) => Gesture::Resize(d),
            DragKind::External(_) => return None,
        };
        let f = model.frames().into_iter().find(|f| f.id == press.id)?;
        let id = press.id.clone();
        self.selected = Some(id.clone());
        if let Err(refusal) = model.pick_up(&id, f.area, gesture) {
            self.announcement = Some(Announcement::Refused {
                widget: id.clone(),
                refusal: refusal.clone(),
            });
            return Some(vec![BoardEvent::Refused { id, refusal }]);
        }
        let pointer = Pointer {
            dx,
            dy,
            over_origin: false,
        };
        let result = match model.preview(&id, f.area, gesture, pointer) {
            Some(p) if p.blocked => {
                model.cancel();
                Err(Refusal::Blocked(BlockReason::Space))
            }
            _ => model.commit(),
        };
        self.blocked = result.is_err().then(|| id.clone());
        let next = model.frames().into_iter().find(|g| g.id == id);
        if let (Some(area), Some(next)) = (scene.area(f.area), &next)
            && let Some(handle) = &area.handle
        {
            let scroll = area.scroll(scene.m);
            let (x, y) = keyboard::reveal(next.rect, scroll, (area.port.w, area.port.h));
            if area.edge_x.is_some() && x != scroll.0 {
                scroll_to(handle, ScrollDirection::Horizontal, x, scene.m);
            }
            if area.edge_y.is_some() && y != scroll.1 {
                scroll_to(handle, ScrollDirection::Vertical, y, scene.m);
            }
        }
        self.announcement = match (&result, &next) {
            (Ok(()), Some(next)) => Some(settled_announcement(&press.kind, next)),
            (Ok(()), None) => None,
            (Err(refusal), _) => Some(Announcement::Refused {
                widget: id.clone(),
                refusal: refusal.clone(),
            }),
        };
        Some(vec![match result {
            Ok(()) => BoardEvent::Committed { id },
            Err(refusal) => BoardEvent::Refused { id, refusal },
        }])
    }
}
