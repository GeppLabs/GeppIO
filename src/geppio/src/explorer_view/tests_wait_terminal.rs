//! A terminal that starts while an operation of the Explorer has the grant, on the real disk. The
//! operation may leave another folder open, or none: on each way by which the wait could end with
//! the grant of a project that nobody asked for, it ends without one.
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use geppio_app_core::questions::test_dialogs;
use geppio_core::search::replace::{Outcome, texts::BUSY};
use geppio_core::terminal::{PROJECT_UNAVAILABLE, Phase};
use gpui::TestAppContext;

use super::opening::tests::{choose, folder, open, remembers_a_changed_file, restore, window};
use super::tests_wait::{
    App, DEBOUNCE, MOMENT, REPLACEMENT, begins, ends, gives_back, leaves_again, listed,
    open_folder, opens, outcomes, prepare, project, refresh, text,
};
use crate::i18n::Msg;
use crate::testkit::{Profile, tests_rest::MEMORY_TICK};

/// How long a terminal waits.
const TERMINAL: Duration = Duration::from_secs(5);

fn start(app: &mut App) {
    app.update(|wb, window, cx| wb.terminal_start(window, cx));
}

/// The terminal's phase, and where a shell would have started, with what is said of the folder.
type Terminal = (Phase, Vec<(PathBuf, Option<Msg>)>);

fn terminal(app: &App) -> Terminal {
    app.read(|wb, cx| {
        let terminal = wb.terminal.read(cx);
        (terminal.state.phase, terminal.double.started.clone())
    })
}

fn started_in(folder: &Path) -> Terminal {
    (Phase::Running, vec![(folder.to_owned(), None)])
}

const WAITS: Terminal = (Phase::Starting, Vec::new());
const REFUSED: Terminal = (Phase::Failed, Vec::new());

#[gpui::test]
fn the_terminal_start_waits_for_an_explorer_operation(cx: &mut TestAppContext) {
    let (mut app, _profile, project) = project(cx);
    begins(&mut app, refresh);
    start(&mut app);
    app.elapse(TERMINAL - MOMENT);
    assert_eq!(terminal(&app), WAITS);
    ends(&mut app);
    assert_eq!(terminal(&app), started_in(&project.0));
}

#[gpui::test]
fn the_terminal_start_fails_when_the_operation_takes_too_long(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    begins(&mut app, refresh);
    start(&mut app);
    app.elapse(TERMINAL - MOMENT);
    assert_eq!(terminal(&app), WAITS);
    app.elapse(MOMENT);
    assert_eq!(terminal(&app), REFUSED);
    ends(&mut app);
    assert_eq!(terminal(&app), REFUSED);
}

/// The person ends the start while it waits: no shell comes later.
#[gpui::test]
fn a_start_that_ended_while_it_waited_starts_nothing(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    begins(&mut app, refresh);
    start(&mut app);
    app.update(|wb, _, cx| wb.terminal.update(cx, |terminal, cx| terminal.close(cx)));
    ends(&mut app);
    assert_eq!(terminal(&app), (Phase::Closed, Vec::new()));
}

/// While all of them wait there is the timer of each deadline, and nothing else wakes the window
/// but what does so at rest.
#[gpui::test]
fn who_waits_for_the_grant_asks_nothing_meanwhile(cx: &mut TestAppContext) {
    let (mut app, _profile, project) = project(cx);
    prepare(&mut app);
    app.click("code-quick-open");
    begins(&mut app, refresh);
    app.type_text("notes");
    app.advance(DEBOUNCE);
    // What the steps left behind comes due.
    for _ in 0..3 {
        app.fire_timers();
    }
    let [wait, tick] = MEMORY_TICK;
    app.assert_quiet_except_timers(&[wait, tick]);
    start(&mut app);
    app.update(|wb, _, cx| wb.replace_apply(cx));
    app.assert_quiet_except_timers(&[wait, tick, TERMINAL, REPLACEMENT]);
    assert_eq!(terminal(&app), REFUSED);
    assert_eq!(outcomes(&app), [Outcome::Refused(BUSY)]);
    assert_eq!(listed(&mut app), 0);
    assert_eq!(text(&project), "alpha\n");
}

// The seven ways.

/// Way 1: the operation opened another folder.
#[gpui::test]
fn a_terminal_does_not_start_in_another_folder(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    let other = folder();
    begins(&mut app, |app| choose(app, &other.0));
    start(&mut app);
    ends(&mut app);
    assert_eq!(open_folder(&app), Some(other.0.clone()));
    assert_eq!(terminal(&app), REFUSED);
}

