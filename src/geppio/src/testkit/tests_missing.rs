//! What a person sees of a widget that nobody contributes: in its place in the layout, at the
//! divider beside it, and in the dialogs that import a composition with one and that delete the
//! last bar it is in.
use std::time::Duration;

use geppio_app_core::toasts::TOAST_MS;
use geppio_core::layout::{Region, Size};
use geppio_core::workbench::compositions::capture_current_composition;
use geppio_core::workbench::portable::{parse_portable_text, serialize_portable_layout};
use geppio_core::workbench::portable_compositions::export_portable_composition;
use geppio_core::workbench::{UserBar, product, update_bar};
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::tests_contributors::{
    LEAST, board, contribute, frame, heights_after, place, said, type_of, view_of,
};
use super::tests_layers::still;
use super::{Profile, drawn};
use crate::i18n::{self, Msg};
use crate::workbench::Workbench;

/// A type that only a later version of GeppIO has.
const LATER: &str = "host:later";

/// Leaves in `profile` a layout of a later GeppIO: its widget is in Main with one of a plugin
/// that is not here, one above the other.
fn saved_by_a_later_geppio(cx: &mut TestAppContext, profile: &Profile) {
    let types = [type_of(1, "board"), type_of(2, "board")];
    {
        let mut app = super::open_with_profile(cx, profile);
        let app = &mut app;
        contribute(
            app,
            vec![board(1, "board", LEAST), board(2, "board", LEAST)],
        );
        app.click("edit-layout");
        for type_id in &types {
            place(app, type_id, "main");
        }
        app.click("edit-conclude");
    }
    let stored = profile.0.join("workbench.json");
    let raw = std::fs::read_to_string(&stored).expect("a stored layout");
    assert!(raw.contains(&types[0]));
    std::fs::write(&stored, raw.replace(&types[0], LATER)).expect("the layout is written");
}

#[gpui::test]
fn a_widget_of_a_later_geppio_says_so_in_its_place(cx: &mut TestAppContext) {
    let profile = Profile::create();
    saved_by_a_later_geppio(cx, &profile);
    let mut app = super::open_with_profile(cx, &profile);
    let app = &mut app;
    assert!(!app.read(|wb, _| wb.session.recovery()));
    let away = type_of(2, "board");
    for (type_id, kind, reason) in [
        (LATER, "widget", Msg::WidgetsUnknownWidget),
        (away.as_str(), "plugin", Msg::WidgetsPluginNotInstalled),
    ] {
        let view = view_of(app, type_id).0;
        let notice = format!("missing-{kind}-{view}");
        assert_eq!(said(app, &notice).as_deref(), Some(&*i18n::t(reason)));
        let at = app.bounds(&notice).center();
        assert!(frame(app, &view).contains(&at), "{type_id}");
    }
}

/// It gets no smaller than its layout has it, so a key asks for that and not for less.
#[gpui::test]
fn home_on_a_divider_stops_at_the_size_that_a_later_geppio_saved(cx: &mut TestAppContext) {
    let profile = Profile::create();
    saved_by_a_later_geppio(cx, &profile);
    let mut app = super::open_with_profile(cx, &profile);
    let app = &mut app;
    app.click("edit-layout");
    let before = heights_after(app, &[]);
    // The key that makes it higher where it is, and the one that asks for its least height.
    let (at, higher, least) = if before[0].0 == LATER {
        (0, "down", "home")
    } else {
        (1, "up", "end")
    };
    let after = heights_after(app, &[higher]);
    assert!(after[at].1 > before[at].1, "{before:?} {after:?}");
    assert_eq!(heights_after(app, &[least]), before);
}

