//! What a screen reader says of the Explorer's operations ([`crate::said`]): which folders were
//! refused and why, what is wrong with a name, what became of the project. Each is said when it
//! happens, also with its panel out of sight, and is only read where it shows.
use std::path::Path;
use std::slice::from_ref;
use std::time::Duration;

use geppio_core::explorer::write::{self, Mutation};
use geppio_core::explorer::{ExplorerError, NodeKind};
use geppui::Announce;
use gpui::TestAppContext;

use super::tests_explorer::{element, id_of, open_project, refused, row_of, verbatim};
use super::tests_explorer_listing::{in_flight, line, pause, resume};
use super::tests_said::{Said, Voice, panel_says, says, so};
use crate::i18n::{Msg, Text, TextArg};
use crate::said::SAID_AFTER;

/// `folders` were refused, all because of a name that the Explorer does not support.
fn refusal(folders: impl Into<TextArg>) -> Said {
    let why = ExplorerError::Unsupported.text();
    let text = Text::with(Msg::ExplorerRowTitle, [folders.into(), why.into()]);
    so(Announce::Alert, text)
}

#[gpui::test]
fn a_refused_folder_is_said_each_time_it_is_asked_for(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let mut voice = Voice::of(app);
    refused(&project, "big");
    app.click("explorer-refresh");
    assert_eq!(voice.said(app), [], "nobody asked for the folder yet");
    app.click(&row_of(app, "big"));
    let folder = id_of(app, "big");
    let why = refusal("big");
    assert_eq!(voice.said(app), from_ref(&why));
    // Its line in the tree has the words and says nothing: it scrolls with the rows.
    let row = element(app, &line(folder));
    let words = so(Announce::Quiet, ExplorerError::Unsupported.text()).1;
    assert_eq!((row.name, row.live), (Some(words), None));
    // The next operation is about another folder.
    app.click(&row_of(app, "docs"));
    assert!(app.exists(&line(folder)));
    assert_eq!(voice.said(app), []);
    // Asked for again, it is said again, though the person went on to another panel.
    pause(app);
    app.click(&format!("explorer-retry-{}", folder.0));
    app.click("code-activity-search");
    assert_eq!(voice.said(app), []);
    resume(app);
    assert!(!app.exists(&line(folder)));
    assert_eq!(voice.said(app), [why]);
    // Who stops the listing is not refused the folder again.
    app.click("code-activity-explorer");
    pause(app);
    app.click(&format!("explorer-retry-{}", folder.0));
    in_flight(app).stop();
    resume(app);
    assert!(app.exists(&line(folder)));
    let stopped = Msg::ExplorerListingStopped;
    assert_eq!(voice.said(app), [so(Announce::Status, stopped)]);
}

/// Folders refused for one reason are one message, with up to three names or their number. What
/// the project is listed again for by itself is said of none.
#[gpui::test]
fn folders_refused_together_are_said_together(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let names = ["a", "b", "c", "d"];
    for name in names {
        std::fs::create_dir(project.join(name)).expect("a folder of the test project");
    }
    app.click("explorer-refresh");
    for name in names {
        app.click(&row_of(app, name));
    }
    let spoils = |name: &str, project: &Path| {
        let bad = verbatim(&project.join(name).join("bad."));
        std::fs::write(bad, "").expect("a name the Explorer refuses");
    };
    let mut voice = Voice::of(app);
    for name in &names[..3] {
        spoils(name, &project);
    }
    app.click("explorer-refresh");
    assert_eq!(voice.said(app), [refusal("a, b, c")]);
    spoils("d", &project);
    app.click("explorer-refresh");
    let four = Text::with(Msg::ExplorerFolders, [TextArg::grouped(4)]);
    assert_eq!(voice.said(app), [refusal(four)]);
    app.update(|wb, _, cx| wb.explorer_refresh_unasked(cx));
    app.settle();
    assert_eq!(voice.said(app), []);
}

