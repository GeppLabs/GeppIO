//! What a screen reader says of the application's messages ([`crate::said`]). The window says
//! each one when the thing happens: a refusal at once, a result after what is being said, once
//! however many places show it, and also when none does. Where it shows it is only read. What a
//! person opens and finds once, a menu or a dialog, says its own message.
//!
//! What is read here is the record of the last frame ([`geppui::automation::Shown`]). That the
//! system tells a screen reader of such an element when it comes was seen with the system's own
//! event, outside these tests.
use std::slice::from_ref;
use std::time::Duration;

use geppio_app_core::surfaces::{PROJECT_REPORTS, PROJECT_SEARCH};
use geppio_core::document::DocumentError;
use geppio_core::explorer::ExplorerError;
use geppio_core::git::{GitError, GitFailure};
use geppio_core::search::quick_open::{self, DEBOUNCE_MS, POLL_MS};
use geppio_core::search::texts::{FILTERS_INVALID, QUERY_INVALID};
use geppio_core::search::{self, SEARCH_LIMITS, Status};
use geppio_core::terminal::{INPUT_FAILED, INPUT_TOO_FAST, START_FAILED};
use geppui::Announce;
use geppui::automation::Shown;
use geppui::testing::ViewTest;
use gpui::{Role, SharedString, TestAppContext, accesskit::Live};

use super::Profile;
use super::tests_explorer::{TR, element, open_project, open_project_with};
use super::tests_explorer_listing::{pause, resume};
use super::tests_git::{Script, another_project, open_git_window, refresh, saved};
use super::tests_git_running::{hold, release};
use crate::git_fs::Request;
use crate::git_queue::DiskChange;
use crate::i18n::{Msg, Text};
use crate::said::{Notice, SAID_AFTER};
use crate::workbench::Workbench;

/// A character that no search text may have.
const CONTROL: &str = "\u{1}";

/// Git cannot be run.
const UNAVAILABLE: Msg = Msg::GitErrorUnavailable;

/// A message: how it is said, and its words.
pub(super) type Said = (Announce, SharedString);

/// `message`, said so.
pub(super) fn so(how: Announce, message: impl Into<Text>) -> Said {
    (how, TR.text(&message.into()))
}

/// How the last frame has `shown` said, and its words; none when it has nothing to say.
fn message(shown: &Shown) -> Option<Said> {
    let how = match (shown.role, shown.live) {
        (Some(Role::Status), Some(Live::Polite)) => Announce::Status,
        (Some(Role::Alert), Some(Live::Assertive)) => Announce::Alert,
        (Some(Role::Label), Some(Live::Off)) => Announce::Quiet,
        (None, None) => {
            assert_eq!(shown.name, None, "{} has words and no way", shown.id);
            return None;
        }
        other => panic!("{} is no message: {other:?}", shown.id),
    };
    let words = shown.name.clone();
    Some((
        how,
        words.unwrap_or_else(|| panic!("{} has no words", shown.id)),
    ))
}

/// The same of the element `id`; none too when it is not there.
pub(super) fn says(app: &mut ViewTest<Workbench>, id: &str) -> Option<Said> {
    if !app.exists(id) {
        return None;
    }
    message(&element(app, id))
}

/// What the window says, for a test that asks from time to time. It keeps the number of the last
/// message that it gave.
pub(super) struct Voice(u64);

impl Voice {
    /// From now on: what was said before is not given.
    pub(super) fn of(app: &mut ViewTest<Workbench>) -> Self {
        Self(spoken(app).last().map_or(0, |(number, _)| *number))
    }

    /// The messages since the last question, in their order.
    #[track_caller]
    pub(super) fn said(&mut self, app: &mut ViewTest<Workbench>) -> Vec<Said> {
        let mut new = Vec::new();
        for (number, message) in spoken(app) {
            if number > self.0 {
                assert_eq!(number, self.0 + 1, "a message came and went meanwhile");
                self.0 = number;
                new.push(message);
            }
        }
        new
    }
}

