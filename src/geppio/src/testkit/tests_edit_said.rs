//! What a screen reader says in Edit ([`crate::said`]): each message of the toast once, when it
//! comes, and again when the same thing happens again; what stays in the toast, when it comes to
//! stay. The toast itself is only read. A dialog of the library says what nothing else does.
use std::slice::from_ref;
use std::time::Duration;

use geppio_core::layout::Region;
use geppio_core::workbench::model::limits::COMPOSITIONS;
use geppio_core::workbench::model::{Composition, CompositionMode};
use geppio_core::workbench::portable::PortableLayout;
use geppui::Announce;
use geppui::testing::ViewTest;
use gpui::{TestAppContext, px, size};

use super::tests_said::{Voice, says, so};
use crate::compositions_view::{ImportPreview, Mapping};
use crate::edit::EditUi;
use crate::i18n::Msg;
use crate::workbench::Workbench;

const TOAST: &str = "toast";
const HEADING: &str = "heading-host-file-editor-view-main";

/// The file editor's widget is in the main area, in Edit, and the Workbench has the keyboard: the
/// button that placed the widget left the screen with its box.
fn places_a_widget(app: &mut ViewTest<Workbench>) {
    app.click("edit-layout");
    app.click("catalog-tile-host-file-editor");
    app.click("catalog-place-main");
    app.update(|wb, window, cx| window.focus(&wb.focus.clone(), cx));
}

#[gpui::test]
fn the_toast_is_said_each_time_and_only_read_where_it_shows(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    let mut voice = Voice::of(app);
    let started = so(Announce::Status, Msg::EditStarted);
    app.click("edit-layout");
    assert_eq!(voice.said(app), from_ref(&started));
    assert_eq!(
        says(app, TOAST),
        Some(so(Announce::Quiet, Msg::EditStarted))
    );
    let again = |app: &mut ViewTest<Workbench>| {
        app.update(|wb, _, cx| {
            let now = geppui::now(cx);
            wb.edit.toast(&Msg::EditStarted.into(), now);
            cx.notify();
        });
        app.settle();
    };
    // While it shows the same message is the same one; once it has gone it is another.
    again(app);
    assert_eq!(voice.said(app), []);
    app.advance(Duration::from_millis(EditUi::TOAST_MS as u64));
    assert!(!app.exists(TOAST));
    assert_eq!(voice.said(app), []);
    again(app);
    assert_eq!(voice.said(app), [started]);
}

/// A gesture hides the toast. What its end did is said then, the same words as before too.
#[gpui::test]
fn the_end_of_a_gesture_is_said_each_time(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    places_a_widget(app);
    app.advance(Duration::from_millis(EditUi::TOAST_MS as u64));
    let mut voice = Voice::of(app);
    let canceled = so(Announce::Status, Msg::EditGestureCancelled);
    for time in 1..=2 {
        let from = app.bounds(HEADING).center();
        let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
        app.cx().simulate_mouse_down(from, left, none);
        app.settle();
        let below = |by: f32| from + gpui::point(px(0.0), px(by));
        let to = below(40.0);
        // It lifts while the pointer is still over the heading.
        for at in [below(20.0), to] {
            app.cx().simulate_mouse_move(at, left, none);
            app.settle();
        }
        // What comes meanwhile waits for the end, as the toast does.
        let copied = Msg::DocumentsDraftCopied;
        app.update(|wb, _, cx| {
            let now = geppui::now(cx);
            wb.edit.toast(&copied.into(), now);
            cx.notify();
        });
        app.settle();
        assert!(
            app.read(|wb, _| wb.edit.gesture_running()),
            "gesture {time}"
        );
        assert_eq!(voice.said(app), [], "gesture {time}");
        app.press("escape");
        app.cx().simulate_mouse_up(to, left, none);
        app.settle();
        assert_eq!(voice.said(app), from_ref(&canceled), "gesture {time}");
        // The widget flies back, and the toast still shows.
        app.advance(Duration::from_millis(400));
        assert!(app.exists(TOAST));
    }
}

