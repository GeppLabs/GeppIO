//! Each row of the table of placements, and what editing the layout does to them.

use geppio_app_core::contributor::Owner;
use geppio_plugin_api::{PluginId, PluginRef, Publisher};
use geppio_plugin_host::{Installation, InstallationId};
use geppui::Rect;

use super::*;

/// The window with every region open and nothing over them.
const OPEN: Seen = Seen {
    minimised: false,
    code: false,
    editing: false,
    dragging: false,
    sidebar: true,
    bottom: true,
    maximized: None,
};

fn board(number: u8) -> SurfaceId {
    let plugin = PluginRef {
        publisher: Publisher::parse("local").expect("a publisher"),
        id: PluginId::parse("acme.notes").expect("a plugin id"),
    };
    let installation = InstallationId::from_bytes([number; 16]);
    let owner = Owner::of(&Installation::new(plugin, installation));
    SurfaceId::of_plugin(owner, &SurfaceName::parse("board").expect("a surface name"))
}

fn has(surface: &SurfaceId, region: Region) -> Frame {
    Frame {
        id: "view".to_owned(),
        surface: surface.clone(),
        region,
        rect: Rect::new(0.0, 0.0, 200.0, 150.0),
    }
}

/// Where the one widget `frame` is, as a window that has just opened says.
fn at(seen: Seen, frame: Frame) -> Placement {
    let mut placed = Placed::default();
    let (next, _) = placed.moved(seen, &[frame]).expect("the first are new");
    let [at] = next.values().copied().collect::<Vec<_>>()[..] else {
        panic!("one widget has one place");
    };
    at
}

#[test]
fn a_widget_is_in_view_while_its_region_is_open_and_nothing_is_over_it() {
    let board = board(1);
    let rows = [
        ("open", OPEN, [true, true, true]),
        (
            "minimised",
            Seen {
                minimised: true,
                ..OPEN
            },
            [false; 3],
        ),
        ("GeppIO Code", Seen { code: true, ..OPEN }, [false; 3]),
        (
            "no Sidebar",
            Seen {
                sidebar: false,
                ..OPEN
            },
            [true, false, true],
        ),
        (
            "no Bottom",
            Seen {
                bottom: false,
                ..OPEN
            },
            [true, true, false],
        ),
        (
            "another over Main",
            Seen {
                maximized: Some("another"),
                ..OPEN
            },
            [false, true, true],
        ),
        (
            "over Main itself",
            Seen {
                maximized: Some("view"),
                ..OPEN
            },
            [true; 3],
        ),
    ];
    for (row, seen, expected) in rows {
        let regions = [Region::Main, Region::Sidebar, Region::Bottom];
        for (region, shown) in regions.into_iter().zip(expected) {
            let expected = if shown {
                Placement::Shown
            } else {
                Placement::Hidden
            };
            assert_eq!(at(seen, has(&board, region)), expected, "{row}, {region:?}");
        }
    }
}

#[test]
fn only_what_moved_is_said_and_a_widget_without_a_place_is_gone() {
    let (one, other) = (board(1), board(2));
    let mut placed = Placed::default();
    let both = [has(&one, Region::Main), has(&other, Region::Main)];
    let next = placed.moved(OPEN, &both).map(|(next, _)| next.len());
    assert_eq!(next, Some(2));
    assert!(placed.moved(OPEN, &both).is_none());
    // The order of the frames says nothing.
    let [first, second] = both.clone();
    assert!(placed.moved(OPEN, &[second, first]).is_none());
    let (next, _) = placed.moved(OPEN, &both[..1]).expect("one left");
    assert!(next.keys().eq([&key_of(&one).expect("a plugin's")]));
}

#[test]
fn a_widget_of_geppio_has_no_place_to_tell() {
    let own = geppio_app_core::surfaces::TERMINAL;
    assert!(key_of(&own).is_none());
    let frames = [has(&own, Region::Main)];
    assert!(Placed::default().moved(OPEN, &frames).is_none());
}

