//! The names the interface shows for model values: a panel's presentation mode and
//! anchor edge, a resize zone and an edit gesture.
use geppio_core::layout::{Direction, Region};
use geppio_core::workbench::presentations::{Edge, Presentation};

use crate::edit::GestureKind;
use crate::i18n::Msg;

/// The name of a presentation mode.
pub fn mode_label(p: Presentation) -> Msg {
    match p {
        Presentation::Normal => Msg::PresentationsNormal,
        Presentation::Docked => Msg::PresentationsDocked,
        Presentation::Overlay => Msg::PresentationsFloating,
    }
}

/// The name of a panel's anchor edge.
pub fn edge_label(e: Edge) -> Msg {
    match e {
        Edge::Top => Msg::PresentationsEdgeTop,
        Edge::Bottom => Msg::PresentationsEdgeBottom,
        Edge::Left => Msg::PresentationsEdgeLeft,
        Edge::Right => Msg::PresentationsEdgeRight,
    }
}

/// The name of a resize zone, used in its title.
pub fn zone_label(d: Direction) -> Msg {
    match d {
        Direction::N => Msg::EditZoneTop,
        Direction::E => Msg::EditZoneRight,
        Direction::S => Msg::EditZoneBottom,
        Direction::W => Msg::EditZoneLeft,
        Direction::Ne => Msg::EditZoneTopRight,
        Direction::Nw => Msg::EditZoneTopLeft,
        Direction::Se => Msg::EditZoneBottomRight,
        Direction::Sw => Msg::EditZoneBottomLeft,
    }
}

/// The label a drag shows: a widget being added, or moved from its region.
pub fn gesture_label(g: &geppui_board_view::Drag<Region>) -> Msg {
    match (&g.kind, g.area) {
        (GestureKind::External(_), _) if g.stands_for.is_none() => Msg::EditGestureAdding,
        (_, Some(Region::Sidebar)) => Msg::EditGestureFromSidebar,
        (_, Some(Region::Bottom)) => Msg::EditGestureFromBottom,
        _ => Msg::EditGestureFromMain,
    }
}
