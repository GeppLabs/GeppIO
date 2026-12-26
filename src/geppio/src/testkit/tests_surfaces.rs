//! The Workbench's places for its surfaces, whatever the surface is: which copy takes the input,
//! what Edit locks, what a drag shows, a widget that nothing draws, and how often each is asked
//! for. The registry's own rules are in `geppio_app_core::surfaces`.
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use geppio_app_core::surfaces::{
    FILE_EDITOR, FILE_EXPLORER, Factory, GIT_CHANGES, Offer, Presentation, Showing, Surface,
    SurfaceId, Surfaces, TERMINAL,
};
use geppui::AutomationId;
use geppui::testing::ViewTest;
use gpui::{IntoElement, ParentElement, Styled, TestAppContext, div, point, px};

use super::Profile;
use super::tests_layers::{drag_to, hold, release};
use super::tests_rest::{MEMORY_TICK, assert_at_rest};
use crate::i18n::{self, Msg};
use crate::workbench::Workbench;

/// The product's widgets, each in a region that takes it.
const WIDGETS: [(&str, &str); 4] = [
    ("host-file-explorer", "sidebar"),
    ("host-git-changes", "sidebar"),
    ("host-file-editor", "main"),
    ("host-terminal", "bottom"),
];

/// A control of the Explorer and one of Git changes, wherever they show.
const EXPLORER: &str = "explorer-pick";
const GIT: &str = "git-widget-refresh";

/// The Workbench with [`WIDGETS`], saved, out of Edit.
fn with_widgets(cx: &mut TestAppContext, profile: &Profile) -> ViewTest<Workbench> {
    let mut app = super::open_with_profile(cx, profile);
    app.click("edit-layout");
    for (tile, area) in WIDGETS {
        app.click(&format!("catalog-tile-{tile}"));
        app.click(&format!("catalog-place-{area}"));
    }
    app.click("edit-conclude");
    assert!(!app.read(|wb, _| wb.editing()));
    app
}

/// What the window's places asked for, in order.
#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<(SurfaceId, Presentation)>>>);

impl Asked {
    /// What the next frame of the window asks for.
    fn in_a_frame(&self, app: &mut ViewTest<Workbench>) -> Vec<(SurfaceId, Presentation)> {
        self.0.borrow_mut().clear();
        app.update(|_, window, _| window.refresh());
        self.0.take()
    }
}

/// How often `asked` has the surface `id`: live, and still.
fn copies(asked: &[(SurfaceId, Presentation)], id: &SurfaceId) -> (usize, usize) {
    let own = asked.iter().filter(|(asked, _)| asked == id);
    let (live, still): (Vec<_>, Vec<_>) = own.partition(|(_, at)| at.live());
    (live.len(), still.len())
}

/// Puts `change` between each entry of the window's registry and what draws it.
fn redrawn(
    app: &mut ViewTest<Workbench>,
    change: impl Fn(&SurfaceId, Factory<Workbench>) -> Factory<Workbench>,
) {
    app.update(|wb, _, cx| {
        let mut surfaces = Surfaces::default();
        for entry in crate::surfaces::entries() {
            let factory = change(&entry.id, entry.factory.clone());
            let mut entry = Surface { factory, ..entry };
            if entry.id == TERMINAL {
                entry = entry.with(Offer::Picture);
            }
            surfaces.register(entry).expect("an id of its own");
        }
        wb.surfaces = surfaces;
        cx.notify();
    });
}

/// Notes what the window asks for from now on. The terminal has a picture of its own, the other
/// widgets have none.
fn noted(app: &mut ViewTest<Workbench>) -> Asked {
    let asked = Asked::default();
    redrawn(app, |id, draw| {
        let (asked, id) = (asked.clone(), id.clone());
        Rc::new(move |wb, showing, window, cx| {
            asked.0.borrow_mut().push((id.clone(), showing.at));
            if matches!(showing.at, Presentation::Picture { .. }) {
                return div().automation_id("picture").into_any_element();
            }
            draw(wb, showing, window, cx)
        })
    });
    asked
}

