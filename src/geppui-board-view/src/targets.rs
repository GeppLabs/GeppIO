//! The consumer's drop targets: places inside an area where a held widget can be dropped
//! besides the area's own layout, such as an empty slot waiting for a widget. The model
//! lists them per area ([`crate::BoardModel::targets`]); while a move holds a widget, the
//! view finds the target under the pointer, asks the model once whether it takes the widget
//! ([`crate::BoardModel::accepts`]) and, on release over it, drops the widget there
//! ([`crate::BoardModel::drop_on`]). The consumer draws its targets and highlights the one
//! [`crate::BoardView::target`] reports.
use geppui::Rect;

use crate::drag::DragKind;
use crate::geometry::to_window;

/// A place inside an area where a held widget can be dropped.
#[derive(Clone, Debug, PartialEq)]
pub struct DropTarget {
    /// The consumer's key of the target.
    pub id: String,
    /// Its rectangle in the area's content coordinates.
    pub rect: Rect,
}

/// The widget a gesture holds, as the model's target methods see it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held<'a, A> {
    /// The widget.
    pub id: &'a str,
    /// The area it was picked up in.
    pub area: Option<A>,
    /// What the gesture does.
    pub kind: &'a DragKind,
}

/// The first of `targets` (in the content coordinates of an area at `port` scrolled by
/// `scroll`) whose window rectangle contains `pos`.
pub fn target_at(
    pos: (f32, f32),
    port: Rect,
    scroll: (f32, f32),
    targets: &[DropTarget],
) -> Option<&DropTarget> {
    targets
        .iter()
        .find(|t| to_window(port, scroll, t.rect).contains(pos.0, pos.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_hit_in_window_coordinates() {
        let targets = [
            DropTarget {
                id: "a".into(),
                rect: Rect::new(0.0, 0.0, 100.0, 50.0),
            },
            DropTarget {
                id: "b".into(),
                rect: Rect::new(0.0, 60.0, 100.0, 50.0),
            },
        ];
        let port = Rect::new(200.0, 100.0, 300.0, 300.0);
        let at = |pos| target_at(pos, port, (0.0, 20.0), &targets).map(|t| t.id.as_str());
        // Scrolled 20 px down: `b` starts at window y 140.
        assert_eq!(at((250.0, 141.0)), Some("b"));
        assert_eq!(at((250.0, 85.0)), Some("a"));
        assert_eq!(at((250.0, 135.0)), None);
        assert_eq!(at((150.0, 141.0)), None);
    }
}
