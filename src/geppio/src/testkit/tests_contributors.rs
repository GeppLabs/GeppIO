//! A plugin that adds to a window, as only the tests can yet: what it adds shows in every place of
//! the window, its widgets stay where they are when it leaves, and no act of the person ends
//! because of it.
use std::time::Duration;

use geppio_app_core::contributor::{Contributor, Owner};
use geppio_app_core::status::StatusItem;
use geppio_app_core::surfaces::{
    Activity, Floating, Offer, Presentation, Refused, Showing, Surface, SurfaceId, Widget,
};
use geppio_core::layout::{Region, Size};
use geppio_core::workbench::codec::drawn_id;
use geppio_core::workbench::{SessionError, WidgetType, product};
use geppio_plugin_api::{PluginId, PluginRef, Publisher, SurfaceName};
use geppio_plugin_host::{Installation, InstallationId};
use geppui::testing::ViewTest;
use geppui::{Accessible, AutomationId};
use gpui::{
    Bounds, Context, IntoElement, Pixels, Role, Styled, TestAppContext, Window, div, point, px,
};

use super::Profile;
use super::tests_layers::{drag_to, hold, release};
use crate::app_host::SWITCH_DEFER_MS;
use crate::contributed::Contributed;
use crate::i18n::{self, Msg};
use crate::identity::kebab;
use crate::workbench::Workbench;

/// The installation `number` of a plugin.
pub(super) fn owner(number: u8) -> Owner {
    owner_of("local", number)
}

/// The installation `number` of that plugin when it comes from `publisher`.
pub(super) fn owner_of(publisher: &str, number: u8) -> Owner {
    let plugin = PluginRef {
        publisher: Publisher::parse(publisher).expect("a publisher"),
        id: PluginId::parse("acme.notes").expect("a plugin id"),
    };
    let installation = InstallationId::from_bytes([number; 16]);
    Owner::of(&Installation::new(plugin, installation))
}

fn name(text: &str) -> SurfaceName {
    SurfaceName::parse(text).expect("a surface name")
}

/// What a plugin declares of a widget that can be anywhere, no smaller than `min`.
fn declared(min: Size) -> WidgetType {
    let [_, mut declared, ..] = product::types();
    declared.title = Msg::CommonNotes.into();
    declared.constraint.min = min;
    declared.constraint.default = Size::new(min.width.max(200.0), min.height.max(150.0));
    declared.constraint.regions = Region::ALL.to_vec();
    declared
}

/// The widget that the installation `by` calls `text`. What it draws has its name and its place
/// in its id.
pub(super) fn board(by: u8, text: &'static str, min: Size) -> Surface<Workbench> {
    let draw =
        move |_: &mut Workbench, showing: &Showing, _: &mut Window, _: &mut Context<Workbench>| {
            let place = match showing.at {
                Presentation::Widget { region, .. } => region.as_str(),
                Presentation::Picture { .. } => "picture",
                Presentation::Maximized => "maximized",
                Presentation::Activity => "activity",
                Presentation::Floating => "window",
                _ => "elsewhere",
            };
            let content = div().automation_id(format!("{text}-{by}-{place}"));
            let content = content.accessible(Role::Group, "Notes");
            content
                .w(px(showing.width))
                .h(px(showing.height))
                .into_any_element()
        };
    let id = SurfaceId::of_plugin(owner(by), &name(text));
    let widget = Widget::of_plugin(owner(by), &name(text), declared(min));
    Surface::of_widget(id, widget, draw).from_plugin("Notes")
}

pub(super) const LEAST: Size = Size::new(180.0, 105.0);

/// The type of that widget in the layout.
pub(super) fn type_of(by: u8, text: &'static str) -> String {
    let board = board(by, text, LEAST);
    board.widget().expect("a widget").type_id().to_owned()
}

pub(super) fn contribute(
    app: &mut ViewTest<Workbench>,
    surfaces: Vec<Surface<Workbench>>,
) -> Vec<Refused> {
    let contributed = Contributed {
        surfaces,
        ..Contributed::default()
    };
    let taken = app.update(|wb, _, cx| wb.set_contributed(contributed, cx));
    taken.expect("nothing is being dragged").surfaces
}