#[gpui::test]
fn only_one_copy_of_a_surface_is_live(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = with_widgets(cx, &profile);
    let asked = noted(&mut app);
    let frame = asked.in_a_frame(&mut app);
    for id in [FILE_EXPLORER, GIT_CHANGES, FILE_EDITOR, TERMINAL] {
        assert_eq!(copies(&frame, &id), (1, 0), "{id:?} in {frame:?}");
    }
    // The Sidebar's peek over the docked one: the docked copies are still.
    app.update(|wb, _, cx| {
        wb.regions.floating = true;
        wb.regions.peek = true;
        cx.notify();
    });
    let frame = asked.in_a_frame(&mut app);
    for (id, expected) in [
        (FILE_EXPLORER, (1, 1)),
        (GIT_CHANGES, (1, 1)),
        (FILE_EDITOR, (1, 0)),
        (TERMINAL, (1, 0)),
    ] {
        assert_eq!(copies(&frame, &id), expected, "{id:?} in {frame:?}");
    }
    app.update(|wb, _, cx| {
        wb.regions.floating = false;
        wb.regions.peek = false;
        cx.notify();
    });
    // Maximized, the editor is not in its frame too.
    app.click("maximize-host-file-editor-view-main");
    let frame = asked.in_a_frame(&mut app);
    let editor: Vec<_> = frame.iter().filter(|(id, _)| *id == FILE_EDITOR).collect();
    assert_eq!(editor, [&(FILE_EDITOR, Presentation::Maximized)]);
}

#[gpui::test]
fn a_locked_copy_takes_no_input(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = with_widgets(cx, &profile);
    let asked = noted(&mut app);
    let documents = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.documents.registry.len());
    let before = documents(&app);
    app.click("edit-layout");
    let frame = asked.in_a_frame(&mut app);
    assert!(frame.len() == 4 && frame.iter().all(|(_, at)| at.locked()));
    app.click("code-editor-new");
    assert_eq!(documents(&app), before, "Edit has the widget");
    app.click("edit-cancel");
    let frame = asked.in_a_frame(&mut app);
    assert!(frame.len() == 4 && !frame.iter().any(|(_, at)| at.locked()));
    app.click("code-editor-new");
    assert_eq!(documents(&app), before + 1);
}

#[gpui::test]
fn a_widget_without_a_surface_keeps_its_place_in_the_layout(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = with_widgets(cx, &profile);
    let app = &mut app;
    let layout = app.read(|wb, _| wb.session.draft().clone());
    assert!(app.exists(EXPLORER) && app.exists(GIT));
    app.update(|wb, _, cx| {
        let mut surfaces = Surfaces::default();
        for entry in crate::surfaces::entries() {
            if entry.id != GIT_CHANGES {
                surfaces.register(entry).expect("an id of its own");
            }
        }
        wb.surfaces = surfaces;
        cx.notify();
    });
    assert!(app.exists(EXPLORER) && !app.exists(GIT));
    let frames = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.scene().1.len());
    assert_eq!(frames(app), 3, "nor an empty frame");
    // Nor does the catalog offer it.
    app.click("edit-layout");
    assert!(app.exists("catalog-tile-host-terminal"));
    assert!(!app.exists("catalog-tile-host-git-changes"));
    app.click("edit-cancel");
    assert_eq!(app.read(|wb, _| wb.session.draft().clone()), layout);
    app.update(|wb, _, cx| {
        wb.surfaces = crate::surfaces::built_in();
        cx.notify();
    });
    assert!(app.exists(EXPLORER) && app.exists(GIT), "it is back");
}

#[test]
fn each_widget_type_of_the_product_has_a_surface_of_the_same_title() {
    let surfaces = crate::surfaces::built_in();
    for locale in [i18n::Locale::PtBr, i18n::Locale::En] {
        geppio_app_core::text::preset(locale);
        for product in geppio_core::workbench::product::types() {
            let surface = surfaces.of_type(&product.id);
            let title = i18n::current().arg(&product.title);
            assert_eq!(surface.map(Surface::title), Some(title), "{}", product.id);
        }
    }
}

#[gpui::test]
fn only_a_surface_that_can_be_maximized_has_the_button(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = with_widgets(cx, &profile);
    let button = "maximize-host-file-editor-view-main";
    assert!(app.exists(button));
    app.update(|wb, _, cx| {
        let mut surfaces = Surfaces::default();
        for mut entry in crate::surfaces::entries() {
            entry.declaration.offers.retain(|o| *o != Offer::Maximized);
            surfaces.register(entry).expect("an id of its own");
        }
        wb.surfaces = surfaces;
        cx.notify();
    });
    assert!(!app.exists(button) && app.exists("code-editor-new"));
}

