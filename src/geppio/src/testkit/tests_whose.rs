//! Whose a widget is: a plugin gives its widget any title, and the plugin's own name stands beside
//! it wherever the window names it. Only GeppIO's own widgets say GeppIO.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use geppio_app_core::surfaces::{Presentation, Surface};
use geppui::testing::ViewTest;
use gpui::{IntoElement, TestAppContext, div, point, px, size};

use super::Profile;
use super::tests_contributors::{LEAST, board, contribute, frame, place, said, type_of, view_of};
use super::tests_layers::{drag_to, hold, release};
use super::turned::Turned;
use crate::i18n::{self, Msg, Text};
use crate::identity::kebab;
use crate::workbench::Workbench;

/// The window over `profile`, in Edit, with the widget of the plugin "Almanac" in `area`.
fn with_one(cx: &mut TestAppContext, profile: &Profile, area: &str) -> ViewTest<Workbench> {
    let mut app = super::open_with_profile(cx, profile);
    let own = board(1, "board", LEAST).from_plugin("Almanac");
    assert_eq!(contribute(&mut app, vec![own]), []);
    app.click("edit-layout");
    place(&mut app, &type_of(1, "board"), area);
    app
}

fn focus(app: &mut ViewTest<Workbench>, id: &str) {
    let id = id.to_owned();
    app.update(|_, window, cx| {
        let handle = geppui::focus::handle(id, window, cx);
        window.focus(&handle, cx);
    });
}

/// The id of the name of the plugin in the frame that `place` starts the name of.
fn name_in(place: &str, view: &str) -> String {
    format!("widget-plugin-{place}{view}")
}

#[gpui::test]
fn every_frame_of_a_plugins_widget_says_its_name(cx: &mut TestAppContext) {
    for area in ["main", "sidebar", "bottom"] {
        let profile = Profile::create();
        let mut app = with_one(cx, &profile, area);
        let app = &mut app;
        let view = view_of(app, &type_of(1, "board")).0;
        let own = name_in("", &view);
        assert_eq!(
            said(app, &own).as_deref(),
            Some("Almanac"),
            "{area} in Edit"
        );
        app.click("edit-conclude");
        assert_eq!(said(app, &own).as_deref(), Some("Almanac"), "{area}");
        let (name, around) = (app.bounds(&own), frame(app, &view));
        assert!(
            around.contains(&name.origin) && around.contains(&name.bottom_right()),
            "{area}: {name:?} in {around:?}"
        );
        if area == "main" {
            app.click(&format!("maximize-{view}"));
            let over = name_in("maximized-", &view);
            assert_eq!(said(app, &over).as_deref(), Some("Almanac"));
        }
        if area == "sidebar" {
            app.update(|wb, _, cx| {
                wb.regions.floating = true;
                wb.regions.peek = true;
                cx.notify();
            });
            let floating = name_in("floating-", &view);
            assert_eq!(said(app, &floating).as_deref(), Some("Almanac"));
        }
    }
}

/// What is dragged has the name too, from the catalog and from its place.
#[gpui::test]
fn what_is_dragged_says_its_plugin(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = with_one(cx, &profile, "main");
    let app = &mut app;
    let (view, _) = view_of(app, &type_of(1, "board"));
    let picture = name_in("picture-", &view);
    assert!(!app.exists(&picture));
    app.hover(&format!("frame-{view}"));
    let at = hold(app, &format!("grip-{view}"));
    drag_to(app, at + point(px(40.0), px(40.0)));
    app.advance(Duration::from_secs(1));
    assert_eq!(said(app, &picture).as_deref(), Some("Almanac"));
    app.press("escape");
    release(app, at);
}

#[gpui::test]
fn the_catalog_and_the_form_of_a_bar_say_whose_a_widget_is(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    let own = board(1, "board", LEAST).from_plugin("Almanac");
    assert_eq!(contribute(app, vec![own]), []);
    app.click("edit-layout");
    let tile = format!("catalog-tile-{}", kebab(&type_of(1, "board")));
    let title = i18n::t(Msg::CommonNotes);
    let named = i18n::f(Msg::WorkbenchPluginItem, &["Almanac", &title]);
    assert_eq!(said(app, &tile).as_deref(), Some(&*named));
    let terminal = said(app, "catalog-tile-host-terminal").expect("GeppIO's own");
    assert!(!terminal.contains("Plugin"), "{terminal}");
    app.click("edit-cancel");
    app.click("new-bar");
    let owner = format!("bar-widget-plugin-{}", kebab(&type_of(1, "board")));
    assert_eq!(said(app, &owner).as_deref(), Some("Almanac"));
    assert!(!app.exists("bar-widget-plugin-host-file-explorer"));
}