/// Asks for a change of the contributors in the middle of an act of the person: it is refused, and
/// neither the window nor its layout nor its status bar changes.
fn refused(app: &mut ViewTest<Workbench>, surfaces: Vec<Surface<Workbench>>) {
    let state = |app: &ViewTest<Workbench>| {
        app.read(|wb, _| {
            let shown: Vec<SurfaceId> = wb.surfaces.iter().map(|own| own.id.clone()).collect();
            let session = &wb.session;
            let items = wb.status.plugins().len();
            let types = session.registry().clone();
            (shown, items, types, session.draft().clone())
        })
    };
    let before = state(app);
    let item = StatusItem::new(owner(1), "Notes", "bell", "Unread", |_, _, _| {});
    let items = vec![item];
    let contributed = Contributed { surfaces, items };
    let taken = app.update(|wb, _, cx| wb.set_contributed(contributed, cx));
    assert_eq!(taken, Err(SessionError::GestureActive));
    assert_eq!(state(app), before);
}

/// Puts the widget of the type `type_id` in `area` from the catalog.
pub(super) fn place(app: &mut ViewTest<Workbench>, type_id: &str, area: &str) {
    app.click(&format!("catalog-tile-{}", kebab(type_id)));
    app.click(&format!("catalog-place-{area}"));
}

/// The words that the view of the type `type_id` has in the ids of its elements, with the view.
pub(super) fn view_of(app: &ViewTest<Workbench>, type_id: &str) -> (String, String) {
    app.read(|wb, _| {
        let mut views = wb.session.draft().organization.views.iter();
        let view = views.find(|view| view.type_id == type_id);
        let id = view.expect("a view of the type").id.clone();
        (kebab(&id), id)
    })
}

/// What the element `id` says to a screen reader.
pub(super) fn said(app: &mut ViewTest<Workbench>, id: &str) -> Option<String> {
    let mut elements = app.elements().into_iter();
    let own = elements.find(|element| element.id == id)?;
    own.name.map(|name| name.to_string())
}

#[gpui::test]
fn a_test_contributor_draws_in_every_slot(cx: &mut TestAppContext) {
    for area in ["main", "sidebar", "bottom"] {
        let profile = Profile::create();
        let mut app = super::open_with_profile(cx, &profile);
        let app = &mut app;
        assert_eq!(contribute(app, vec![board(1, "board", LEAST)]), []);
        app.click("edit-layout");
        place(app, &type_of(1, "board"), area);
        assert!(app.exists(&format!("board-1-{area}")), "{area}");
        app.click("edit-conclude");
        assert!(app.exists(&format!("board-1-{area}")), "{area}");
        let button = format!("maximize-{}", view_of(app, &type_of(1, "board")).0);
        assert_eq!(app.exists(&button), area == "main");
        if area == "main" {
            app.click(&button);
            assert!(app.exists("board-1-maximized") && !app.exists("board-1-main"));
        }
    }
    let mut app = super::open(cx);
    let app = &mut app;
    let everywhere = board(1, "board", LEAST)
        .with(Offer::Picture)
        .with(Offer::Activity(Activity::new(
            "board",
            Msg::CommonNotes,
            "folder",
        )))
        .with(Offer::Floating(Floating {
            key: "board".into(),
            size: (300.0, 200.0),
            step: 0.0,
        }));
    let id = everywhere.id.clone();
    assert_eq!(contribute(app, vec![everywhere]), []);
    app.click("edit-layout");
    let tile = format!("catalog-tile-{}", kebab(&type_of(1, "board")));
    let at = hold(app, &tile);
    drag_to(app, at - point(px(40.0), px(0.0)));
    app.advance(Duration::from_secs(1));
    assert!(app.exists("board-1-picture"));
    app.press("escape");
    release(app, at);
    app.click("edit-cancel");
    app.update(|wb, _, cx| wb.floating_open(&id, None, cx));
    assert!(app.exists("board-1-window"));
    app.click("app-geppio-code");
    app.advance(Duration::from_millis(SWITCH_DEFER_MS));
    app.click("code-activity-board");
    assert!(app.exists("board-1-activity"));
}

