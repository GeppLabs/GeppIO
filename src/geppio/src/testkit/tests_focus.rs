//! A control that has the keyboard leaves the screen (`geppui::focus::keep`), and a gesture of Edit
//! goes over the text of a file editor: the Workbench goes on hearing the keys and the pointer.
use geppui::testing::ViewTest;
use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, point, px};

use crate::bars::{RailDrag, RestoreDrag};
use crate::compositions_view::TileDrag;
use crate::workbench::Workbench;

const EDITOR: &str = "host-file-editor-view-main";

/// Places the widget of the catalog's tile `tile` in `area`, by the pointer.
fn place(app: &mut ViewTest<Workbench>, tile: &str, area: &str) {
    app.click(&format!("catalog-tile-{tile}"));
    app.click(&format!("catalog-place-{area}"));
}

/// The pointer goes to `at` with its button held.
fn drag_to(app: &mut ViewTest<Workbench>, at: Point<Pixels>) {
    app.cx()
        .simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    app.settle();
}

/// The pointer's place as the Workbench has it.
fn css(at: Point<Pixels>) -> (f32, f32) {
    (f32::from(at.x), f32::from(at.y))
}

/// Tab until `control` has the keyboard, which stays in the Settings dialog all the way.
fn tabs_in_settings(app: &mut ViewTest<Workbench>, control: &str) {
    for _ in 0..12 {
        app.press("tab");
        let focused = app.focused_control().expect("a control has the keyboard");
        if &*focused == control {
            return;
        }
        assert!(focused.starts_with("settings"), "{focused} is outside");
    }
    panic!("Tab does not reach {control}");
}

/// Where the draft has the file editor: its top edge in Main.
fn editor_top(app: &ViewTest<Workbench>) -> f64 {
    app.read(|wb, _| {
        let draft = wb.session.draft();
        let editor = draft.placement("host:file-editor:view:main");
        editor.expect("the file editor is placed").y
    })
}

#[gpui::test]
fn settings_gives_the_keyboard_to_the_section_just_left(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("rail-settings");
    app.click("settings-advanced");
    app.click("settings-back");
    assert_eq!(app.focused_control().as_deref(), Some("settings-advanced"));
    app.press("escape");
    assert!(!app.exists("settings"));
    assert_eq!(app.focused_control().as_deref(), Some("rail-settings"));
}

/// The entry goes as its section opens, and the next Tab stays in the dialog.
#[gpui::test]
fn settings_are_gone_through_by_key(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("rail-settings");
    tabs_in_settings(&mut app, "settings-advanced");
    app.press("enter");
    tabs_in_settings(&mut app, "settings-back");
    app.press("enter");
    assert_eq!(app.focused_control().as_deref(), Some("settings-advanced"));
}

/// The entry that was pressed goes as its section opens.
#[gpui::test]
fn escape_closes_settings_from_a_section(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("rail-settings");
    app.click("settings-advanced");
    assert!(app.exists("settings-back"));
    app.press("escape");
    assert!(!app.exists("settings"));
}

/// The first Escape closes the box whose button has the keyboard, the next one leaves Edit.
#[gpui::test]
fn escape_goes_on_after_the_destination_box(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    app.click("catalog-tile-host-file-editor");
    assert_eq!(app.focused_control().as_deref(), Some("catalog-place-main"));
    app.press("escape");
    assert!(!app.exists("catalog-destination"));
    assert!(app.read(|wb, _| wb.editing()));
    app.press("escape");
    assert!(!app.read(|wb, _| wb.editing()));
}

/// Tab goes to a text field as to any other control.
#[gpui::test]
fn tab_goes_to_the_search_of_the_catalog(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    let reached = (0..100).any(|_| {
        app.press("tab");
        app.update(|wb, window, cx| wb.edit.search.read(cx).is_focused(window))
    });
    assert!(reached, "Tab passes over the field");
    app.type_text("git");
    let text = app.read(|wb, cx| wb.edit.search.read(cx).text().to_owned());
    assert_eq!(text, "git");
}

#[gpui::test]
fn a_widget_just_placed_has_the_keyboard(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    place(&mut app, "host-file-editor", "main");
    let grip = format!("grip-{EDITOR}");
    assert_eq!(app.focused_control().as_deref(), Some(grip.as_str()));
    let top = editor_top(&app);
    app.press("down");
    assert_eq!(editor_top(&app), top + 10.0);
    app.press("ctrl-z");
    assert_eq!(editor_top(&app), top);
    // Undone, the widget goes with its grip, and the next key is still heard: it brings both back.
    app.press("ctrl-z");
    assert!(!app.exists(&grip));
    app.press("ctrl-y");
    assert_eq!(app.focused_control().as_deref(), Some(grip.as_str()));
}