/// The window's last messages with their numbers, in their order.
fn spoken(app: &mut ViewTest<Workbench>) -> Vec<(u64, Said)> {
    let own = |shown: Shown| {
        let number = shown.id.strip_prefix("said-")?.parse().ok()?;
        Some((number, message(&shown).expect("a message")))
    };
    app.elements().into_iter().filter_map(own).collect()
}

/// The Explorer's panel says `text` from now on.
pub(super) fn panel_says(app: &mut ViewTest<Workbench>, text: &Text) {
    app.update(|wb, _, cx| {
        wb.explorer
            .update(None, |s| s.set_error(Some(text.clone())));
        cx.notify();
    });
    app.settle();
}

#[gpui::test]
fn a_message_is_said_when_it_comes_and_only_read_where_it_shows(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let mut voice = Voice::of(app);
    let feedback = "explorer-feedback";
    assert_eq!(says(app, feedback), None);
    let refusal = Msg::ExplorerErrorUnavailable;
    panel_says(app, &refusal.into());
    assert_eq!(voice.said(app), [so(Announce::Alert, refusal)]);
    assert_eq!(says(app, feedback), Some(so(Announce::Quiet, refusal)));
    // Drawn again, and in a panel that goes and comes back with it, it is the same message.
    app.update(|_, _, cx| cx.notify());
    app.settle();
    app.click("code-activity-search");
    assert_eq!(says(app, feedback), None);
    app.click("code-activity-explorer");
    assert_eq!(says(app, feedback), Some(so(Announce::Quiet, refusal)));
    assert_eq!(voice.said(app), []);
    // The same words of another refusal are another message, with the panel out of sight too.
    app.click("code-activity-search");
    panel_says(app, &refusal.into());
    assert_eq!(voice.said(app), [so(Announce::Alert, refusal)]);
    // Who stopped a listing was not refused it.
    panel_says(app, &ExplorerError::Canceled.text());
    let stopped = Msg::ExplorerListingStopped;
    assert_eq!(voice.said(app), [so(Announce::Status, stopped)]);
}

/// A refusal cuts what is being said, so those of one moment come first.
#[gpui::test]
fn the_refusals_of_one_moment_come_first(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let mut voice = Voice::of(app);
    let (copied, refusal) = (Msg::DocumentsDraftCopied, Msg::SearchUnavailable);
    app.update(|wb, _, cx| {
        wb.documents.notice = Some(Notice::done(copied));
        wb.search.feedback = Some(Notice::refused(refusal));
        cx.notify();
    });
    app.settle();
    let both = [so(Announce::Alert, refusal), so(Announce::Status, copied)];
    assert_eq!(voice.said(app), both);
}

/// What became news and that no frame has said yet comes before what is said after it, and before
/// the operation that clears its line.
#[gpui::test]
fn what_came_before_is_said_before(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let mut voice = Voice::of(app);
    let (copied, stopped) = (Msg::DocumentsDraftCopied, Msg::ExplorerListingStopped);
    app.update(|wb, _, cx| {
        wb.documents.notice = Some(Notice::done(copied));
        wb.say(Announce::Status, &stopped.into(), cx);
    });
    app.settle();
    let both = [copied, stopped].map(|message| so(Announce::Status, message));
    assert_eq!(voice.said(app), both);
    // The editor's line, and the search's, with a search that ended and a preview of it.
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
    app.press("enter");
    app.advance(Duration::from_millis(5));
    app.click("code-search-replace");
    app.click("code-search-replacement");
    app.type_text("omega");
    app.click("code-search-include-0");
    voice.said(app);
    type Operation = fn(&mut Workbench, &mut gpui::Context<Workbench>);
    let operations: [(&str, Operation); 5] = [
        ("a document that opens", |wb, cx| {
            wb.document_begin(cx);
            wb.document_end(cx);
        }),
        ("a new document", Workbench::document_new),
        ("a preview", Workbench::replace_prepare),
        ("the replacement", Workbench::replace_apply),
        ("a search", Workbench::search_start),
    ];
    for (name, operation) in operations {
        app.update(|wb, _, cx| {
            wb.documents.notice = None;
            let editor = name.contains("document");
            let line = if editor {
                &mut wb.documents.notice
            } else {
                &mut wb.search.feedback
            };
            *line = Some(Notice::done(copied));
            operation(wb, cx);
        });
        app.settle();
        let said = voice.said(app);
        assert_eq!(said.first(), Some(&both[0]), "{name}: {said:?}");
    }
    // A search that is canceled while it runs.
    app.update(|wb, _, cx| {
        wb.search_start(cx);
        wb.search.feedback = Some(Notice::done(copied));
        wb.search_cancel(cx);
    });
    app.settle();
    let said = voice.said(app);
    assert_eq!(said.first(), Some(&both[0]), "{said:?}");
}