/// The frame of the view, where it is on screen.
pub(super) fn frame(app: &mut ViewTest<Workbench>, view: &str) -> Bounds<Pixels> {
    app.bounds(&format!("frame-{view}"))
}

/// The one divider on screen: that of two widgets, one above the other.
fn divider(app: &mut ViewTest<Workbench>) -> String {
    let ids = app.ids();
    let mut dividers = ids.iter().filter(|id| id.starts_with("pair-"));
    let own = dividers.next().expect("the divider of the two").to_string();
    assert!(dividers.next().is_none());
    own
}

/// The types of the two widgets of Main from the top down, each with its height in the draft, after
/// `keys` on the divider between them.
pub(super) fn heights_after(app: &mut ViewTest<Workbench>, keys: &[&str]) -> Vec<(String, f64)> {
    let divider = divider(app);
    app.update(|wb, window, cx| {
        let handle = wb.controls.handle(&divider, cx);
        window.focus(&handle, cx);
        cx.notify();
    });
    for key in keys {
        app.press(key);
    }
    app.read(|wb, _| {
        let draft = wb.session.draft();
        let mut placed: Vec<_> = draft.placements.iter().collect();
        placed.sort_by(|a, b| a.y.total_cmp(&b.y));
        let own = placed.into_iter().filter(|p| p.region == Region::Main);
        own.map(|p| (draft.type_of(&p.id).expect("a view").to_owned(), p.height))
            .collect()
    })
}

#[gpui::test]
fn removing_a_contributor_leaves_a_missing_widget(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let type_id = type_of(1, "board");
    let (view, at) = {
        let mut app = super::open_with_profile(cx, &profile);
        let app = &mut app;
        contribute(app, vec![board(1, "board", LEAST)]);
        app.click("edit-layout");
        place(app, &type_id, "main");
        app.click("edit-conclude");
        let view = view_of(app, &type_id).0;
        let at = frame(app, &view);
        assert_eq!(contribute(app, Vec::new()), []);
        assert!(!app.exists("board-1-main"));
        assert_eq!(frame(app, &view), at);
        (view, at)
    };
    // And so it is the next time that the application starts, before its plugin is known.
    let mut app = super::open_with_profile(cx, &profile);
    let app = &mut app;
    assert!(!app.read(|wb, _| wb.session.recovery()));
    assert_eq!(frame(app, &view), at);
    let notice = format!("missing-plugin-{view}");
    let reason = i18n::t(Msg::WidgetsPluginNotInstalled);
    assert_eq!(said(app, &notice).as_deref(), Some(&*reason));
    assert!(at.contains(&app.bounds(&notice).center()));
    let title = app.read(|wb, _| {
        let (_, frames, _) = wb.scene();
        i18n::current().arg(&wb.surface_called(&frames[0].surface))
    });
    assert_eq!(title, i18n::t(Msg::WidgetsUnavailable));
    // Nobody can add one or make it cover the others.
    assert!(!app.exists(&format!("maximize-{view}")));
    app.click("edit-layout");
    assert!(!app.exists(&format!("catalog-tile-{}", kebab(&type_id))));
    app.click("edit-cancel");
    // Its plugin is back, and asks for more room than the widget has.
    let larger = Size::new(at.size.width.into(), 4000.0);
    assert_eq!(contribute(app, vec![board(1, "board", larger)]), []);
    assert!(app.exists("board-1-main") && !app.exists(&notice));
    assert_eq!(frame(app, &view), at);
}