/// The window says GeppIO of its own widgets alone, whatever a plugin is called: whose a widget is
/// comes from who registered it.
#[gpui::test]
fn a_plugin_called_host_is_not_shown_as_geppio(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    let own = board(1, "board", LEAST).from_plugin("host");
    assert_eq!(contribute(app, vec![own]), []);
    app.click("edit-layout");
    let tile = format!("catalog-tile-{}", kebab(&type_of(1, "board")));
    let finds = |app: &mut ViewTest<Workbench>, text: &str| {
        let text = text.to_owned();
        app.update(|wb, _, cx| {
            wb.edit.catalog.search = text;
            cx.notify();
        });
        app.exists(&tile)
    };
    assert!(finds(app, "host"));
    assert!(!finds(app, "geppio"));
    assert!(app.exists("catalog-tile-host-terminal"));
}

// ---- A widget with the title of one of GeppIO's ---------------------------------------------

/// The title and the name of the plugin, each with a character that is shown as a mark: what is
/// drawn with one is what [`Turned`] lists.
const TWIN: &str = "Term\u{202e}inal";
const TWIN_SHOWN: &str = "Term\u{fffd}inal";
const PLUGIN: &str = "Al\u{202e}manac";

/// The window in Edit, with a widget of a plugin that calls it [`TWIN`].
struct Twin {
    app: ViewTest<Workbench>,
    drawn: Turned,
    /// What the widget is called.
    called: String,
    _profile: Profile,
}

impl Twin {
    fn new(cx: &TestAppContext) -> Twin {
        let (mut cx, drawn) = Turned::listen(cx);
        let profile = Profile::create();
        let mut app = super::open_with_profile(&mut cx, &profile);
        let own = board(1, "board", LEAST);
        let (id, mut widget) = (own.id.clone(), own.widget().expect("a widget").clone());
        widget.declared.title = TWIN.into();
        let own = Surface::of_widget(id, widget, |_, _, _, _| div().into_any_element());
        assert_eq!(contribute(&mut app, vec![own.from_plugin(PLUGIN)]), []);
        app.click("edit-layout");
        let called = Text::with(Msg::WorkbenchPluginItem, [PLUGIN, TWIN]);
        Twin {
            app,
            drawn,
            called: i18n::text(&called).to_string(),
            _profile: profile,
        }
    }

    /// The same, with the widget in Main. Gives the words of its view in the ids too.
    fn placed(cx: &TestAppContext) -> (Twin, String) {
        let mut twin = Twin::new(cx);
        place(&mut twin.app, &type_of(1, "board"), "main");
        let view = view_of(&twin.app, &type_of(1, "board")).0;
        (twin, view)
    }

    /// The sentence `msg` about the widget.
    fn about(&self, msg: Msg) -> String {
        let called = Text::with(Msg::WorkbenchPluginItem, [PLUGIN, TWIN]);
        i18n::text(&Text::new(msg).arg(called)).to_string()
    }

    /// Nothing that is on screen in `place` has the title without whose it is, neither what a screen
    /// reader says nor what was drawn since the last time. Only a line of its own can be the title
    /// alone, as in the three places that have the name beside it. Gives what was drawn.
    #[track_caller]
    fn names(&mut self, place: &str) -> BTreeSet<String> {
        self.app.settle();
        let drawn = self.drawn.take();
        let called = self.called.clone();
        let bare = |text: &str| text.contains(TWIN_SHOWN) && !text.contains(&called);
        for text in &drawn {
            assert!(!bare(text) || text == TWIN_SHOWN, "{place} draws {text:?}");
        }
        for shown in self.app.elements() {
            let read = [&shown.name, &shown.description, &shown.value];
            for text in read.into_iter().flatten() {
                assert!(!bare(text), "{place}: {} is {text:?}", shown.id);
            }
        }
        drawn
    }

