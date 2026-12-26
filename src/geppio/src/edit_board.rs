//! The Workbench's board seam: the edit session as the GeppUI Board component's model
//! ([`SessionModel`]): its frames, pick-up, previews, commits and transfers, the format
//! slots as drop targets, catalog drags and the Sidebar's insertion line. The gestures
//! themselves run in the component (`edit_gestures` wires it to the Workbench).
use geppio_app_core::surfaces::Surfaces;
use geppio_core::layout::{Constraint, Direction, Gesture, Region, Status};
use geppio_core::workbench::compositions::{SlotIntention, project_session_slot};
use geppio_core::workbench::{EditSession, PointerFrame, SessionSlot, SessionSurfaces};
use geppui::Rect;
use geppui_board_view::board::{Pointer, Refusal};
use geppui_board_view::{BoardModel, DragKind, DropTarget, Held, Preview, WidgetFrame};

use crate::workbench::Workbench;

/// GeppIO's model seam: the Board component's gestures over the edit session, measured at
/// the current ports. The session keeps its own committed, draft and checkpoint state (its
/// committed state is the persisted workbench); a refusal carries the session's message.
pub(crate) struct SessionModel<'a> {
    pub session: &'a mut EditSession,
    pub surfaces: SessionSurfaces,
    /// What the window can show: the frames are of the widgets that have a surface.
    pub shown: &'a Surfaces<Workbench>,
}

impl SessionModel<'_> {
    fn refusal(&self) -> Refusal {
        Refusal::Rejected(crate::i18n::text(self.session.message()).to_string())
    }
    /// What a drop on a slot asks of the session for the held widget.
    fn intention(&self, held: &Held<'_, Region>) -> Option<SlotIntention> {
        match held.kind {
            DragKind::Move => Some(SlotIntention::Move {
                view_id: held.id.to_owned(),
                source_bar: self.session.draft().organization.active_bar.clone(),
            }),
            DragKind::External(type_id) => Some(SlotIntention::Catalog(type_id.clone())),
            DragKind::Resize(_) => None,
        }
    }
}

impl BoardModel<Region> for SessionModel<'_> {
    fn frames(&self) -> Vec<WidgetFrame<Region>> {
        crate::edit_view::scene(self.session, &self.surfaces, self.shown)
            .1
            .into_iter()
            .map(|f| WidgetFrame {
                id: f.id,
                area: f.region,
                rect: f.rect,
            })
            .collect()
    }
    fn pick_up(
        &mut self,
        id: &str,
        _area: Region,
        gesture: Gesture,
    ) -> Result<Vec<Region>, Refusal> {
        self.session
            .pickup(id, gesture, &self.surfaces)
            .map_err(|_| self.refusal())
    }
    fn preview(
        &mut self,
        _id: &str,
        area: Region,
        gesture: Gesture,
        pointer: Pointer,
    ) -> Option<Preview> {
        let frame = PointerFrame {
            dx: pointer.dx,
            dy: pointer.dy,
            over_origin: pointer.over_origin,
        };
        let preview = match gesture {
            // A Sidebar move commits at release: only the insertion line follows it.
            Gesture::Move if area != Region::Sidebar => {
                self.session.preview_move(frame, &self.surfaces).ok()
            }
            Gesture::Resize(_) => self.session.preview_resize(frame, &self.surfaces).ok(),
            _ => None,
        }?;
        Some(Preview {
            blocked: preview.status == Status::Blocked,
            guides: preview.guides,
        })
    }
    fn commit(&mut self) -> Result<(), Refusal> {
        self.session.commit_gesture().map_err(|_| self.refusal())
    }
    fn transfer(&mut self, to: Region, at: (f64, f64)) -> Result<(), Refusal> {
        self.session
            .drop_into(to, at, &self.surfaces)
            .map_err(|_| self.refusal())
    }
    fn cancel(&mut self) {
        if self.session.gesture_active() {
            let _ = self.session.cancel_gesture();
        } else {
            self.session.finish_catalog_drag(false);
        }
    }
    fn targets(&self) -> Vec<DropTarget<Region>> {
        session_slots(self.session, &self.surfaces)
            .into_iter()
            .map(|s| DropTarget {
                rect: Rect::new(s.x as f32, s.y as f32, s.width as f32, s.height as f32),
                id: s.id,
                area: s.region,
            })
            .collect()
    }
    fn accepts(&mut self, target: &str, held: &Held<'_, Region>) -> bool {
        self.intention(held).is_some_and(|intention| {
            self.session
                .slot_accepts(target, &intention, &self.surfaces)
        })
    }
    fn drop_on(&mut self, target: &str, held: &Held<'_, Region>) -> Result<(), Refusal> {
        let Some(intention) = self.intention(held) else {
            return Err(Refusal::Invalid);
        };
        let ok = self
            .session
            .fill_slot(target, &intention, None, &self.surfaces)
            .is_ok();
        if matches!(held.kind, DragKind::External(_)) {
            self.session.finish_catalog_drag(ok);
        }
        if ok { Ok(()) } else { Err(self.refusal()) }
    }
    fn begin_external(&mut self, _key: &str) {
        self.session.begin_catalog_drag();
    }
    fn insert(&mut self, key: &str, to: Region, at: (f64, f64)) -> Result<(), Refusal> {
        let ok = self
            .session
            .add_widget(key, to, Some(at), &self.surfaces)
            .is_ok();
        self.session.finish_catalog_drag(ok);
        if ok { Ok(()) } else { Err(self.refusal()) }
    }
    fn insertion(&self, area: Region, at: (f64, f64)) -> Option<f64> {
        (area == Region::Sidebar).then(|| self.session.sidebar_insertion_line(at.1))
    }
    fn places_at_release(&self, area: Region) -> bool {
        area == Region::Sidebar
    }
}

/// The draft's slots shown now: Sidebar slots only for their bar, projected to the measured
/// regions (`sessionSlots`).
pub(crate) fn session_slots(session: &EditSession, surfaces: &SessionSurfaces) -> Vec<SessionSlot> {
    let bar = &session.draft().organization.active_bar;
    session
        .slots()
        .iter()
        .filter(|s| s.sidebar_bar.as_ref().is_none_or(|b| b == bar))
        .map(|s| project_session_slot(s, *surfaces.sizes.get(s.region)))
        .collect()
}

/// The resize zones a frame offers: the directions its region constraint allows
/// (`allowsResize`).
pub(crate) fn zones_for(c: &Constraint) -> Vec<Direction> {
    // Region eligibility never affects resize handles.
    geppui_board_view::geometry::resize_zones(&geppui_board_view::board::Constraint {
        min: c.min,
        max: c.max,
        resize_x: c.resize_x,
        resize_y: c.resize_y,
        allowed: true,
    })
}