#[gpui::test]
fn a_missing_widget_moves_by_its_grip_and_can_be_removed(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    contribute(app, vec![board(1, "board", LEAST)]);
    let type_id = type_of(1, "board");
    app.click("edit-layout");
    // The Bottom has it in the draft too, so it can go back there.
    place(app, &type_id, "bottom");
    let (view, id) = view_of(app, &type_id);
    let region = |app: &ViewTest<Workbench>| {
        let id = id.clone();
        app.read(move |wb, _| wb.session.draft().placement(&id).map(|p| p.region))
    };
    let moved_to = |app: &mut ViewTest<Workbench>, area: &str| {
        app.hover(&format!("frame-{view}"));
        app.click(&format!("grip-{view}"));
        assert!(app.exists("catalog-destination"));
        app.click(&format!("catalog-place-{area}"));
    };
    moved_to(app, "main");
    assert_eq!(region(app), Some(Region::Main));
    contribute(app, Vec::new());
    assert!(app.exists(&format!("missing-plugin-{view}")));
    // Its destination opens with no tile for it, and takes it where the draft had it.
    moved_to(app, "bottom");
    assert_eq!(region(app), Some(Region::Bottom));
    moved_to(app, "main");
    assert_eq!(region(app), Some(Region::Main));
    // By the keyboard too.
    let grip = format!("grip-{view}");
    app.update(|_, window, cx| {
        let grip = geppui::focus::handle(grip.clone(), window, cx);
        window.focus(&grip, cx);
        cx.notify();
    });
    let top = |app: &ViewTest<Workbench>| {
        let id = id.clone();
        app.read(move |wb, _| wb.session.draft().placement(&id).map(|p| p.y))
    };
    let before = top(app).expect("placed");
    app.press("down");
    assert_eq!(top(app), Some(before + 10.0));
    // Removed, it leaves no tile to go back to.
    app.hover(&format!("frame-{view}"));
    app.click(&format!("remove-{view}"));
    app.click("remove-confirm");
    assert_eq!(region(app), None);
    assert!(!app.exists(&format!("frame-{view}")));
    assert_eq!(app.focused_control().as_deref(), Some("catalog-toggle"));
}

#[gpui::test]
fn two_widgets_of_plugins_that_left_are_two_elements(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    contribute(
        app,
        vec![board(1, "board", LEAST), board(2, "board", LEAST)],
    );
    app.click("edit-layout");
    let types = [type_of(1, "board"), type_of(2, "board")];
    for (type_id, area) in types.iter().zip(["main", "bottom"]) {
        place(app, type_id, area);
    }
    assert!(app.exists("board-1-main") && app.exists("board-2-bottom"));
    // One of them leaves, then the other.
    contribute(app, vec![board(2, "board", LEAST)]);
    assert!(!app.exists("board-1-main") && app.exists("board-2-bottom"));
    contribute(app, Vec::new());
    for type_id in &types {
        let notice = format!("missing-plugin-{}", view_of(app, type_id).0);
        let twice = app.elements().into_iter().filter(|e| e.id == notice);
        assert_eq!(twice.count(), 1);
    }
}

#[gpui::test]
fn a_change_of_contributors_waits_for_the_end_of_a_drag(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    let type_id = type_of(1, "board");
    contribute(app, vec![board(1, "board", LEAST)]);
    app.click("edit-layout");
    place(app, &type_id, "main");
    let view = view_of(app, &type_id).0;
    let held = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.dragging());
    // A tile of the catalog, and a widget by its heading.
    for grabbed in [
        "catalog-tile-host-terminal".to_owned(),
        format!("heading-{view}"),
    ] {
        for surfaces in [Vec::new(), vec![board(1, "board", LEAST)]] {
            let before = app.read(|wb, _| wb.session.draft().clone());
            let at = hold(app, &grabbed);
            drag_to(app, at + point(px(-40.0), px(30.0)));
            assert!(held(app), "{grabbed}");
            let here = surfaces.len();
            refused(app, surfaces.clone());
            assert!(held(app), "{grabbed}");
            app.press("escape");
            assert!(!held(app), "{grabbed}");
            release(app, at);
            app.advance(Duration::from_secs(1));
            assert_eq!(contribute(app, surfaces), []);
            let (draft, types) = app.read(|wb, _| {
                let types = wb.session.registry().types().len();
                (wb.session.draft().clone(), types)
            });
            assert_eq!(draft, before, "{grabbed}");
            assert_eq!(types, product::TYPES.len() + here);
        }
    }
}