/// An operation of the Explorer works on a copy of its session: what is still to be said as it
/// starts is not said again when the copy comes back.
#[gpui::test]
fn what_is_news_as_an_operation_starts_is_said_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let docs = id_of(app, "docs");
    let mut voice = Voice::of(app);
    app.update(|wb, _, cx| {
        wb.explorer.update(None, |s| s.open_failed(None));
        wb.explorer_toggle(docs, NodeKind::Directory, cx);
    });
    app.settle();
    let notice = app.read(|wb, _| wb.explorer.session().mutation_notice().cloned());
    let notice = notice.expect("what became of the last write");
    assert_eq!(voice.said(app), [so(Announce::Status, notice)]);
}

/// What is wrong with a name shows with each key. It is said once the typing stopped, and at once
/// when the person submits it.
#[gpui::test]
fn the_name_form_says_why_a_name_is_not_accepted(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let mut voice = Voice::of(app);
    app.update(|wb, window, cx| wb.explorer_prompt(Mutation::CreateFile, None, window, cx));
    app.settle();
    let status = "explorer-name-status";
    assert_eq!(says(app, status), None);
    let why = write::form_message(Mutation::CreateFile, "", "con").expect("a refused name");
    app.type_text("con");
    assert_eq!(says(app, status), Some(so(Announce::Quiet, why)));
    let wait = Duration::from_millis(1);
    app.advance(SAID_AFTER - wait);
    assert_eq!(voice.said(app), []);
    app.elapse(wait);
    assert_eq!(voice.said(app), [so(Announce::Status, why)]);
    // The same again, while it stays wrong for the same reason, is not said; submitted, it is.
    app.type_text(" ");
    app.advance(SAID_AFTER);
    let still = says(app, status).expect("still refused").1;
    assert_eq!(voice.said(app), []);
    app.press("enter");
    assert_eq!(voice.said(app), [(Announce::Alert, still)]);
    // A name that is accepted has nothing to say, and one that was right in between is wrong anew.
    app.press("ctrl-a");
    app.type_text("context.txt");
    app.advance(SAID_AFTER);
    assert_eq!(says(app, status), None);
    assert_eq!(voice.said(app), []);
    app.press("ctrl-a");
    app.type_text("con");
    app.advance(SAID_AFTER);
    assert_eq!(voice.said(app), [so(Announce::Status, why)]);
    // A form that closes meanwhile says nothing.
    app.press("ctrl-a");
    app.type_text("a/b");
    app.press("escape");
    app.advance(SAID_AFTER);
    assert_eq!(voice.said(app), []);
}

/// What became of the project is said when it happens, with the menu that shows it closed: that
/// it closed, for one. The menu is only read, and so is the Explorer's own message there.
#[gpui::test]
fn what_became_of_the_project_is_said_as_it_happens(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    let refusal = Msg::ExplorerErrorUnavailable;
    panel_says(app, &refusal.into());
    let mut voice = Voice::of(app);
    let menu = "workspace-status";
    app.click("project-chip");
    assert_eq!(says(app, menu), Some(so(Announce::Quiet, refusal)));
    app.press("escape");
    assert_eq!(voice.said(app), []);
    app.update(|wb, _, cx| wb.release_project(cx));
    app.settle();
    let message = app.read(|wb, _| wb.explorer.workspace.as_ref().and_then(|own| own.message()));
    let closed = so(Announce::Status, message.expect("the project's notice"));
    assert_eq!(voice.said(app), from_ref(&closed));
    app.click("project-chip");
    assert_eq!(says(app, menu), Some((Announce::Quiet, closed.1)));
    // The same record written again says nothing new.
    app.update(|wb, _, cx| {
        let status = wb.explorer.workspace.clone().expect("the project's record");
        wb.workspace_status(status, cx);
    });
    app.settle();
    assert_eq!(voice.said(app), []);
}