    /// What is drawn with the pointer at rest on `id`: its tooltip.
    #[track_caller]
    fn tooltip(&mut self, id: &str) -> BTreeSet<String> {
        self.names("before the tooltip");
        self.app.hover(id);
        self.app.advance(Duration::from_millis(600));
        self.names(id)
    }

    fn said(&mut self, id: &str) -> Option<String> {
        said(&mut self.app, id)
    }
}

#[gpui::test]
fn the_catalog_says_whose_a_twin_is(cx: &mut TestAppContext) {
    let mut twin = Twin::new(cx);
    let tile = format!("catalog-tile-{}", kebab(&type_of(1, "board")));
    let called = twin.called.clone();
    assert_eq!(twin.said(&tile), Some(called.clone()));
    // The label is in the middle of the tile, and may not have room for all of it.
    assert!(twin.tooltip(&tile).contains(&called));
    twin.app.click(&tile);
    let asks = twin.about(Msg::EditDestinationTitle);
    assert!(twin.names("where it is to go").contains(&asks));
    twin.app.click("catalog-place-main");
    let view = view_of(&twin.app, &type_of(1, "board")).0;
    let presence = twin.said(&format!("catalog-presence-{view}"));
    assert!(presence.is_some_and(|says| says.contains(&called)));
    twin.names("in its place");
}

#[gpui::test]
fn the_controls_of_a_twin_say_whose_it_is(cx: &mut TestAppContext) {
    let (mut twin, view) = Twin::placed(cx);
    let grip = format!("grip-{view}");
    assert_eq!(twin.said(&grip), Some(twin.about(Msg::EditMoveWidget)));
    let remove = twin.said(&format!("remove-{view}"));
    assert_eq!(remove, Some(twin.about(Msg::CommonRemoveNamed)));
    // What a screen reader says after a move by the keys, which the elements on screen do not list.
    focus(&mut twin.app, &grip);
    let ty = type_of(1, "board");
    let id = view_of(&twin.app, &ty).1;
    let described = |twin: &Twin| {
        twin.app.read(|wb, cx| {
            let own = wb.surfaces.of_type(&ty).expect("it is there");
            wb.grip_description(&id, &own.called(), cx)
        })
    };
    let hint = described(&twin);
    twin.app.press("down");
    let moved = described(&twin);
    assert!(moved != hint && moved.contains(&twin.called), "{moved}");
    twin.names("moved");
    twin.app.click("edit-conclude");
    let maximize = format!("maximize-{view}");
    for msg in [Msg::WidgetsMaximizeNamed, Msg::WidgetsRestoreNamed] {
        let about = twin.about(msg);
        assert_eq!(twin.said(&maximize).as_deref(), Some(&*about));
        assert!(twin.tooltip(&maximize).contains(&about));
        twin.app.click(&maximize);
        twin.app.advance(Duration::from_secs(1));
    }
}

#[gpui::test]
fn a_twin_that_trades_places_says_whose_it_is(cx: &mut TestAppContext) {
    let (mut twin, view) = Twin::placed(cx);
    place(&mut twin.app, "host:file-explorer", "sidebar");
    let both = [type_of(1, "board"), "host:file-explorer".to_owned()];
    let both = both.map(|own| view_of(&twin.app, &own).1);
    twin.app.update(|wb, _, cx| {
        for id in &both {
            wb.toggle_swap_selection(id, cx);
        }
    });
    let swap = format!("swap-{view}");
    assert_eq!(twin.said(&swap), Some(twin.about(Msg::EditSwapNamed)));
    twin.names("chosen to trade places");
    let at = hold(&mut twin.app, &swap);
    drag_to(&mut twin.app, at + point(px(40.0), px(40.0)));
    let carried = twin.names("as it is carried");
    assert!(carried.contains(&twin.called), "{carried:?}");
    twin.app.press("escape");
    release(&mut twin.app, at);
}