/// Why Git did not do what the person asked for is said, once with its panel and its window on
/// screen.
#[gpui::test]
fn git_says_why_what_the_person_asked_for_failed(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let script = Script::install(app);
    app.click("code-activity-git");
    open_git_window(app);
    let shows = |app: &mut ViewTest<Workbench>, part: &str| {
        ["code", "window"].map(|copy| says(app, &format!("git-{copy}-{part}")))
    };
    let mut voice = Voice::of(app);
    script.then(Err(GitFailure::new(GitError::NotRepository)));
    refresh(app);
    let why = Msg::GitErrorNotRepository;
    let read = Some(so(Announce::Quiet, why));
    assert_eq!(shows(app, "error"), [read.clone(), read]);
    assert_eq!(voice.said(app), [so(Announce::Alert, why)]);
    // The history.
    script.then(Err(GitFailure::new(GitError::NotRepository)));
    app.click("git-window-history");
    let read = Some(so(Announce::Quiet, why));
    assert_eq!(shows(app, "history-error"), [read.clone(), read]);
    assert_eq!(voice.said(app), [so(Announce::Alert, why)]);
    // That Git runs comes and goes with each question.
    app.update(|wb, _, cx| {
        wb.git.busy = true;
        cx.notify();
    });
    app.settle();
    let ways = shows(app, "busy").map(|said| said.expect("the line").0);
    assert_eq!(ways, [Announce::Quiet; 2]);
    assert_eq!(voice.said(app), []);
}

/// What Git is asked by itself, after a save or a refresh of the Explorer, fails without a word:
/// after an answer to the person, and in another project than the one that they asked about. A
/// question of theirs that a saved file puts off is still theirs.
#[gpui::test]
fn what_git_is_asked_by_itself_fails_without_a_word(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    // Without a reply left, Git cannot be run.
    let script = Script::install(app);
    app.click("code-activity-git");
    let mut voice = Voice::of(app);
    let mut fails = |app: &mut ViewTest<Workbench>| {
        let shown = says(app, "git-code-error");
        assert_eq!(shown, Some(so(Announce::Quiet, UNAVAILABLE)));
        voice.said(app)
    };
    let shows = |app: &mut ViewTest<Workbench>| {
        script.status(&[(1, "notes.txt", ' ', 'M')]);
        refresh(app);
        assert_eq!(says(app, "git-code-error"), None);
    };
    for change in [saved("notes.txt"), Some(DiskChange::Everything)] {
        shows(app);
        app.update(|wb, _, cx| wb.git_sync(change, cx));
        app.settle();
        assert_eq!(fails(app), []);
    }
    // The saved file is answered first, and then the person.
    shows(app);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    app.update(|wb, _, cx| {
        wb.git_refresh(cx);
        wb.git_sync(saved("notes.txt"), cx);
    });
    app.settle();
    assert_eq!(fails(app), [so(Announce::Alert, UNAVAILABLE)]);
    // Another project opens before the answer.
    hold(app);
    refresh(app);
    another_project(app);
    release(app);
    assert_eq!(fails(app), []);
}