/// Way 2: it opened the same folder again, which may be another one at the same path by now.
#[gpui::test]
fn a_terminal_does_not_start_in_a_folder_opened_again(cx: &mut TestAppContext) {
    let (mut app, _profile, project) = project(cx);
    begins(&mut app, |app| choose(app, &project.0));
    start(&mut app);
    ends(&mut app);
    assert_eq!(open_folder(&app), Some(project.0.clone()));
    assert_eq!(terminal(&app), REFUSED);
}

/// Way 3: it closed the folder.
#[gpui::test]
fn a_terminal_does_not_start_after_its_folder_closed(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    begins(&mut app, |app| {
        app.update(|wb, _, cx| wb.release_project(cx))
    });
    start(&mut app);
    ends(&mut app);
    assert_eq!(open_folder(&app), None);
    assert_eq!(terminal(&app), REFUSED);
}

/// Way 4: another operation took its place, and its grant comes back revoked.
#[gpui::test]
fn a_terminal_does_not_start_after_a_superseded_operation(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    begins(&mut app, refresh);
    start(&mut app);
    app.update(|wb, _, _| wb.explorer.ticket += 1);
    ends(&mut app);
    assert_eq!(open_folder(&app), None);
    assert_eq!(terminal(&app), REFUSED);
}

/// Way 5: it was a restoration. Canceled, it leaves the grant with no folder, which is what the
/// start asked for; otherwise the folder that it opened is not.
#[gpui::test]
fn a_terminal_started_in_a_restoration_gets_none_of_its_folder(
    cx: &mut TestAppContext,
    canceled: &mut TestAppContext,
    restored: &mut TestAppContext,
) {
    let (profile, project) = remembers_a_changed_file(cx);
    let after = |cx: &mut TestAppContext, answer| {
        let mut app = window(cx, &profile);
        test_dialogs::asked();
        test_dialogs::answer_with(answer);
        begins(&mut app, restore);
        start(&mut app);
        ends(&mut app);
        assert_eq!(test_dialogs::asked().len(), 1, "the file is asked about");
        (open_folder(&app), terminal(&app))
    };
    let home = std::env::home_dir().expect("the user's folder");
    assert_eq!(after(canceled, None), (None, started_in(&home)));
    assert_eq!(after(restored, Some(0)), (Some(project.0.clone()), REFUSED));
}

/// Way 6: the grant leaves again before who was woken looks. The second operation opens another
/// folder, or leaves the one that was open.
#[gpui::test]
fn a_terminal_waits_on_when_the_grant_left_again(cx: &mut TestAppContext) {
    let other = folder();
    for another in [false, true] {
        let (mut app, _profile, project) = project(cx);
        let away = app.update(|wb, _, _| wb.project.lend());
        start(&mut app);
        let mut away = leaves_again(&mut app, away.expect("the grant was here"));
        assert_eq!(terminal(&app), WAITS);
        if another {
            opens(&mut away, &other);
        }
        app.update(|wb, _, cx| gives_back(wb, away, cx));
        let expected = if another {
            REFUSED
        } else {
            started_in(&project.0)
        };
        assert_eq!(terminal(&app), expected);
    }
}

/// The start looks for the shell and the folder each time that the signal is given.
fn resolves(app: &mut App) -> Arc<crate::signal::Signal> {
    let given: Arc<crate::signal::Signal> = Arc::default();
    let gate = Some(given.clone());
    app.update(|wb, _, cx| {
        wb.terminal
            .update(cx, |terminal, _| terminal.double.gate = gate);
    });
    given
}

/// Way 7: the folder was the right one when the start asked first, and another one is open when it
/// asks again, right before the shell. It waits for an operation then too.
#[gpui::test]
fn a_terminal_asks_again_before_the_shell_starts(cx: &mut TestAppContext) {
    let other = folder();
    for starts in [true, false] {
        let (mut app, _profile, project) = project(cx);
        let resolves = resolves(&mut app);
        start(&mut app);
        begins(&mut app, |app| {
            if starts {
                refresh(app);
            } else {
                choose(app, &other.0);
            }
        });
        resolves.notify();
        app.elapse(TERMINAL - MOMENT);
        assert_eq!(terminal(&app), WAITS);
        ends(&mut app);
        // The folder is looked at once more, since the start had to wait.
        assert_eq!(terminal(&app), if starts { WAITS } else { REFUSED });
        resolves.notify();
        app.settle();
        let expected = if starts {
            started_in(&project.0)
        } else {
            REFUSED
        };
        assert_eq!(terminal(&app), expected);
    }
}

/// Way 7 with nothing to wait for: the other folder opened while the start looked for the shell,
/// and the grant is here by the time that it asks again. It compares all the same.
#[gpui::test]
fn a_terminal_that_did_not_wait_again_compares_the_folder(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    let other = folder();
    let resolves = resolves(&mut app);
    start(&mut app);
    open(&mut app, &other.0);
    assert_eq!(open_folder(&app), Some(other.0.clone()));
    assert_eq!(terminal(&app), WAITS);
    resolves.notify();
    app.settle();
    assert_eq!(terminal(&app), REFUSED);
}

