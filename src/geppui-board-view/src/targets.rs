//! The consumer's drop targets: places inside an area where a held widget can be dropped
//! besides the area's own layout, such as an empty slot waiting for a widget. The model
//! lists them ([`crate::BoardModel::targets`]); while a move or an external drag holds a
//! widget, the view finds the target under the pointer, asks the model once whether it
//! takes the widget ([`crate::BoardModel::accepts`]) and, on release over it, drops the
//! widget there ([`crate::BoardModel::drop_on`]). The consumer draws its targets and
//! highlights the one [`crate::BoardView::target`] reports.
use geppui::Rect;

use crate::drag::DragKind;
use crate::geometry::to_window;

/// A place inside an area where a held widget can be dropped.
#[derive(Clone, Debug, PartialEq)]
pub struct DropTarget<A> {
    /// The consumer's key of the target.
    pub id: String,
    /// Its area.
    pub area: A,
    /// Its rectangle in the area's content coordinates.
    pub rect: Rect,
}

/// The widget a gesture holds, as the model's target methods see it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held<'a, A> {
    /// The widget (for an external drag, its key).
    pub id: &'a str,
    /// The area it was picked up in (for an external drag, the area of the widget it stands
    /// for, if any).
    pub area: Option<A>,
    /// What the gesture does.
    pub kind: &'a DragKind,
}

/// The first of `targets` whose window rectangle contains `pos`; `place` gives an area's
/// port and scroll.
pub fn target_at<A: Copy>(
    pos: (f32, f32),
    targets: &[DropTarget<A>],
    place: impl Fn(A) -> (Rect, (f32, f32)),
) -> Option<&DropTarget<A>> {
    targets.iter().find(|t| {
        let (port, scroll) = place(t.area);
        to_window(port, scroll, t.rect).contains(pos.0, pos.1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_hit_in_window_coordinates() {
        let target = |id: &str, area: u8, y| DropTarget {
            id: id.into(),
            area,
            rect: Rect::new(0.0, y, 100.0, 50.0),
        };
        let targets = [
            target("a", 0, 0.0),
            target("b", 0, 60.0),
            target("c", 1, 0.0),
        ];
        // Area 0 is scrolled 20 px down: `b` starts at window y 140; area 1 is beside it.
        let place = |area: u8| match area {
            0 => (Rect::new(200.0, 100.0, 300.0, 300.0), (0.0, 20.0)),
            _ => (Rect::new(600.0, 100.0, 300.0, 300.0), (0.0, 0.0)),
        };
        let at = |pos| target_at(pos, &targets, place).map(|t| t.id.as_str());
        assert_eq!(at((250.0, 141.0)), Some("b"));
        assert_eq!(at((250.0, 85.0)), Some("a"));
        assert_eq!(at((250.0, 135.0)), None);
        assert_eq!(at((650.0, 120.0)), Some("c"));
        assert_eq!(at((150.0, 141.0)), None);
    }
}