/// The test's project has no repository, so its history always fails. That is said to who asked for
/// it, with "Histórico", "Atualizar" or a commit; read by itself, after a write of the Explorer,
/// it is not.
#[gpui::test]
fn a_failed_history_is_said_to_who_asked_for_it(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let _script = Script::install(app);
    app.click("code-activity-git");
    let mut voice = Voice::of(app);
    let shown = |app: &mut ViewTest<Workbench>| {
        let (how, words) = says(app, "git-code-history-error").expect("why it failed");
        assert_eq!(how, Announce::Quiet);
        words
    };
    for control in ["git-code-history", "git-code-refresh"] {
        app.click(control);
        let why = (Announce::Alert, shown(app));
        assert_eq!(voice.said(app), [why], "{control}");
    }
    let written = DiskChange::Paths {
        names: vec!["new.txt".into()],
        written: true,
    };
    app.update(|wb, _, cx| wb.git_sync(Some(written), cx));
    app.settle();
    shown(app);
    assert_eq!(voice.said(app), []);
    let commit = Request::HistoryCommit {
        snapshot: 1,
        commit: 1,
    };
    app.update(|wb, _, cx| wb.git_history_read(commit, cx));
    app.settle();
    let why = (Announce::Alert, shown(app));
    assert_eq!(voice.said(app), [why]);
}

/// The Explorer's line about Git changes with each check of the project.
#[gpui::test]
fn the_explorer_s_line_about_git_is_only_read(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, false, 0);
    let (app, _) = opened.parts();
    let mut voice = Voice::of(app);
    let script = Script::install(app);
    script.status(&[(1, "notes.txt", ' ', 'M')]);
    refresh(app);
    let (how, words) = says(app, "explorer-git-status").expect("the line about Git");
    assert_eq!(how, Announce::Quiet, "{words}");
    assert_eq!(voice.said(app), []);
}

/// The frames the window draws in `time` of its own accord.
pub(super) fn drawn(app: &mut ViewTest<Workbench>, time: Duration) -> u64 {
    let before = app.read(|wb, _| wb.automation.renders);
    app.elapse(time);
    app.read(|wb, _| wb.automation.renders) - before
}

#[gpui::test]
fn quick_open_says_its_answer_once_the_typing_stops(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let (status, wait) = ("quick-open-status", Duration::from_millis(1));
    app.click("code-quick-open");
    let prompt = says(app, status).expect("the prompt");
    assert_eq!(prompt.0, Announce::Quiet);
    let mut voice = Voice::of(app);
    // The typing stopped, and the project's files are still to be read: the Explorer holds them.
    pause(app);
    app.update(|wb, _, cx| wb.explorer_refresh(cx));
    app.type_text("no");
    app.advance(SAID_AFTER);
    assert_eq!(voice.said(app), [], "no answer yet");
    resume(app);
    app.advance(Duration::from_millis(3 * POLL_MS));
    let answer = |app: &mut ViewTest<Workbench>| {
        let (how, words) = says(app, status).expect("the status line");
        assert_eq!(how, Announce::Quiet);
        assert!(app.exists("quick-open-row-0"), "{words}");
        [(Announce::Status, words)]
    };
    let expected = answer(app);
    assert_eq!(voice.said(app), expected);
    assert!(app.read(|wb, _| !wb.quick_open.waits()));
    // Each letter has an answer of its own on screen, and starts the wait again.
    app.type_text("t");
    app.advance(SAID_AFTER - wait);
    app.type_text("e");
    app.advance(Duration::from_millis(DEBOUNCE_MS));
    let expected = answer(app);
    app.advance(SAID_AFTER - wait - Duration::from_millis(DEBOUNCE_MS));
    assert_eq!(voice.said(app), []);
    app.elapse(wait);
    assert_eq!(voice.said(app), expected);
    // A name that no file has is an answer too; the prompt is none, and its wait ends without a
    // frame.
    app.type_text("zz");
    app.advance(SAID_AFTER - wait);
    let answered = drawn(app, wait);
    let none = so(Announce::Status, Msg::QuickOpenNone);
    assert_eq!(voice.said(app), [none]);
    app.press("ctrl-a backspace");
    app.advance(SAID_AFTER - wait);
    let prompted = drawn(app, wait);
    assert_eq!(says(app, status), Some(prompt));
    assert_eq!(voice.said(app), []);
    assert!(
        prompted < answered,
        "{prompted} frames, {answered} for an answer"
    );
    // So is a text that is not accepted.
    app.type_text(CONTROL);
    app.advance(SAID_AFTER);
    let refused = so(Announce::Status, quick_open::INVALID);
    assert_eq!(voice.said(app), [refused]);
    // Enter before the answer was said: what became of the file takes its place.
    app.press("backspace");
    app.type_text("no");
    app.advance(Duration::from_millis(DEBOUNCE_MS));
    answer(app);
    std::fs::remove_file(project.join("notes.txt")).expect("another program's deletion");
    app.press("enter");
    let (_, why) = says(app, status).expect("why no file opened");
    assert_eq!(voice.said(app), [(Announce::Alert, why)]);
    app.advance(SAID_AFTER);
    assert_eq!(voice.said(app), []);
    // Closed while the typing goes on, it waits for nothing.
    app.type_text("no");
    assert!(app.read(|wb, _| wb.quick_open.waits()));
    app.press("escape");
    assert!(!app.exists(status));
    assert!(app.read(|wb, _| !wb.quick_open.waits()));
    assert_eq!(drawn(app, SAID_AFTER), 0, "frames after the dialog closed");
    assert_eq!(voice.said(app), []);
}

