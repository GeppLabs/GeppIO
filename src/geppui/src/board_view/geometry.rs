//! Area geometry of a board in window CSS pixels: an area's port (its container inset by the
//! area's [`Inset`]), the conversion between window and area content coordinates, drop-zone
//! and area hit-testing, and the resize zones of a frame.
//!
//! A port is the window rectangle of an area's widget surface. Widget placements live in
//! content coordinates inside it; a scrolled area shifts its content by the scroll offset
//! `(x, y)` (both positive when scrolled right or down).
use geppui_board::{Constraint, Direction, Inset, allows_resize};

use crate::metrics::Rect;

/// How far a drop zone extends outside its port (the zone is drawn and hit-tested there).
pub const ZONE_OUTSET: f32 = 3.0;
/// How far outside its port a release still lands in an area (the area's padding box).
pub const DROP_OUTSET: f32 = 12.0;
/// Thickness of an edge resize zone.
pub const EDGE: f32 = 7.0;
/// Side of a corner resize zone (edges stop this far from the corners).
pub const CORNER: f32 = 14.0;

/// The port of an area whose container is `(x, y, w, h)` (CSS px, as the host lays it out):
/// the container inset by `inset` on every side, never negative.
pub fn port(x: f64, y: f64, w: f64, h: f64, inset: Inset) -> Rect {
    Rect::new(
        (x + inset.x) as f32,
        (y + inset.y) as f32,
        (w - 2.0 * inset.x).max(0.0) as f32,
        (h - 2.0 * inset.y).max(0.0) as f32,
    )
}

/// `rect` grown by `by` on every side.
pub fn outset(rect: Rect, by: f32) -> Rect {
    Rect::new(
        rect.x - by,
        rect.y - by,
        rect.w + 2.0 * by,
        rect.h + 2.0 * by,
    )
}

/// The window rectangle of a content rectangle of an area at `port` scrolled by `scroll`.
pub fn to_window(port: Rect, scroll: (f32, f32), content: Rect) -> Rect {
    Rect::new(
        port.x + content.x - scroll.0,
        port.y + content.y - scroll.1,
        content.w,
        content.h,
    )
}

/// The content rectangle of a window rectangle of an area at `port` scrolled by `scroll`.
pub fn to_content(port: Rect, scroll: (f32, f32), window: Rect) -> Rect {
    Rect::new(
        window.x - port.x + scroll.0,
        window.y - port.y + scroll.1,
        window.w,
        window.h,
    )
}

/// The content point of a window point in an area at `port` scrolled by `scroll`, in the
/// solver's f64.
pub fn content_point(port: Rect, scroll: (f32, f32), pos: (f32, f32)) -> (f64, f64) {
    (
        (pos.0 - port.x + scroll.0) as f64,
        (pos.1 - port.y + scroll.1) as f64,
    )
}

/// The first of `areas` whose port grown by `by` contains `pos`.
pub fn hit<A: Copy>(
    pos: (f32, f32),
    areas: impl IntoIterator<Item = A>,
    port: impl Fn(A) -> Rect,
    by: f32,
) -> Option<A> {
    areas
        .into_iter()
        .find(|a| outset(port(*a), by).contains(pos.0, pos.1))
}

/// The drop zone under the pointer: the first of `zones` whose drawn zone (the port grown by
/// [`ZONE_OUTSET`]) contains `pos`.
pub fn zone_at<A: Copy>(pos: (f32, f32), zones: &[A], port: impl Fn(A) -> Rect) -> Option<A> {
    hit(pos, zones.iter().copied(), port, ZONE_OUTSET)
}

/// The area a release at `pos` lands in: the first of `areas` whose padding box (the port
/// grown by [`DROP_OUTSET`]) contains it.
pub fn area_under<A: Copy>(
    pos: (f32, f32),
    areas: impl IntoIterator<Item = A>,
    port: impl Fn(A) -> Rect,
) -> Option<A> {
    hit(pos, areas, port, DROP_OUTSET)
}

/// The order in which a frame offers its resize zones.
pub const ZONE_ORDER: [Direction; 8] = [
    Direction::N,
    Direction::E,
    Direction::S,
    Direction::W,
    Direction::Ne,
    Direction::Nw,
    Direction::Se,
    Direction::Sw,
];

/// The resize zones a frame offers: the directions its constraint lets resize, in
/// [`ZONE_ORDER`].
pub fn resize_zones(constraint: &Constraint) -> Vec<Direction> {
    ZONE_ORDER
        .into_iter()
        .filter(|d| allows_resize(*d, constraint))
        .collect()
}