/// Way 7 once more: the other folder opened while the start, which had to wait, looked at the
/// folder again. It asks after that look too.
#[gpui::test]
fn a_terminal_asks_after_its_second_look_too(cx: &mut TestAppContext) {
    let (mut app, _profile, _project) = project(cx);
    let other = folder();
    let resolves = resolves(&mut app);
    start(&mut app);
    begins(&mut app, refresh);
    resolves.notify();
    app.settle();
    ends(&mut app);
    open(&mut app, &other.0);
    assert_eq!(open_folder(&app), Some(other.0.clone()));
    assert_eq!(terminal(&app), WAITS);
    resolves.notify();
    app.settle();
    assert_eq!(terminal(&app), REFUSED);
}

/// The start waits before the shell for as long as it did before it looked for one; the second look
/// at the folder is in that time too. The time that the first look took is not.
#[gpui::test]
fn the_second_wait_of_a_terminal_ends_at_its_deadline(cx: &mut TestAppContext) {
    for back in [false, true] {
        let (mut app, _profile, _project) = project(cx);
        let resolves = resolves(&mut app);
        start(&mut app);
        app.elapse(TERMINAL);
        begins(&mut app, refresh);
        resolves.notify();
        app.elapse(TERMINAL / 2);
        if back {
            ends(&mut app);
        }
        app.elapse(TERMINAL / 2 - MOMENT);
        assert_eq!(terminal(&app), WAITS);
        app.elapse(MOMENT);
        assert_eq!(terminal(&app), REFUSED);
    }
}

/// The grant leaves again while the start looks at the folder once more. It waits again, for what
/// is left of the same time, and then looks and asks again.
#[gpui::test]
fn a_third_round_of_a_terminal_has_the_same_deadline(cx: &mut TestAppContext) {
    for back in [false, true] {
        let (mut app, _profile, project) = project(cx);
        let resolves = resolves(&mut app);
        start(&mut app);
        for _ in 0..2 {
            begins(&mut app, refresh);
            resolves.notify();
            app.elapse(TERMINAL / 4);
            assert_eq!(terminal(&app), WAITS);
            ends(&mut app);
        }
        // Half of the time is left for the look that goes on.
        if back {
            resolves.notify();
        }
        app.elapse(TERMINAL / 2 - MOMENT);
        let expected = if back { started_in(&project.0) } else { WAITS };
        assert_eq!(terminal(&app), expected);
        app.elapse(MOMENT);
        let expected = if back { expected } else { REFUSED };
        assert_eq!(terminal(&app), expected);
    }
}

/// While the start waits, another program gives the project's folder another name, and maybe puts
/// one of its own there, or a link to the folder itself. The window's project is the same. The
/// shell starts in the person's folder, and the terminal says why: on the first wait, and on the
/// one before the shell.
#[gpui::test]
fn a_terminal_does_not_start_in_a_folder_moved_while_it_waited(cx: &mut TestAppContext) {
    let home = std::env::home_dir().expect("the user's folder");
    let moved = (Phase::Running, vec![(home, Some(PROJECT_UNAVAILABLE))]);
    let leaves: &[fn(&Path, &Path)] = &[
        |_, _| (),
        |path, _| std::fs::create_dir(path).expect("another folder at its path"),
        #[cfg(windows)]
        |path, renamed| crate::testkit::run_command(&["mklink", "/J"], &[path, renamed]),
    ];
    let rounds = leaves
        .iter()
        .flat_map(|leave| [(false, leave), (true, leave)]);
    for (second, leave) in rounds {
        let (mut app, _profile, project) = project(cx);
        let resolves = resolves(&mut app);
        if second {
            start(&mut app);
        }
        let away = app.update(|wb, _, _| wb.project.lend());
        resolves.notify();
        if !second {
            start(&mut app);
        }
        app.settle();
        assert_eq!(terminal(&app), WAITS);
        let renamed = renamed(&project);
        leave(&project.0, &renamed.0);
        let away = away.expect("the grant was here");
        app.update(|wb, _, cx| gives_back(wb, away, cx));
        resolves.notify();
        app.settle();
        assert_eq!(terminal(&app), moved);
        assert_eq!(open_folder(&app), Some(project.0.clone()));
    }
}

/// The folder under another name from now on.
fn renamed(folder: &Profile) -> Profile {
    let mut name = folder.0.clone().into_os_string();
    name.push("-renamed");
    let renamed = Profile(name.into());
    std::fs::rename(&folder.0, &renamed.0).expect("a renamed folder");
    renamed
}
