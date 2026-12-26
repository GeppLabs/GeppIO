//! The application at rest: what the window still has armed once it settled, counted with
//! the kit (`docs/development/testing.md`, "Counted work"). At rest it asks for no frame
//! and queues no task, and the only timers are the one named here and, while an editor
//! with the focus shows its caret in the active window with motion on, that caret's blink.
use std::time::Duration;

use geppio_core::search::Status;
use geppio_core::workspace::WorkspaceStatus;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::Profile;
use super::tests_explorer::open_project;
use super::tests_git::work;
use crate::i18n::Msg;
use crate::workbench::Workbench;

/// The one timer the window keeps at rest that is not a caret's blink: the project memory's
/// tick, due every 1.5 s, with the 600 ms wait each tick starts before it looks at the open
/// documents (`workspace_view`). Issue #20 step 5 removes the tick: this list then becomes
/// empty, and a window with no caret passes `assert_quiet`.
///
/// The tick is three phases of a caret's blink, and the steps of these tests end on a tick:
/// that is why a caret's blink is due exactly one phase after the same instant below. With
/// the tick gone, a test that names a blink moves time to the end of a phase itself.
pub(crate) const MEMORY_TICK: [Duration; 2] =
    [Duration::from_millis(600), Duration::from_millis(1500)];

/// One phase of a caret's blink.
const BLINK: Duration = Duration::from_millis(500);

/// Fails unless the window is at rest: no task queued, no frame asked for, and no timer
/// armed but the project memory's tick and those due `blink` from now. Two rounds: what the
/// first round's timers armed as they fired is held to the same list.
#[track_caller]
pub(super) fn assert_at_rest(app: &mut ViewTest<Workbench>, blink: &[Duration]) {
    let allowed: Vec<Duration> = MEMORY_TICK.iter().chain(blink).copied().collect();
    app.assert_quiet_except_timers(&allowed);
    app.assert_quiet_except_timers(&allowed);
}

/// Lets the timers that the steps so far left behind come due; none of them is armed again.
/// A click leaves the 500 ms delay of the tooltip it cancelled (a timer stays armed until
/// its time even when nothing waits for it any more), a document opened or a caret moved
/// leaves the project memory's 600 ms wait, a caret moved in an editor its 50 ms delayed
/// highlights, and a caret that stopped blinking the rest of its last phase. One round of
/// the tick is longer than each of them.
fn let_the_steps_lapse(app: &mut ViewTest<Workbench>) {
    app.fire_timers();
}

#[gpui::test]
fn the_workbench_at_rest_arms_no_timer(cx: &mut TestAppContext) {
    // The fixture opens with reduced motion on.
    let mut app = super::open(cx);
    assert!(!app.read(|wb, _| wb.code_active()));
    assert_at_rest(&mut app, &[]);
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    assert_at_rest(&mut app, &[]);
    // The same in the active window (a test window opens not active).
    app.activate();
    assert_at_rest(&mut app, &[]);
    app.update_appearance(|appearance| appearance.reduced_motion = true);
    assert_at_rest(&mut app, &[]);
}

/// How many times the window is drawn when the first look at the open documents writes the
/// record of a project just opened again as it was. The window shows, instead of what the record
/// says, what `change` makes of it.
fn drawn_by_the_first_look(
    cx: &mut TestAppContext,
    change: impl FnOnce(&mut WorkspaceStatus),
) -> usize {
    let mut opened = open_project(cx);
    let record = opened.profile.0.join("workspace-session.json");
    // Each write puts a new file in the place of the old one.
    let file = || geppio_platform::file_identity(record.to_str().expect("a Unicode path"));
    let (app, _) = opened.parts();
    let before = file().expect("the project's record");
    let mut said = None;
    app.update(|wb, _, _| {
        let shown = wb
            .explorer
            .workspace
            .as_mut()
            .expect("the project's record");
        said = Some(shown.clone());
        change(shown);
    });
    work(app);
    app.elapse(MEMORY_TICK[0]);
    assert_ne!(file(), Some(before), "it was written again");
    let renders = work(app).renders;
    assert_eq!(app.read(|wb, _| wb.explorer.workspace.clone()), said);
    renders
}

#[gpui::test]
fn a_project_s_record_written_as_it_was_draws_nothing(cx: &mut TestAppContext) {
    assert_eq!(drawn_by_the_first_look(cx, |_| {}), 0);
}