#[test]
fn what_is_placed_while_editing_waits_for_its_end() {
    let (before, hidden, new) = (board(1), board(2), board(3));
    let mut placed = Placed::default();
    let closed = Seen {
        bottom: false,
        ..OPEN
    };
    let mut frames = vec![has(&before, Region::Main), has(&hidden, Region::Bottom)];
    placed.moved(closed, &frames);
    // Editing opens every region.
    let editing = Seen {
        editing: true,
        ..OPEN
    };
    let of = |placed: &Placed, id: &SurfaceId| placed.last[&key_of(id).expect("a plugin's")];
    frames.push(has(&new, Region::Main));
    placed.moved(editing, &frames);
    assert_eq!(of(&placed, &before), Placement::Kept);
    assert_eq!(of(&placed, &hidden), Placement::Hidden);
    assert_eq!(of(&placed, &new), Placement::Hidden);
    placed.moved(OPEN, &frames);
    for id in [&before, &hidden, &new] {
        assert_eq!(of(&placed, id), Placement::Shown);
    }
}

/// What leaves the view while the layout is edited comes back only as that ends, however soon it is
/// there again: its plugin may sleep by then.
#[test]
fn what_leaves_the_view_while_editing_comes_back_as_that_ends() {
    let (one, other) = (board(1), board(2));
    let both = [has(&one, Region::Main), has(&other, Region::Bottom)];
    let editing = Seen {
        editing: true,
        ..OPEN
    };
    let minimised = Seen {
        minimised: true,
        ..editing
    };
    // Whether the window goes, or the first widget alone; and where the second is afterwards.
    let ways: [(&str, Seen, &[Frame], Placement); 2] = [
        ("the window", minimised, &both, Placement::Hidden),
        ("the widget", editing, &both[1..], Placement::Kept),
    ];
    for (way, seen, frames, beside) in ways {
        let mut placed = Placed::default();
        let of = |placed: &Placed, id: &SurfaceId| placed.last[&key_of(id).expect("a plugin's")];
        placed.moved(OPEN, &both);
        placed.moved(editing, &both);
        placed.moved(seen, frames);
        placed.moved(editing, &both);
        assert_eq!(of(&placed, &one), Placement::Hidden, "{way}");
        assert_eq!(of(&placed, &other), beside, "{way}");
        placed.moved(OPEN, &both);
        for id in [&one, &other] {
            assert_eq!(of(&placed, id), Placement::Shown, "{way}");
        }
    }
}

#[test]
fn the_lock_is_said_when_it_comes_and_when_it_goes() {
    let frames = [has(&board(1), Region::Main)];
    let mut placed = Placed::default();
    let editing = Seen {
        editing: true,
        ..OPEN
    };
    let mut locked = |seen| placed.moved(seen, &frames).map(|(_, locked)| locked);
    assert_eq!(locked(OPEN), Some(false));
    assert_eq!(locked(editing), Some(true));
    assert_eq!(locked(editing), None);
    assert_eq!(locked(OPEN), Some(false));
}

/// Editing opens every region on screen, and a widget of one that was closed is out of view for its
/// plugin all the same: that it is locked is all there is to say.
#[test]
fn the_lock_is_said_for_a_widget_that_was_out_of_view() {
    let frames = [has(&board(1), Region::Bottom)];
    let closed = Seen {
        bottom: false,
        ..OPEN
    };
    let editing = Seen {
        editing: true,
        ..OPEN
    };
    let mut placed = Placed::default();
    let mut said = |seen| {
        let (next, locked) = placed.moved(seen, &frames)?;
        Some((next.values().copied().collect::<Vec<_>>(), locked))
    };
    let hidden = |locked| Some((vec![Placement::Hidden], locked));
    assert_eq!(said(closed), hidden(false));
    assert_eq!(said(editing), hidden(true));
    assert_eq!(said(editing), None);
    assert_eq!(said(closed), hidden(false));
}

#[test]
fn a_drag_says_nothing_until_it_ends() {
    let frames = [has(&board(1), Region::Main)];
    let mut placed = Placed::default();
    let editing = Seen {
        editing: true,
        ..OPEN
    };
    let dragging = Seen {
        dragging: true,
        ..editing
    };
    assert!(placed.moved(dragging, &frames).is_none());
    assert!(placed.moved(editing, &frames).is_some());
}