#[gpui::test]
fn the_search_says_its_end_and_not_its_counts(cx: &mut TestAppContext) {
    // With more matches than one batch brings, the reader that found them wakes the window, from a
    // thread that is not the scheduler's. The search still ends before the test goes on.
    cx.executor().allow_parking();
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    // More matches than one batch brings, so that the search still runs after the first.
    let many = "alpha\n".repeat(SEARCH_LIMITS.batch + 1);
    std::fs::write(project.join("many.txt"), many).expect("a file of the test project");
    app.click("code-activity-search");
    app.update(|wb, _, cx| wb.floating_open(&PROJECT_SEARCH, None, cx));
    let shown = |app: &mut ViewTest<Workbench>| {
        let line = says(app, "code-search-status").expect("the search's line");
        assert_eq!(says(app, "window-search-status"), Some(line.clone()));
        assert_eq!(line.0, Announce::Quiet);
        line.1
    };
    let mut voice = Voice::of(app);
    let status = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.search.status);
    // The results come in batches, a millisecond apart.
    app.click("code-search-query");
    app.type_text("alpha");
    app.press("enter");
    assert_eq!(status(app), Status::Running, "{}", shown(app));
    assert_eq!(voice.said(app), []);
    app.advance(Duration::from_millis(5));
    assert_eq!(status(app), Status::Complete);
    let end = (Announce::Status, shown(app));
    assert_eq!(voice.said(app), [end]);
    // Canceled while its last results are on their way, it takes them at once and ends once.
    app.press("enter");
    assert_eq!(status(app), Status::Running, "{}", shown(app));
    app.click("code-search-cancel");
    assert_eq!(status(app), Status::Complete);
    app.advance(Duration::from_millis(5));
    let end = (Announce::Status, shown(app));
    assert_eq!(voice.said(app), [end]);
    // Canceled before it could start, since the Explorer holds the project: that it is ending is
    // only read too.
    app.click("code-search-query");
    pause(app);
    app.update(|wb, _, cx| wb.explorer_refresh(cx));
    app.press("enter");
    app.click("code-search-cancel");
    assert_eq!(status(app), Status::Canceling, "{}", shown(app));
    assert_eq!(voice.said(app), []);
    resume(app);
    app.advance(Duration::from_millis(5));
    assert_eq!(status(app), Status::Canceled);
    let end = (Announce::Status, shown(app));
    assert_eq!(voice.said(app), [end]);
}