/// The dialog says that a widget is unavailable, and not what its file calls it.
#[gpui::test]
fn an_import_says_in_its_dialog_that_a_widget_is_unavailable(cx: &mut TestAppContext) {
    let (mut cx, drawn) = drawn::application(cx);
    let mut app: ViewTest<Workbench> = super::open(&mut cx);
    let app = &mut app;
    app.click("edit-layout");
    place(app, "host:terminal", "main");
    let line = format!(
        "{} — {}",
        i18n::t(Msg::WidgetsUnavailable),
        i18n::t(Msg::CompositionsDependencyUnavailable)
    );
    assert!(!drawn.take().contains(&line));
    let named = "plugin:0:terminal";
    app.update(|wb, _, cx| {
        let (id, scopes) = ("composition:1", [Region::Main]);
        let own = capture_current_composition(wb.session.draft(), id, "Mine", &scopes, false, &[]);
        let recipe = export_portable_composition(&own, wb.session.registry()).expect("a recipe");
        let text = serialize_portable_layout(&recipe).replace("host:terminal", named);
        wb.preview_recipe(parse_portable_text(&text).expect("a recipe"), cx);
    });
    app.settle();
    let shown = drawn.take();
    assert!(shown.contains(&line), "{shown:?}");
    assert!(!shown.iter().any(|text| text.contains(named)));
}

/// The question says that an unavailable widget goes with its last bar, and so it does.
#[gpui::test]
fn the_question_before_an_archived_bar_is_deleted_says_what_goes(cx: &mut TestAppContext) {
    let (mut cx, drawn) = drawn::application(cx);
    let mut app: ViewTest<Workbench> = super::open(&mut cx);
    let app = &mut app;
    contribute(app, vec![board(1, "board", LEAST)]);
    app.click("edit-layout");
    let (own, away) = (product::TYPES[1], type_of(1, "board"));
    let bar = UserBar {
        id: "bar:test".into(),
        name: "Tools".into(),
        user_named: true,
        icon: "widgets".into(),
        archived: false,
        members: vec![own.into(), away.clone()],
        positions: Default::default(),
    };
    app.update(|wb, _, cx| {
        let store = &mut wb.store.waited();
        let saved = wb.session.save_bar(&bar, &wb.ports.surfaces, store);
        assert_eq!(saved, Ok(()), "{:?}", wb.session.message());
        let archived = UserBar {
            archived: true,
            ..bar
        };
        let next = update_bar(wb.session.draft(), &archived).expect("it can be archived");
        let saved = wb.session.commit_organization(next, store);
        saved.expect("the archived bar in the draft");
        cx.notify();
    });
    contribute(app, Vec::new());
    // What Edit says of it is over the window for some seconds.
    app.advance(Duration::from_millis(TOAST_MS as u64));
    app.click("saved-bars");
    still(app, "bars-library");
    app.click("bar-filter-archived");
    still(app, "bars-library");
    app.click("bar-card-more-bar-test");
    let question = i18n::t(Msg::BarsDeleteArchivedMessage).to_string();
    assert!(!drawn.take().contains(&question));
    // The menu has the keyboard at its first item, and this is the second.
    app.press("down");
    app.press("enter");
    let shown = drawn.take();
    assert!(shown.contains(&question), "{shown:?}");
    let has = |app: &ViewTest<Workbench>, type_id: &str| {
        app.read(|wb, _| {
            let mut views = wb.session.draft().organization.views.iter();
            views.any(|view| view.type_id == type_id)
        })
    };
    assert!(has(app, own) && has(app, &away));
    app.click("bar-delete-confirm");
    assert!(has(app, own) && !has(app, &away));
}

/// What the plugin declares now is where a key stops, though what is there may be smaller.
#[gpui::test]
fn home_and_end_on_a_divider_stop_at_what_a_plugin_declares(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    let least = Size::new(LEAST.width, 120.0);
    contribute(
        app,
        vec![board(1, "board", least), board(2, "board", least)],
    );
    app.click("edit-layout");
    for by in [1, 2] {
        place(app, &type_of(by, "board"), "main");
    }
    let mut heights = |keys: &[&str]| -> Vec<f64> {
        let placed = heights_after(app, keys).into_iter();
        placed.map(|(_, height)| height).collect()
    };
    let before = heights(&[]);
    assert!(before.iter().all(|height| *height > least.height));
    let rest = before.iter().sum::<f64>() - least.height;
    assert_eq!(heights(&["home"]), [least.height, rest]);
    assert_eq!(heights(&["end"]), [rest, least.height]);
}