#[gpui::test]
fn a_project_s_record_that_says_something_new_is_drawn(cx: &mut TestAppContext) {
    let other = |shown: &mut WorkspaceStatus| shown.notice = Some(Msg::CommonRefresh.into());
    assert_eq!(drawn_by_the_first_look(cx, other), 1);
}

/// The readers and the walk of a search are gone when it ends, and nothing follows it any more.
#[gpui::test]
fn a_search_that_ended_leaves_the_window_at_rest(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
    app.press("enter");
    app.advance(Duration::from_millis(5));
    app.read(|wb, _| {
        assert_eq!(wb.search.status, Status::Complete);
        assert!(!wb.search.matches.is_empty());
    });
    let_the_steps_lapse(app);
    assert_at_rest(app, &[]);
}

/// The automation id of the Explorer's row named `name`.
fn explorer_row(app: &mut ViewTest<Workbench>, name: &str) -> String {
    app.elements()
        .into_iter()
        .find(|e| e.id.starts_with("explorer-tree-row-") && e.name.as_deref() == Some(name))
        .map(|e| e.id.to_string())
        .expect("the Explorer lists the file")
}

/// Whether an editor of an open document holds the window's focus.
fn an_editor_has_the_focus(app: &mut ViewTest<Workbench>) -> bool {
    app.update(|wb, window, cx| {
        let documents = &wb.documents;
        let mut views = documents
            .registry
            .ids()
            .into_iter()
            .filter_map(|id| documents.any_view(id));
        views.any(|view| view.read(cx).is_focused(window))
    })
}

/// GeppIO Code with a project and two documents: at rest it arms what the Workbench arms,
/// and one blink while an editor with the focus shows its caret, none with reduced motion
/// and none while the window is not the active one.
#[gpui::test]
fn geppio_code_with_a_project_and_two_documents_arms_only_a_caret_blink(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let project = Profile::create();
    for (name, text) in [("notes.txt", "alpha\nbeta\n"), ("other.txt", "gamma\n")] {
        std::fs::write(project.0.join(name), text).expect("a file of the test project");
    }
    let mut app = super::open_with(
        cx,
        crate::options::Options {
            profile: Some(super::real_profile(&profile.0)),
            project: Some(project.0.clone()),
            ..super::options()
        },
    );
    // The window a person works in is the active one (a test window opens not active).
    app.activate();
    app.click("app-geppio-code");
    assert!(app.read(|wb, _| wb.code_active()));
    app.click("explorer-pick");
    for name in ["notes.txt", "other.txt"] {
        let row = explorer_row(&mut app, name);
        app.click(&row);
    }
    assert_eq!(app.read(|wb, _| wb.documents.registry.ids().len()), 2);
    // The focus is in the Explorer: no caret shows. Reduced motion is on, then off.
    assert!(!an_editor_has_the_focus(&mut app));
    let_the_steps_lapse(&mut app);
    assert_at_rest(&mut app, &[]);
    app.update_appearance(|appearance| appearance.reduced_motion = false);
    assert_at_rest(&mut app, &[]);
    // A click in the editor on screen: its caret blinks on one timer, whatever the number of
    // editors and text fields the window holds.
    let editor = app
        .ids()
        .into_iter()
        .find(|id| id.starts_with("editor-"))
        .expect("the active document's editor is on screen");
    app.click(editor);
    assert!(an_editor_has_the_focus(&mut app));
    let_the_steps_lapse(&mut app);
    assert_at_rest(&mut app, &[BLINK]);
    // The window stops being the active one: the caret is steady, and nothing is armed for
    // it. Active again, it blinks again (that it starts from a shown phase at that moment is
    // proven by the library's tests: every instant here is the end of a phase).
    app.deactivate();
    assert!(an_editor_has_the_focus(&mut app));
    let_the_steps_lapse(&mut app);
    assert_at_rest(&mut app, &[]);
    app.activate();
    assert_at_rest(&mut app, &[BLINK]);
    // With reduced motion the caret is steady: nothing is armed for it, in the active
    // window or not.
    app.update_appearance(|appearance| appearance.reduced_motion = true);
    let_the_steps_lapse(&mut app);
    assert_at_rest(&mut app, &[]);
    app.deactivate();
    assert_at_rest(&mut app, &[]);
}