/// The box asks for another area as well: after a short click on the grip, and on the tile of a
/// widget that is somewhere already and can be in one place only.
#[gpui::test]
fn a_widget_just_moved_has_the_keyboard(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    place(&mut app, "host-git-changes", "main");
    let grip = "grip-host-git-changes-view-main";
    assert_eq!(app.focused_control().as_deref(), Some(grip));
    app.click(grip);
    assert!(app.exists("catalog-destination"));
    app.click("catalog-place-sidebar");
    assert!(!app.exists("catalog-destination"));
    assert_eq!(app.focused_control().as_deref(), Some(grip));
    place(&mut app, "host-git-changes", "main");
    assert!(!app.exists("catalog-destination"));
    assert_eq!(app.focused_control().as_deref(), Some(grip));
}

/// The first move of the pointer is already past the heading.
#[gpui::test]
fn a_quick_drag_of_a_file_editor_moves_it(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    place(&mut app, "host-file-editor", "main");
    let top = editor_top(&app);
    app.drag(&format!("heading-{EDITOR}"), &[(0.0, 40.0)]);
    assert_eq!(editor_top(&app), top + 40.0);
}

#[gpui::test]
fn a_widget_dragged_over_a_file_editor_follows_the_pointer(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    place(&mut app, "host-file-editor", "main");
    place(&mut app, "host-git-changes", "sidebar");
    let from = app.bounds("heading-host-git-changes-view-sidebar");
    let over = app.bounds(&format!("frame-{EDITOR}")).center();
    app.cx()
        .simulate_mouse_down(from.center(), MouseButton::Left, Modifiers::none());
    app.settle();
    for at in [over, over + point(px(30.0), px(20.0))] {
        drag_to(&mut app, at);
        let seen = app.read(|wb, _| wb.edit.board.drag.as_ref().map(|drag| drag.pointer));
        assert_eq!(seen, Some(css(at)));
    }
}

/// A composition's card, a bar of the rail and one that comes from the library: each one that was
/// pressed goes on with the pointer.
#[gpui::test]
fn every_other_drag_goes_over_a_file_editor_too(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    place(&mut app, "host-file-editor", "main");
    let over = app.bounds(&format!("frame-{EDITOR}")).center();
    app.update(|wb, _, cx| {
        wb.compositions.drag = Some(TileDrag {
            id: "focus".into(),
            start: (0.0, 0.0),
            pos: (0.0, 0.0),
            offset: (0.0, 0.0),
            started: false,
            order: vec!["focus".into()],
        });
        cx.notify();
    });
    drag_to(&mut app, over);
    let card = app.update(|wb, _, _| wb.compositions.drag.take().map(|drag| drag.pos));
    assert_eq!(card, Some(css(over)));
    app.update(|wb, _, cx| {
        wb.bars.reorder = Some(RailDrag {
            id: "bar".into(),
            origin_y: 0.0,
            pointer_x: 0.0,
            pointer_y: 0.0,
            started: false,
            offset: 0.0,
            order: vec!["bar".into()],
        });
        cx.notify();
    });
    drag_to(&mut app, over);
    let bar = app.update(|wb, _, _| wb.bars.reorder.take());
    assert_eq!(
        bar.map(|own| (own.pointer_x, own.pointer_y)),
        Some(css(over))
    );
    app.update(|wb, _, cx| {
        wb.bars.restore = Some(RestoreDrag {
            id: "bar".into(),
            label: "Bar".into(),
            start: (0.0, 0.0),
            pos: (0.0, 0.0),
            started: false,
        });
        cx.notify();
    });
    drag_to(&mut app, over);
    let restored = app.update(|wb, _, _| wb.bars.restore.take().map(|own| own.pos));
    assert_eq!(restored, Some(css(over)));
}

/// In Edit the editor's own controls hear no press, neither at rest nor after a drag over them.
#[gpui::test]
fn a_file_editor_in_edit_answers_no_press(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    app.click("edit-layout");
    place(&mut app, "host-file-editor", "main");
    let opens = |app: &mut ViewTest<Workbench>| {
        app.click("code-editor-recovery");
        app.read(|wb, _| wb.menu.is_some())
    };
    assert!(!opens(&mut app));
    app.drag(&format!("heading-{EDITOR}"), &[(0.0, 40.0)]);
    assert!(!opens(&mut app));
}

/// Enter on the Sidebar's splitter hides the Sidebar, and the splitter with it.
#[gpui::test]
fn the_keyboard_goes_on_when_the_sidebar_hides_its_splitter(cx: &mut TestAppContext) {
    let profile = super::Profile::create();
    let mut app = super::open_with_profile(cx, &profile);
    app.update(|wb, window, cx| window.focus(&wb.splitter_focus[0].clone(), cx));
    let shown = |app: &mut ViewTest<Workbench>| app.exists("sidebar-splitter");
    let focused = |app: &mut ViewTest<Workbench>| {
        app.update(|wb, window, _| wb.splitter_focus[0].is_focused(window))
    };
    assert!(shown(&mut app) && focused(&mut app));
    app.press("enter");
    assert!(!shown(&mut app));
    assert!(app.update(|wb, window, _| wb.focus.is_focused(window)));
    app.update(|wb, _, cx| wb.toggle_sidebar(cx));
    assert!(shown(&mut app) && focused(&mut app));
}