#[gpui::test]
fn a_maximized_surface_scrolls_unless_it_does_so_by_itself(cx: &mut TestAppContext) {
    for scrolls in [false, true] {
        let profile = Profile::create();
        let mut app = with_widgets(cx, &profile);
        app.update(|wb, _, cx| {
            let mut surfaces = Surfaces::default();
            for mut entry in crate::surfaces::entries() {
                for offer in &mut entry.declaration.offers {
                    if let Offer::Widget(widget) = offer {
                        widget.scrolls = scrolls;
                    }
                }
                entry.factory = Rc::new(|_, showing, _, _| {
                    let content = div().h(px(showing.height * 3.0));
                    content.into_any_element()
                });
                surfaces.register(entry).expect("an id of its own");
            }
            wb.surfaces = surfaces;
            cx.notify();
        });
        app.click("maximize-host-file-editor-view-main");
        let reach = app.update(|wb, _, _| {
            let id = wb.maximized_surface().expect("maximized").to_owned();
            wb.scroll_handle(&format!("maximized-{id}")).max_offset().y
        });
        assert_eq!(reach > px(0.0), !scrolls, "{reach:?}");
    }
}

#[gpui::test]
fn a_dragged_widget_is_an_empty_frame_or_the_picture_of_its_own(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    let asked = noted(app);
    for (tile, _) in WIDGETS {
        let at = hold(app, &format!("catalog-tile-{tile}"));
        drag_to(app, at - point(px(40.0), px(0.0)));
        // Held still until what the pick-up and the areas under it move is over: one frame then
        // asks for the picture once.
        app.advance(Duration::from_secs(1));
        let own = tile == "host-terminal";
        assert_eq!(app.exists("picture"), own, "{tile}");
        let picture = (TERMINAL, Presentation::Picture { compact: false });
        assert_eq!(
            asked.in_a_frame(app),
            Vec::from_iter(own.then_some(picture))
        );
        app.press("escape");
        release(app, at);
        assert!(!app.exists("picture"));
    }
}

#[gpui::test]
fn a_place_that_no_entry_offers_has_the_placeholder_and_a_picture_is_empty(
    cx: &mut TestAppContext,
) {
    let nobody = SurfaceId::new_static("nobody");
    let profile = Profile::create();
    let mut app = with_widgets(cx, &profile);
    let app = &mut app;
    let title = app.read(|wb, _| wb.surface_title(&nobody));
    assert_eq!(title, i18n::t(Msg::WidgetsTestWidget));
    assert!(!app.read(|wb, _| wb.surface_scrolls(&nobody)));
    // The height of what `id` draws in the place that the frame of Git changes gives it.
    let mut height = |id: &SurfaceId, at: Option<Presentation>| {
        redrawn(app, |own, draw| {
            if *own != GIT_CHANGES {
                return draw;
            }
            let id = id.clone();
            Rc::new(move |wb, showing, window, cx| {
                let at = at.unwrap_or(showing.at);
                let showing = Showing { at, ..*showing };
                let content = wb.surface_content(&id, showing, window, cx);
                let content = div().automation_id("drawn").child(content);
                content.into_any_element()
            })
        });
        app.bounds("drawn").size.height
    };
    // One line of text.
    assert_eq!(height(&nobody, None), px(17.0));
    let picture = Some(Presentation::Picture { compact: false });
    for id in [nobody, FILE_EXPLORER, GIT_CHANGES, FILE_EDITOR] {
        assert_eq!(height(&id, picture), px(0.0), "{id:?}");
    }
}

#[gpui::test]
fn a_frame_asks_for_each_surface_once_and_a_window_at_rest_for_none(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = with_widgets(cx, &profile);
    let asked = noted(&mut app);
    let mut frame = asked.in_a_frame(&mut app);
    frame.sort_by(|(a, _), (b, _)| a.as_str().cmp(b.as_str()));
    let ids: Vec<_> = frame.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        ["file-editor", "file-explorer", "git-changes", "terminal"]
    );
    // What the steps so far left comes due.
    app.fire_timers();
    assert_at_rest(&mut app, &[]);
    // That check draws the window by itself; from here on only the window could.
    asked.0.borrow_mut().clear();
    for tick in MEMORY_TICK {
        app.elapse(tick);
    }
    assert_eq!(asked.0.take(), []);
    // The id in a frame of the scene is the text of its entry, not a copy.
    app.read(|wb, _| {
        let (_, frames, _) = wb.scene();
        assert_eq!(frames.len(), 4);
        for frame in frames {
            let entry = wb.surfaces.get(&frame.surface).expect("registered");
            assert!(std::ptr::eq(frame.surface.as_str(), entry.id.as_str()));
        }
    });
}