/// A search that fails while it runs is a refusal: another folder has the project's name now.
#[gpui::test]
fn a_search_that_fails_is_said_at_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
    let moved = Profile(project.with_extension("moved"));
    std::fs::rename(&project, &moved.0).expect("another program's move");
    std::fs::create_dir(&project).expect("another folder of the same name");
    let mut voice = Voice::of(app);
    app.press("enter");
    app.advance(Duration::from_millis(5));
    assert_eq!(app.read(|wb, _| wb.search.status), Status::Failed);
    let (how, words) = says(app, "code-search-status").expect("the search's line");
    assert_eq!(how, Announce::Quiet);
    assert_eq!(voice.said(app), [(Announce::Alert, words)]);
}

/// Git's own folder is no project to search in, and the search says so.
#[gpui::test]
fn a_refused_search_says_why(cx: &mut TestAppContext) {
    let (profile, outside) = (Profile::create(), Profile::create());
    let project = outside.0.join(".git");
    std::fs::create_dir(&project).expect("a folder of the test project");
    let options = crate::options::Options {
        profile: Some(super::real_profile(&profile.0)),
        project: Some(project),
        ..super::tests_explorer::options()
    };
    let mut app = super::open_with(cx, options);
    let app = &mut app;
    app.activate();
    app.click("app-geppio-code");
    app.click("explorer-pick");
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
    let mut voice = Voice::of(app);
    let refused = so(Announce::Alert, search::texts::UNAVAILABLE);
    for _ in 0..2 {
        app.press("enter");
        assert_eq!(voice.said(app), from_ref(&refused));
    }
}

/// A replacement that cannot be prepared says why each time: here the Explorer has the project.
#[gpui::test]
fn a_refused_preview_says_why(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-activity-search");
    app.click("code-search-query");
    app.type_text("alpha");
    app.press("enter");
    app.advance(Duration::from_millis(5));
    app.click("code-search-replace");
    app.click("code-search-replacement");
    app.type_text("omega");
    app.click("code-search-include-0");
    let mut voice = Voice::of(app);
    pause(app);
    app.update(|wb, _, cx| wb.explorer_refresh(cx));
    let busy = search::replace::texts::BUSY;
    for _ in 0..2 {
        app.click("code-search-replace-preview");
        assert_eq!(voice.said(app), [so(Announce::Alert, busy)]);
        let shown = says(app, "code-search-feedback");
        assert_eq!(shown, Some(so(Announce::Quiet, busy)));
    }
    resume(app);
}

/// A search text and filters that are not accepted: said as they stop being so, and not with each
/// key after that.
#[gpui::test]
fn a_field_of_the_search_says_once_that_it_is_not_accepted(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-activity-search");
    app.click("code-search-filters");
    let mut voice = Voice::of(app);
    for (field, alert, written, why) in [
        ("path", "filters-alert", "../", FILTERS_INVALID),
        ("query", "query-alert", CONTROL, QUERY_INVALID),
    ] {
        app.click(&format!("code-search-{field}"));
        app.type_text(written);
        let alert = format!("code-search-{alert}");
        assert_eq!(says(app, &alert), Some(so(Announce::Quiet, why)), "{field}");
        app.type_text(written);
        assert_eq!(voice.said(app), [so(Announce::Status, why)], "{field}");
        app.press("ctrl-a backspace");
        assert_eq!(says(app, &alert), None, "{field}");
        assert_eq!(voice.said(app), [], "{field}");
    }
}

/// Local copies that cannot be read: their menu says so when it opens.
#[gpui::test]
fn the_local_copies_say_what_is_wrong_with_them(cx: &mut TestAppContext) {
    let profile = Profile::create();
    std::fs::write(profile.0.join("draft-recovery"), "no copies").expect("a broken file");
    let options = crate::options::Options {
        profile: Some(super::real_profile(&profile.0)),
        ..super::options()
    };
    let mut app = super::open_with(cx, options);
    app.click("app-geppio-code");
    app.click("code-editor-recovery");
    let said = says(&mut app, "draft-recovery-message");
    assert_eq!(said.map(|(how, _)| how), Some(Announce::Status));
}