/// The three places that have the title and the name of the plugin side by side: what is cut there
/// is whole in the tooltip of the heading and of the tile, and the third cuts nothing.
#[gpui::test]
fn where_the_two_are_side_by_side_both_are_there(cx: &mut TestAppContext) {
    let (mut twin, view) = Twin::placed(cx);
    twin.app.click("edit-conclude");
    let (name, called) = (name_in("", &view), twin.called.clone());
    assert!(twin.tooltip(&name).contains(&called));
    twin.app.click("new-bar");
    let form = twin.names("the form of a bar");
    let (title, plugin) = (TWIN_SHOWN, "Al\u{fffd}manac");
    assert!(form.contains(title) && form.contains(plugin), "{form:?}");
}

/// The smallest frame that a widget can have, with its button: the title has its beginning there,
/// and the name what is left.
#[gpui::test]
fn the_name_is_in_the_smallest_frame(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = super::open_with_profile(cx, &profile);
    let app = &mut app;
    let own = board(1, "board", LEAST);
    let (id, mut widget) = (own.id.clone(), own.widget().expect("a widget").clone());
    widget.declared.title = "Everything that was noted since the beginning of it".into();
    widget.declared.constraint.default = LEAST;
    let own = Surface::of_widget(id, widget, |_, _, _, _| div().into_any_element());
    contribute(app, vec![own.from_plugin("Almanac of the year")]);
    app.click("edit-layout");
    place(app, &type_of(1, "board"), "main");
    let view = view_of(app, &type_of(1, "board")).0;
    app.click("edit-conclude");
    // A frame is wide in proportion to Main: the window gets narrower until this one is at its
    // least.
    let least = |app: &mut ViewTest<Workbench>, width: f32| {
        app.cx().simulate_resize(size(px(width), px(super::SIZE.1)));
        app.settle();
        let over = frame(app, &view).size.width / px(1.0) - LEAST.width as f32;
        over.abs() < 1.0
    };
    let mut widths = (4_u8..=12).rev().map(|n| f32::from(n) * 100.0);
    assert!(
        widths.any(|width| least(app, width)),
        "{:?}",
        frame(app, &view)
    );
    let around = frame(app, &view);
    let name = app.bounds(&name_in("", &view));
    let button = app.bounds(&format!("maximize-{view}"));
    // The room of 16 letters, after the edge of the heading and before the space between the two.
    assert!(
        name.left() >= around.left() + px(11.0 + 80.0 + 8.0),
        "{name:?}"
    );
    assert!(name.size.width > px(20.0), "{name:?}");
    assert!(name.right() <= button.left(), "{name:?}, {button:?}");
}

/// A peek that was open leaves its copy of the Sidebar in the frame, closed. Edit docks the
/// Sidebar, and it is the docked one that shows the widgets then.
#[gpui::test]
fn the_sidebar_that_was_peeked_shows_its_plugin_in_edit(cx: &mut TestAppContext) {
    type Asked = Rc<RefCell<Vec<(bool, bool)>>>;
    let asked = Asked::default();
    let profile = Profile::create();
    let mut app = super::open_with_profile(cx, &profile);
    let app = &mut app;
    let own = board(1, "board", LEAST);
    let (id, widget) = (own.id.clone(), own.widget().expect("a widget").clone());
    let notes = Rc::clone(&asked);
    let own = Surface::of_widget(id, widget, move |_, showing, _, _| {
        if let Presentation::Widget { live, locked, .. } = showing.at {
            notes.borrow_mut().push((live, locked));
        }
        div().into_any_element()
    });
    contribute(app, vec![own.from_plugin("Almanac")]);
    app.click("edit-layout");
    place(app, &type_of(1, "board"), "sidebar");
    app.click("edit-conclude");
    let shown = |app: &mut ViewTest<Workbench>| {
        asked.borrow_mut().clear();
        app.update(|_, window, _| window.refresh());
        asked.take()
    };
    app.update(|wb, _, cx| {
        wb.regions.floating = true;
        wb.regions.peek = true;
        cx.notify();
    });
    // The docked copy is drawn first.
    assert_eq!(shown(app), [(false, false), (true, false)]);
    app.update(|wb, _, cx| {
        wb.regions.close_peek();
        cx.notify();
    });
    app.click("edit-layout");
    assert!(app.read(|wb, _| wb.editing() && wb.regions.floating));
    assert_eq!(shown(app), [(true, true), (false, true)]);
}
