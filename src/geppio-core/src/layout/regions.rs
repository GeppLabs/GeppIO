//! GeppIO's three regions as the areas of a GeppUI [`Board`]. This is the configuration
//! GeppIO passes to the board: each region's arrangement, gap, inset, scroll axis, widget
//! budget, acceptance rule and features.
//!
//! | Region | Arrangement | Inset (x, y) | Scroll | Horizontal expansion |
//! | --- | --- | --- | --- | --- |
//! | Main | free | 11, 9 | both axes | available |
//! | Sidebar | vertical stack | 15, 9 | vertical | no |
//! | Bottom | horizontal stack | 12, 10 (border included) | none | no |
//!
//! Every region keeps [`GAP`] between widgets and holds at most [`MAX_WIDGETS`]; alignment
//! guides, reflow and snapping are on everywhere. A region accepts a widget when the
//! widget's declaration lists it ([`Constraint::regions`]).
use std::sync::LazyLock;

use geppui_board::{Area, Arrangement, Board, Features, Inset, ScrollAxis, Widget};

use super::policy::{GAP, INSET, MAX_WIDGETS};
use super::types::{Constraint, PerRegion, Region};
use crate::shell::{SPACE_X, SPACE_Y};

/// The regions a widget may live in: the consumer data GeppIO's acceptance rules read.
pub type Eligibility = PerRegion<bool>;

/// The eligibility of a declaration.
pub fn eligibility(c: &Constraint) -> Eligibility {
    PerRegion {
        main: c.allows(Region::Main),
        sidebar: c.allows(Region::Sidebar),
        bottom: c.allows(Region::Bottom),
    }
}

/// The board widget of a declared view.
pub fn widget(id: &str, c: &Constraint) -> Widget<Eligibility> {
    Widget::with_data(id, c.min, c.max, eligibility(c)).resizing(c.resize_x, c.resize_y)
}

/// How each region arranges its widgets: Main places them freely, the docked Sidebar stacks
/// them vertically and the Bottom tray stacks them horizontally.
pub fn arrangement(region: Region) -> Arrangement {
    match region {
        Region::Main => Arrangement::Free,
        Region::Sidebar => Arrangement::VerticalStack,
        Region::Bottom => Arrangement::HorizontalStack,
    }
}

/// The label of a region in GeppIO's messages (`REGION_LABELS`).
fn label(region: Region) -> &'static str {
    match region {
        Region::Main => "Main",
        Region::Sidebar => "Sidebar",
        Region::Bottom => "Bottom",
    }
}

/// The area configuration of one region.
fn configure(region: Region) -> Area<Eligibility> {
    let (inset, scroll) = match region {
        Region::Main => (Inset::new(SPACE_X, SPACE_Y), ScrollAxis::Both),
        Region::Sidebar => (Inset::new(INSET, SPACE_Y), ScrollAxis::Vertical),
        // The tray's 1px border sits inside its padding box.
        Region::Bottom => (Inset::new(1.0 + SPACE_X, 1.0 + SPACE_Y), ScrollAxis::None),
    };
    Area::new(region.as_str(), arrangement(region))
        .with_gap(GAP)
        .with_inset(inset)
        .with_scroll(scroll)
        .with_budget(MAX_WIDGETS)
        .with_features(Features {
            alignment_guides: true,
            reflow: true,
            snapping: true,
            horizontal_expansion: region == Region::Main,
        })
        .accepting(move |w: &Widget<Eligibility>| {
            if *w.data.get(region) {
                Ok(())
            } else {
                Err(format!("Widget incompatível com {}.", label(region)))
            }
        })
}

static BOARD: LazyLock<Board<Eligibility>> = LazyLock::new(|| {
    Region::ALL
        .into_iter()
        .fold(Board::new(), |board, region| board.with(configure(region)))
});

/// GeppIO's board: Main, Sidebar and Bottom, identified by their serialized names.
pub fn board() -> &'static Board<Eligibility> {
    &BOARD
}

/// The area of a region.
pub fn area(region: Region) -> &'static Area<Eligibility> {
    board()
        .area(region.as_str())
        .expect("the board configures every region")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Size, Surface};

    #[test]
    fn regions_configure_their_areas() {
        let main = area(Region::Main);
        assert_eq!(main.arrangement, Arrangement::Free);
        assert_eq!((main.gap, main.budget), (10.0, 16));
        assert!(main.features.horizontal_expansion);
        assert_eq!(area(Region::Sidebar).inset, Inset::new(15.0, 9.0));
        assert_eq!(area(Region::Bottom).scroll, ScrollAxis::None);
        // Only Main honours expansion.
        let limit = |region| {
            crate::layout::policy::surface_limit(&Surface::new(region, 300.0, 200.0, true))
        };
        assert_eq!(limit(Region::Main).width, 100_000.0);
        assert_eq!(limit(Region::Bottom), Size::new(300.0, 200.0));
    }

    #[test]
    fn acceptance_follows_the_declared_regions() {
        let c = Constraint {
            min: Size::new(10.0, 10.0),
            default: Size::new(10.0, 10.0),
            max: Size::new(100.0, 100.0),
            resize_x: true,
            resize_y: true,
            region_min: PerRegion::default(),
            regions: vec![Region::Main],
        };
        let w = widget("a", &c);
        assert!(area(Region::Main).accepts(&w).is_ok());
        assert_eq!(
            area(Region::Bottom).accepts(&w),
            Err(geppui_board::Refusal::Rejected(
                "Widget incompatível com Bottom.".to_owned()
            ))
        );
    }
}
