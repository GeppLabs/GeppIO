//! The ring of a control that stands at the edge of a part that scrolls or hides what is outside: it is
//! seen whole, in the catalog, in the library of compositions, in Main while it is edited and in Git.
use geppio_core::apps::code::GitMode;
use geppio_core::git::history::{Page, Summary};
use geppui::testing::ViewTest;
use geppui::{Theme, ThemeName};
use gpui::{Bounds, ScaledPixels, ScrollDelta, ScrollEvent, TestAppContext, point, px};

use super::tests_explorer::open_project;
use super::tests_git::{Script, open_git_window, refresh};
use crate::workbench::Workbench;

/// Where the last frame painted a ring, and the part of each that is seen.
fn rings(app: &mut ViewTest<Workbench>) -> Vec<(Bounds<ScaledPixels>, Bounds<ScaledPixels>)> {
    app.update(|_, window, cx| {
        let color = geppui::theme(cx).ring;
        let mut rings: Vec<(Bounds<ScaledPixels>, Bounds<ScaledPixels>)> = Vec::new();
        // The framework paints the sides of a line one by one, each cut out of the whole of it.
        for side in window.painted_quads() {
            let seen = side.content_mask.bounds.intersect(&side.bounds);
            if side.border_color != color || seen.is_empty() {
                continue;
            }
            match rings.iter_mut().find(|(place, _)| *place == side.bounds) {
                Some((_, whole)) => *whole = whole.union(&seen),
                None => rings.push((side.bounds, seen)),
            }
        }
        rings
    })
}

/// Puts the focus on the control `key` as the keyboard does: one ring is drawn as a line, it is at the
/// edges of the element `id`, and no part of it is cut.
fn is_whole(app: &mut ViewTest<Workbench>, key: &str, id: &str) {
    let key = key.to_owned();
    app.update(|_, window, cx| {
        let focus = geppui::focus::handle(key.clone(), window, cx);
        window.focus(&focus, cx);
        cx.notify();
    });
    app.press("f12");
    let rings = rings(app);
    let [(place, seen)] = rings[..] else {
        panic!("the rings of {key}: {rings:?}");
    };
    assert_eq!(seen, place, "the ring of {key} is cut");
    // Outside the element, or inside its border: two pixels, and what goes to the screen's own.
    let scale = app.update(|_, window, _| window.scale_factor());
    let edges = |at: Bounds<ScaledPixels>| {
        [at.left(), at.top(), at.right(), at.bottom()].map(ScaledPixels::as_f32)
    };
    let own = edges(app.bounds(id).scale(scale));
    for (ring, own) in edges(place).into_iter().zip(own) {
        assert!(
            (ring - own).abs() <= 3.0 * scale,
            "the ring of {key} is not at {id}"
        );
    }
}

/// The first control on screen whose id begins with `prefix`.
fn first(app: &mut ViewTest<Workbench>, prefix: &str) -> String {
    let mut shown = app.elements().into_iter().map(|own| own.id.to_string());
    let first = shown.find(|id| id.starts_with(prefix));
    first.unwrap_or_else(|| panic!("no `{prefix}` on screen"))
}

#[gpui::test]
fn a_category_and_a_tile_of_the_catalog_have_whole_rings(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    assert!(rings(app).is_empty(), "the pointer moved");
    is_whole(app, "catalog-category-all", "catalog-category-all");
    let tile = first(app, "catalog-tile-");
    is_whole(app, &tile, &tile);
}

#[gpui::test]
fn a_composition_of_the_first_row_has_a_whole_ring(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    app.click("catalog-tab-compositions");
    let key = "composition-tile-system:focus";
    is_whole(app, key, "composition-tile-system-focus");
}

#[gpui::test]
fn a_slot_of_main_has_a_whole_ring(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    app.click("catalog-tab-compositions");
    app.click("composition-tile-system-focus");
    let slot = first(app, "session-slot-");
    is_whole(app, &slot, &slot);
}

#[gpui::test]
fn the_widget_of_a_grip_has_a_whole_ring_at_the_edges_of_main(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    app.click("catalog-tile-host-file-editor");
    app.click("catalog-place-main");
    // The grip has the keyboard now, and the widget goes with its keys to the first corner.
    for key in ["left", "up"] {
        app.press_held(key, 100);
    }
    let corner = app.read(|wb, _| {
        let placed = wb.session.draft().placement("host:file-editor:view:main");
        placed.map(|own| (own.x, own.y))
    });
    assert_eq!(corner, Some((0.0, 0.0)));
    // The grip has a ring too, behind its own ground: that one is no line.
    let view = "host-file-editor-view-main";
    is_whole(app, &format!("grip-{view}"), &format!("frame-{view}"));
}

#[gpui::test]
fn the_button_at_the_end_of_a_history_has_a_whole_ring(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    open_git_window(app);
    app.update(|wb, _, cx| {
        wb.git.mode = GitMode::History;
        wb.git.history = Some(Page {
            snapshot: 1,
            commits: (0..60)
                .map(|id| Summary {
                    id,
                    hash: "0123456789ab".to_owned(),
                    author: "Author".to_owned(),
                    date: "2026-01-01".to_owned(),
                    subject: "A change".to_owned(),
                })
                .collect(),
            cursor: Some(1),
            detached: false,
            unborn: false,
            limited: false,
        });
        cx.notify();
    });
    app.settle();
    // To the end of the list, where it stops.
    let position = app.bounds("git-window-commit-0").center();
    let delta = ScrollDelta::Pixels(point(px(0.0), px(-100_000.0)));
    app.cx().simulate_event(ScrollEvent {
        position,
        delta,
        ..Default::default()
    });
    // A ring is a shadow behind an opaque ground, and a line of the same width around one that is not.
    app.update_appearance(|appearance| {
        let theme = appearance.theme();
        let surface = theme.surface.opacity(0.9);
        appearance.register_theme("seen-through", Theme { surface, ..theme });
        appearance.set_theme(ThemeName::custom("seen-through"));
    });
    is_whole(app, "git-window-more", "git-window-more");
}