/// The window becomes too small for what is in it: the warning stays in the toast, and is said as
/// it comes.
#[gpui::test]
fn a_warning_that_stays_is_said_when_it_comes(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    places_a_widget(app);
    app.advance(Duration::from_millis(EditUi::TOAST_MS as u64));
    let mut voice = Voice::of(app);
    let (width, height) = super::SIZE;
    let small = so(Announce::Status, Msg::EditRegionTooSmall);
    for _ in 0..2 {
        app.cx()
            .simulate_resize(size(px(width / 2.0), px(height / 2.0)));
        app.settle();
        assert!(app.read(|wb, _| wb.geometry_warning()));
        assert_eq!(voice.said(app), from_ref(&small));
        app.advance(Duration::from_millis(EditUi::TOAST_MS as u64));
        assert!(app.exists(TOAST), "it stays");
        assert_eq!(voice.said(app), []);
        app.cx().simulate_resize(size(px(width), px(height)));
        app.settle();
        assert!(!app.read(|wb, _| wb.geometry_warning()));
        assert_eq!(voice.said(app), []);
    }
}

/// The widgets that a recipe names changed while its dialog is open, or the library is full:
/// nothing else shows that, so the dialog says it. What the toast says too is only read there.
#[gpui::test]
fn a_dialog_of_the_library_says_what_nothing_else_does(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let app = &mut app;
    app.click("edit-layout");
    let item = Composition {
        id: "composition:test".into(),
        name: "test".into(),
        system: false,
        scopes: vec![Region::Main],
        reference: Default::default(),
        placements: Vec::new(),
        views: Vec::new(),
        mode: CompositionMode::Format,
        format: Vec::new(),
        chrome: None,
        groups: None,
        portable: None,
    };
    let recipe = PortableLayout {
        name: item.name.clone(),
        mode: item.mode,
        scopes: item.scopes.clone(),
        reference: Vec::new(),
        chrome: (None, None),
        format: Vec::new(),
        views: Vec::new(),
        placements: Vec::new(),
        groups: Vec::new(),
    };
    let changed = Msg::CompositionsPresentationsChanged;
    let started = Msg::EditStarted;
    for (stale, expected) in [
        (false, so(Announce::Quiet, started)),
        (true, so(Announce::Status, changed)),
    ] {
        app.update(|wb, _, cx| {
            let stamp = wb.portable_stamp(&item);
            wb.compositions.mapping = Some(Mapping {
                item: item.clone(),
                stamp: if stale { String::new() } else { stamp },
                choices: Vec::new(),
            });
            cx.notify();
        });
        app.settle();
        let shown = says(app, "composition-mapping-status");
        assert_eq!(shown, Some(expected), "stale: {stale}");
    }
    for (stale, kept, expected) in [
        (false, 0, so(Announce::Quiet, started)),
        (
            false,
            COMPOSITIONS,
            so(Announce::Status, Msg::CompositionsLimitReached),
        ),
        (
            true,
            0,
            so(Announce::Status, Msg::CompositionsDependenciesChanged),
        ),
    ] {
        app.update(|wb, _, cx| {
            wb.compositions.mapping = None;
            let mut next = wb.session.draft().clone();
            next.organization.compositions = vec![item.clone(); kept];
            let kept = wb.session.commit_organization(next, &mut wb.store.waited());
            kept.expect("a draft in Edit");
            let stamp = wb.portable_stamp(&item);
            wb.compositions.import = Some(ImportPreview {
                recipe: recipe.clone(),
                record: item.clone(),
                stamp: if stale { String::new() } else { stamp },
                opened_at: 0.0,
            });
            cx.notify();
        });
        app.settle();
        let shown = says(app, "composition-import-status");
        assert_eq!(shown, Some(expected), "stale: {stale}, kept: {kept}");
    }
}