#[gpui::test]
fn a_change_of_contributors_waits_for_the_end_of_a_dividers_drag(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    contribute(
        app,
        vec![board(1, "board", LEAST), board(2, "board", LEAST)],
    );
    app.click("edit-layout");
    for by in [1, 2] {
        place(app, &type_of(by, "board"), "main");
    }
    let before = app.read(|wb, _| wb.session.draft().clone());
    let pairs = app.read(|wb, _| wb.pairs().1.len());
    assert_eq!(pairs, 1, "one is above the other");
    let divider = divider(app);
    let at = hold(app, &divider);
    let to = at + point(px(0.0), px(15.0));
    drag_to(app, to);
    refused(app, Vec::new());
    assert!(app.read(|wb, _| wb.pairs_active()));
    release(app, to);
    assert!(!app.read(|wb, _| wb.pairs_active()));
    // The person's drag counts, and the contributors can change after it.
    let after = app.read(|wb, _| wb.session.draft().clone());
    assert_ne!(after, before);
    assert_eq!(contribute(app, Vec::new()), []);
    assert_eq!(app.read(|wb, _| wb.session.draft().clone()), after);
}

#[gpui::test]
fn a_tile_that_was_chosen_leaves_with_its_contributor(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    contribute(app, vec![board(1, "board", LEAST)]);
    app.click("edit-layout");
    app.click(&format!("catalog-tile-{}", kebab(&type_of(1, "board"))));
    assert!(app.exists("catalog-destination"));
    contribute(app, Vec::new());
    assert!(!app.exists("catalog-destination"));
    assert_eq!(app.read(|wb, _| wb.edit.catalog.destination.clone()), None);
}

/// The surfaces are registered before the layout is opened: a terminal that is smaller than a
/// terminal can be is not taken for the widget of somebody who is away.
#[gpui::test]
fn a_layout_is_judged_by_the_types_of_the_windows_surfaces(cx: &mut TestAppContext) {
    let profile = Profile::create();
    {
        let mut app = super::open_with_profile(cx, &profile);
        app.click("edit-layout");
        place(&mut app, "host:terminal", "main");
        app.click("edit-conclude");
    }
    let stored = profile.0.join("workbench.json");
    let raw = std::fs::read_to_string(&stored).expect("a stored layout");
    let width = |text: &str| {
        let from = text.find("\"width\":").expect("a width") + 8;
        let to = text[from..].find([',', '}']).expect("an end") + from;
        (from, to)
    };
    let placements = raw.find("\"placements\":[{").expect("a placement");
    let (head, tail) = raw.split_at(placements);
    let (from, to) = width(tail);
    std::fs::write(
        &stored,
        format!("{head}{}200{}", &tail[..from], &tail[to..]),
    )
    .expect("the layout is written");
    let app = super::open_with_profile(cx, &profile);
    assert!(app.read(|wb, _| wb.session.recovery()));
}

/// The model keeps apart the ids that the window would write as one.
#[test]
fn the_model_knows_how_an_id_is_drawn() {
    let ids = [
        "host:terminal:view:main",
        "HOST.Terminal__view--9",
        &type_of(1, "board"),
        "a::b..c",
        "9",
    ];
    for id in ids {
        assert_eq!(drawn_id(id), kebab(id), "{id}");
    }
}

#[test]
fn the_name_of_a_plugins_widget_is_not_the_name_of_its_surface() {
    let board = board(1, "board", LEAST);
    assert_eq!(board.id.as_str(), "board");
    assert_eq!(board.id.contributor(), Contributor::Plugin(owner(1)));
    let shown = format!("{:?}", board.id);
    let type_id = type_of(1, "board");
    assert!(!shown.contains(&type_id));
}