/// The terminal waits for the Explorer, which has the project's grant and opens the folder again:
/// no shell starts.
#[gpui::test]
fn a_terminal_that_does_not_start_says_so(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let mut voice = Voice::of(app);
    pause(app);
    app.update(|wb, _, cx| wb.open_project_folder(cx));
    assert!(app.read(|wb, _| wb.project.is_lent()));
    app.update(|wb, window, cx| wb.terminal_start(window, cx));
    resume(app);
    app.advance(Duration::from_millis(100));
    let said = says(app, "terminal-feedback");
    assert_eq!(said, Some(so(Announce::Quiet, START_FAILED)));
    assert_eq!(voice.said(app), [so(Announce::Alert, START_FAILED)]);
}

/// The reports' window says what became of a reading; that one runs is only read.
#[gpui::test]
fn the_reports_say_the_end_of_a_reading(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.update(|wb, _, cx| wb.floating_open(&PROJECT_REPORTS, None, cx));
    app.settle();
    for (reading, way) in [(true, Announce::Quiet), (false, Announce::Status)] {
        app.update(|wb, _, cx| {
            wb.tools.session.reading = reading;
            cx.notify();
        });
        app.settle();
        let said = says(app, "tools-status").map(|(how, _)| how);
        assert_eq!(said, Some(way), "reading: {reading}");
    }
}

/// The project of the open dialog is not the one that the Explorer holds any more: no file opens,
/// and who asked for it hears why.
#[gpui::test]
fn quick_open_says_that_its_project_is_gone(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    app.type_text("notes");
    app.advance(SAID_AFTER);
    app.advance(Duration::from_millis(POLL_MS));
    let mut voice = Voice::of(app);
    app.update(|wb, _, _| wb.quick_open.root = None);
    app.click("quick-open-row-0");
    let stale = DocumentError::Stale.message();
    assert_eq!(voice.said(app), [so(Announce::Alert, stale)]);
    let shown = says(app, "quick-open-status");
    assert_eq!(shown, Some(so(Announce::Quiet, stale)));
}

/// What comes in a row, with each key or each page of output, is said once until another message
/// takes its place, whether it was heard in between or not.
#[test]
fn a_message_in_a_row_is_news_once() {
    let [fast, failed] = [INPUT_TOO_FAST, INPUT_FAILED].map(Notice::refused);
    let mut line = None;
    let mut heard = |notices: &[&Notice]| {
        for notice in notices {
            Notice::clone(notice).once_in(&mut line);
        }
        let (_, text) = line.as_mut().and_then(Notice::news)?;
        Some(text.msg())
    };
    assert_eq!(heard(&[&fast, &fast]), Some(INPUT_TOO_FAST));
    assert_eq!(heard(&[&fast]), None);
    assert_eq!(heard(&[&failed]), Some(INPUT_FAILED));
    assert_eq!(heard(&[&fast]), Some(INPUT_TOO_FAST));
}

/// Why the test channel does not take the window for idle; nothing when it does.
pub(super) fn busy(app: &mut ViewTest<Workbench>) -> Vec<&'static str> {
    app.update(|wb, window, cx| {
        let state = wb.app_state(0.0, window, cx);
        crate::channel::busy_reasons(false, &state)
    })
}

/// The test channel does not take the window for idle while an answer of Quick Open is still to be
/// said.
#[gpui::test]
fn the_window_is_idle_once_quick_open_said_its_answer(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click("code-quick-open");
    app.advance(Duration::from_millis(POLL_MS));
    assert_eq!(busy(app), [""; 0]);
    app.type_text("no");
    assert_eq!(busy(app), ["quick-open"]);
    app.advance(SAID_AFTER);
    assert_eq!(busy(app), [""; 0]);
}