/// The rectangle of a resize zone inside a frame of size `(w, h)`, in frame coordinates:
/// edges are [`EDGE`] thick and stop [`CORNER`] short of each corner; corners are
/// [`CORNER`] square.
pub fn zone_rect(direction: Direction, w: f32, h: f32) -> Rect {
    let along = |extent: f32| (extent - 2.0 * CORNER).max(0.0);
    match direction {
        Direction::N => Rect::new(CORNER, 0.0, along(w), EDGE),
        Direction::S => Rect::new(CORNER, h - EDGE, along(w), EDGE),
        Direction::E => Rect::new(w - EDGE, CORNER, EDGE, along(h)),
        Direction::W => Rect::new(0.0, CORNER, EDGE, along(h)),
        Direction::Ne => Rect::new(w - CORNER, 0.0, CORNER, CORNER),
        Direction::Nw => Rect::new(0.0, 0.0, CORNER, CORNER),
        Direction::Se => Rect::new(w - CORNER, h - CORNER, CORNER, CORNER),
        Direction::Sw => Rect::new(0.0, h - CORNER, CORNER, CORNER),
    }
}

/// The resize zone under a point of a frame of size `(w, h)` (frame coordinates), among
/// `zones`. Zones paint in their order, so a later zone wins where two overlap.
pub fn zone_under(zones: &[Direction], w: f32, h: f32, point: (f32, f32)) -> Option<Direction> {
    zones
        .iter()
        .rev()
        .copied()
        .find(|d| zone_rect(*d, w, h).contains(point.0, point.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppui_board::Size;

    #[test]
    fn ports_inset_their_container_and_never_go_negative() {
        let p = port(48.0, 96.0, 1232.0, 679.0, Inset::new(11.0, 9.0));
        assert_eq!(p, Rect::new(59.0, 105.0, 1210.0, 661.0));
        let tiny = port(0.0, 0.0, 10.0, 4.0, Inset::new(12.0, 10.0));
        assert_eq!((tiny.w, tiny.h), (0.0, 0.0));
    }

    #[test]
    fn window_and_content_coordinates_round_trip() {
        let port = Rect::new(59.0, 105.0, 800.0, 600.0);
        let content = Rect::new(10.0, 20.0, 100.0, 50.0);
        let w = to_window(port, (5.0, 30.0), content);
        assert_eq!(w, Rect::new(64.0, 95.0, 100.0, 50.0));
        assert_eq!(to_content(port, (5.0, 30.0), w), content);
        assert_eq!(content_point(port, (5.0, 30.0), (64.0, 95.0)), (10.0, 20.0));
    }

    #[test]
    fn drop_zones_and_areas_hit_outside_their_port() {
        let ports = [
            ("free", Rect::new(100.0, 100.0, 200.0, 100.0)),
            ("stack", Rect::new(400.0, 100.0, 100.0, 300.0)),
        ];
        let port = |a: &str| ports.iter().find(|(k, _)| *k == a).unwrap().1;
        let zones = ["free", "stack"];
        // 3px outside the port is still the zone, 4px is not.
        assert_eq!(zone_at((97.0, 150.0), &zones, port), Some("free"));
        assert_eq!(zone_at((96.0, 150.0), &zones, port), None);
        // Only offered zones hit.
        assert_eq!(zone_at((450.0, 150.0), &["free"], port), None);
        // A release 12px outside the stack lands in it.
        assert_eq!(area_under((511.0, 150.0), zones, port), Some("stack"));
        assert_eq!(area_under((512.0, 150.0), zones, port), None);
    }

    #[test]
    fn resize_zones_follow_the_constraint_and_hit_their_rectangles() {
        let free = Constraint {
            min: Size::new(20.0, 20.0),
            max: Size::new(400.0, 400.0),
            resize_x: true,
            resize_y: true,
            allowed: true,
        };
        assert_eq!(resize_zones(&free), ZONE_ORDER.to_vec());
        // A stack widget resizes its height only.
        let stacked = Constraint {
            resize_x: false,
            ..free.clone()
        };
        assert_eq!(resize_zones(&stacked), vec![Direction::N, Direction::S]);
        let all = ZONE_ORDER;
        // Edges: 7px thick, 14px clear of the corners.
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (100.0, 3.0)),
            Some(Direction::N)
        );
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (100.0, 97.0)),
            Some(Direction::S)
        );
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (196.0, 50.0)),
            Some(Direction::E)
        );
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (2.0, 50.0)),
            Some(Direction::W)
        );
        assert_eq!(zone_under(&all, 200.0, 100.0, (100.0, 8.0)), None);
        // Corners: 14px squares.
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (190.0, 5.0)),
            Some(Direction::Ne)
        );
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (5.0, 5.0)),
            Some(Direction::Nw)
        );
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (190.0, 95.0)),
            Some(Direction::Se)
        );
        assert_eq!(
            zone_under(&all, 200.0, 100.0, (5.0, 95.0)),
            Some(Direction::Sw)
        );
        // A zone the frame does not offer never hits.
        assert_eq!(
            zone_under(&[Direction::N, Direction::S], 200.0, 100.0, (5.0, 5.0)),
            None
        );
    }
}
