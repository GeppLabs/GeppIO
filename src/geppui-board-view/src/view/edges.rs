//! Edge scroll while a widget is held: per frame, the area under a widget held over it
//! ([`EdgeTrigger::Hovered`]) and then the area it was picked up in
//! ([`EdgeTrigger::Origin`]) scroll when the pointer is near their edges, and the frame is
//! solved again. Travel a free area cannot scroll extends its occupied extent.
use super::{AreaView, BoardView, Scene};
use crate::drag::DragKind;
use crate::scroll::{EdgeScroll, EdgeTrigger, ScrollDirection, scroll_state, scroll_to};
use crate::{BoardEvent, BoardModel};

impl<A: Copy + PartialEq> BoardView<A> {
    /// Per frame while a gesture holds a widget: edge-scrolls the hovered area (a move or a
    /// drag from outside the board over a [`EdgeTrigger::Hovered`] area, unless over a drop
    /// target), else the area the gesture was picked up in (a move, or a resize along the
    /// axis, from an [`EdgeTrigger::Origin`] area), then solves the frame again. Returns the
    /// events and whether to keep requesting frames (it scrolled, or the extension moved
    /// frames).
    pub fn tick(
        &mut self,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> (Vec<BoardEvent<A>>, bool) {
        let Some(g) = self.drag.as_ref().filter(|g| g.lifted) else {
            return (Vec::new(), false);
        };
        let hovered = self
            .zones
            .over()
            .filter(|_| !g.resizing() && g.target.is_none())
            .and_then(|k| scene.area(k))
            .filter(|a| a.trigger == EdgeTrigger::Hovered);
        let origin = g
            .area
            .filter(|_| !g.external())
            .and_then(|k| scene.area(k))
            .filter(|a| a.trigger == EdgeTrigger::Origin);
        for area in [hovered, origin].into_iter().flatten() {
            if let Some(result) = self.edge_scroll(area, scene, model) {
                return result;
            }
        }
        (Vec::new(), false)
    }

    /// Scrolls `area` near its edges under the held pointer. `None` when nothing engaged:
    /// a stepped edge that did not scroll, or no edge under the pointer.
    fn edge_scroll(
        &mut self,
        area: &AreaView<A>,
        scene: &Scene<A>,
        model: &mut impl BoardModel<A>,
    ) -> Option<(Vec<BoardEvent<A>>, bool)> {
        let g = self.drag.as_ref()?;
        let handle = area.handle.as_ref()?;
        let (horizontal, vertical) = match &g.kind {
            DragKind::Resize(d) => (d.horizontal(), d.vertical()),
            _ => (true, true),
        };
        let r = area.edges;
        let pointer = g.pointer;
        let (x, y) = pointer;
        let (mut scrolled, mut engaged, mut unscrolled) = (false, false, 0.0);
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
            engaged |= proportional;
            let (current, _) = scroll_state(handle, axis, scene.m);
            let next = scroll_to(handle, axis, current + delta, scene.m);
            if (next - current).abs() > 0.01 {
                scrolled = true;
            }
            if proportional && axis == ScrollDirection::Horizontal {
                unscrolled = delta - (next - current);
            }
        }
        if !scrolled && !engaged {
            return None;
        }
        // Travel the area could not scroll extends the occupied extent; frames are compared
        // only then, to keep requesting frames while the extension still moves them.
        let before = (unscrolled != 0.0).then(|| model.frames());
        if unscrolled != 0.0
            && let Some(live) = &mut self.drag
        {
            live.extend(unscrolled, geppui_board::policy::MAX_COORDINATE as f32);
        }
        let events = self.pointer_move(pointer, true, scene, model);
        let moved = before.is_some_and(|before| before != model.frames());
        Some((events, scrolled || moved))
    }
}
