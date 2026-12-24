//! When a folder of the Explorer's tree is looked at, and what the person does meanwhile: every
//! press starts at once, an answer that comes late is asked again or waits, a burst of changes
//! makes few changes of the tree, and at rest there is nothing to wait for. What a change shows
//! is in `tests_explorer_follow`.
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use geppio_core::explorer::follow::{APART, GATHER, MOST, PROVE, SHARE, TURN};
use geppio_core::explorer::limits::DEPTH;
use geppio_core::explorer::write::Mutation;
use geppio_core::explorer::{ExplorerError, NodeId, NodeKind};
use geppio_platform::watch::What;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::Profile;
use super::tests_document_follow::{clean, reports, tab, watched};
use super::tests_explorer::{id_of, open_project, open_project_with, row_of};
use super::tests_explorer_follow::{
    GATHERED, MOMENT, NEXT, makes, refused_name, removes, rows, work,
};
use super::tests_explorer_listing::{pause, resume};
use super::tests_explorer_saved::change_and_save;
use super::tests_rest::assert_at_rest;
use super::tests_said::busy;
use crate::disk_follow::disk_now;
use crate::explorer_follow::Tests;
use crate::explorer_view::Closing;
use crate::signal::Signal;
use crate::workbench::Workbench;

/// Sets or clears one of the tree's signals. The job that waited for it goes on.
fn swap(
    app: &mut ViewTest<Workbench>,
    held: bool,
    which: fn(&mut Tests) -> &mut Option<Arc<Signal>>,
) {
    app.update(|wb, _, _| {
        let signal = which(&mut wb.disk.tree.tests);
        let before = std::mem::replace(signal, held.then(Arc::default));
        before.into_iter().for_each(|signal| signal.notify());
    });
}

/// Holds the looks of the tree back before they start, or lets them run again.
fn hold(app: &mut ViewTest<Workbench>, held: bool) {
    swap(app, held, |tests| &mut tests.gate);
}

/// Holds back what the looks of the tree found, before it is an answer, or lets it go on.
fn hold_answers(app: &mut ViewTest<Workbench>, held: bool) {
    swap(app, held, |tests| &mut tests.late);
}

/// Lets the answer that is held back go on, and holds the next one.
fn answer(app: &mut ViewTest<Workbench>) {
    app.update(|wb, _, _| {
        let late = wb.disk.tree.tests.late.as_ref();
        late.expect("they are held back").notify();
    });
}

/// What the tree shows after it was listed again, which has to be what it showed.
fn as_listed_again(app: &mut ViewTest<Workbench>, why: &str) -> Vec<String> {
    let shown = rows(app);
    app.click("explorer-refresh");
    assert_eq!(rows(app), shown, "{why}");
    shown
}

/// A folder that unfolds shows the rows it had, then what happened there meanwhile, of which
/// nothing was heard.
#[gpui::test]
fn a_folder_that_unfolds_is_looked_at(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    app.click(&row_of(app, "src"));
    watched(app);
    let (looks, _) = work(app);
    std::fs::write(project.join(r"src\made.rs"), "").expect("another program's file");
    // The watch says it, and it is of no folder that shows.
    reports(app, &[(What::Added, r"src\made.rs")]);
    app.advance(NEXT);
    assert_eq!(work(app), (looks, 0));
    hold(app, true);
    app.click(&row_of(app, "src"));
    let had = [
        "docs",
        "src",
        "src/lib.rs",
        "src/main.rs",
        "notes.txt",
        "README.md",
    ];
    assert_eq!(rows(app), had, "at once");
    hold(app, false);
    app.settle();
    assert!(rows(app).contains(&"src/made.rs".to_owned()));
    assert_eq!(work(app), (looks + 1, 1));
    // Folded and unfolded again, one look finds nothing new, once the tree has rested.
    app.click(&row_of(app, "src"));
    app.click(&row_of(app, "src"));
    app.advance(NEXT);
    assert_eq!(work(app), (looks + 2, 1));
}

/// What the application itself makes and renames in the tree is known to the grant: the look
/// that its notices ask for changes nothing.
#[gpui::test]
fn the_applications_own_writes_change_the_tree_once(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    app.click(&row_of(app, "src"));
    watched(app);
    let (looks, _) = work(app);
    let writes = |app: &mut ViewTest<Workbench>, operation, node: &str, name: &str| {
        let node = id_of(app, node);
        app.update(|wb, window, cx| wb.explorer_prompt(operation, Some(node), window, cx));
        app.update(|wb, _, cx| {
            let field = &wb.explorer.form_field;
            field.update(cx, |field, cx| field.set_text(name, cx));
        });
        app.click("explorer-name-submit");
    };
    writes(app, Mutation::CreateFile, "src", "new.rs");
    reports(
        app,
        &[(What::Added, r"src\new.rs"), (What::Modified, "src")],
    );
    app.advance(NEXT);
    writes(app, Mutation::RenameFile, "new.rs", "other.rs");
    let renamed = [
        (What::RenamedFrom, r"src\new.rs"),
        (What::RenamedTo, r"src\other.rs"),
    ];
    reports(app, &renamed);
    app.advance(NEXT);
    assert_eq!(work(app), (looks + 2, 0), "one look for each");
    assert!(rows(app).contains(&"src/other.rs".to_owned()));
}

/// Every press starts at once while a look is in flight, and its result stays: the answer, which
/// was found before it, comes after. In the end the tree shows what the disk holds, also when the
/// press gave the folder something else to hold and listed nothing, as a save in it does.
#[gpui::test]
fn a_press_during_a_look_starts_at_once(cx: &mut TestAppContext) {
    /// Does something with the project, and says whether it took effect.
    type Press = fn(&mut ViewTest<Workbench>, &Path) -> bool;
    let presses: [(&str, Press); 6] = [
        ("unfold, listing", |app, _| {
            app.click(&row_of(app, "docs"));
            rows(app).contains(&"docs!".to_owned())
        }),
        ("fold", |app, _| {
            app.click(&row_of(app, "src"));
            !rows(app).contains(&"src/lib.rs".to_owned())
        }),
        ("open", |app, _| {
            app.click(&row_of(app, "notes.txt"));
            tab(app, "notes.txt") == clean("alpha\n")
        }),
        ("make a file", |app, _| {
            let folder = id_of(app, "src");
            app.update(|wb, window, cx| {
                wb.explorer_prompt(Mutation::CreateFile, Some(folder), window, cx);
            });
            app.update(|wb, _, cx| {
                let field = &wb.explorer.form_field;
                field.update(cx, |field, cx| field.set_text("new.rs", cx));
            });
            app.click("explorer-name-submit");
            rows(app).contains(&"src/new.rs".to_owned())
        }),
        ("refresh", |app, _| {
            app.click("explorer-refresh");
            rows(app).contains(&"src/made.rs".to_owned())
        }),
        ("save", |app, project| {
            app.click(&row_of(app, "lib.rs"));
            change_and_save(app, &project.join(r"src\lib.rs"));
            !rows(app).contains(&"src/made.rs".to_owned())
        }),
    ];
    for (why, press) in presses {
        let mut opened = open_project(cx);
        let (app, project) = opened.parts();
        app.click(&row_of(app, "src"));
        watched(app);
        hold_answers(app, true);
        makes(app, &project, r"src\made.rs");
        app.advance(GATHERED);
        assert!(!rows(app).contains(&"src/made.rs".to_owned()), "{why}");
        assert!(press(app, &project), "{why}");
        hold_answers(app, false);
        app.settle();
        app.advance(NEXT * 2);
        let shown = as_listed_again(app, why);
        let made = shown.contains(&"src/made.rs".to_owned());
        assert_eq!(made, why != "fold", "{why}: {shown:?}");
    }
}

/// The project closes while a folder is looked at, and another one opens. That one is followed at
/// once and waits for no answer about the first, which is for nobody whenever it comes.
#[gpui::test]
fn an_answer_does_not_outlive_its_project(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    watched(app);
    hold_answers(app, true);
    makes(app, &project, "made.txt");
    app.advance(GATHERED);
    app.click("explorer-release");
    assert!(app.read(|wb, _| wb.explorer.session().root().is_none()));
    let watches = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.disk.watches().len());
    assert_eq!(watches(app), 0, "nothing is watched without a project");
    // It is held back still; the next ones are not.
    let first = app.update(|wb, _, _| wb.disk.tree.tests.late.take());
    app.click("explorer-pick");
    assert_eq!(watches(app), 1);
    watched(app);
    makes(app, &project, "again.txt");
    app.advance(GATHERED);
    let shown = rows(app);
    for name in ["made.txt", "again.txt"] {
        assert!(shown.contains(&name.to_owned()), "{shown:?}");
    }
    assert_eq!(work(app).1, 1);
    first.expect("it was held back").notify();
    app.settle();
    app.advance(NEXT);
    assert_eq!((rows(app), work(app).1), (shown, 1));
}

/// Looks that nobody waits for any more stop: none of their folders shows, or the project was
/// closed. While one of the folders shows they go on.
#[gpui::test]
fn looks_that_nobody_waits_for_stop(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    for name in ["src", "docs"] {
        app.click(&row_of(app, name));
    }
    watched(app);
    hold(app, true);
    let looks = |app: &ViewTest<Workbench>| {
        let looks = app.read(|wb, _| wb.disk.tree.listing());
        looks.expect("looks are in flight")
    };
    for path in [r"docs\made.md", r"src\made.rs"] {
        makes(app, &project, path);
    }
    app.advance(GATHERED);
    let both = looks(app);
    app.click(&row_of(app, "docs"));
    assert!(!both.is_stopping(), "`src` shows");
    app.click(&row_of(app, "src"));
    assert!(both.is_stopping());
    makes(app, &project, "made.txt");
    app.advance(GATHERED);
    let root = looks(app);
    assert!(!root.is_stopping());
    app.click("explorer-release");
    assert!(root.is_stopping());
}

/// What the Explorer holds no more is freed off the interface's thread: the listing that a change
/// replaced, an answer about a folder that was listed again meanwhile, and one that is refused.
#[gpui::test]
fn what_is_held_no_more_is_freed_off_the_thread(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    watched(app);
    // How many times what has a type named so was given to be freed since the last call.
    let freed = |app: &ViewTest<Workbench>, name: &str| {
        let freed = app.read(|wb, _| wb.explorer.tree.take_freed());
        freed.iter().filter(|freed| freed.contains(name)).count()
    };
    freed(app, "");
    makes(app, &project, "made.txt");
    app.advance(GATHERED);
    assert_eq!(freed(app, "::Relisted"), 1);
    app.advance(NEXT);
    hold_answers(app, true);
    makes(app, &project, "again.txt");
    app.advance(GATHERED);
    app.click("explorer-refresh");
    freed(app, "");
    hold_answers(app, false);
    app.settle();
    assert_eq!(freed(app, "::Found"), 1);
    app.advance(NEXT);
    refused_name(app, &project, "bad.", true);
    app.advance(GATHERED);
    assert_eq!(freed(app, "::Refused"), 1);
}

/// While an operation runs and while Edit is on the tree does not change by itself, and no folder
/// is looked at. What was heard and found shows once that ends, with nothing else to ask for it.
#[gpui::test]
fn a_change_waits_until_the_explorer_is_free(cx: &mut TestAppContext) {
    for found in [false, true] {
        let mut opened = open_project_with(cx, false, 0);
        let (app, project) = opened.parts();
        watched(app);
        let (looks, _) = work(app);
        let holds = |app: &mut ViewTest<Workbench>, name: &str| {
            hold_answers(app, found);
            makes(app, &project, name);
            if found {
                app.advance(GATHERED);
            }
        };
        let waited = |app: &mut ViewTest<Workbench>, name: &str, looked: usize| {
            hold_answers(app, false);
            app.advance(NEXT);
            assert!(!rows(app).contains(&name.to_owned()), "{name}, {found}");
            assert_eq!(work(app).0, looks + looked, "{name}, {found}");
        };
        // Another program's file comes while a folder is listed for the first time.
        holds(app, "one.txt");
        pause(app);
        app.click(&row_of(app, "docs"));
        waited(app, "one.txt", usize::from(found));
        resume(app);
        app.settle();
        assert!(rows(app).contains(&"one.txt".to_owned()), "{found}");
        app.advance(NEXT);
        let looks = work(app).0;
        holds(app, "two.txt");
        app.click("edit-layout");
        hold_answers(app, false);
        app.advance(NEXT);
        assert!(!rows(app).contains(&"two.txt".to_owned()), "{found}");
        assert_eq!(work(app).0, looks + usize::from(found), "{found}");
        app.click("edit-conclude");
        assert!(rows(app).contains(&"two.txt".to_owned()), "{found}");
    }
}

/// The window is closing: nothing is looked at any more.
#[gpui::test]
fn a_window_that_closes_looks_at_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    watched(app);
    let before = work(app);
    app.update(|wb, _, _| wb.explorer.closing = Closing::Warning);
    makes(app, &project, "made.txt");
    app.advance(NEXT);
    assert_eq!(work(app), before);
}

/// A program that makes a file every 20 ms: the tree changes four times a second at most, and
/// less when a change costs more, as when the listing does. The last file shows in the end, and a
/// change after a quiet time waits for nothing but its notices.
#[gpui::test]
fn a_burst_makes_few_changes(cx: &mut TestAppContext) {
    let ms = Duration::from_millis;
    let cases = [
        // What a change of the tree costs, what a listing costs, the time between two changes, and how
        // many there are while the burst goes on.
        (0, 0, APART, 8),
        (40, 0, 40 * SHARE, 5),
        (0, 50, 50 * SHARE, 4),
    ];
    for (changing, looking, apart, expected) in cases {
        let mut opened = open_project(cx);
        let (app, project) = opened.parts();
        watched(app);
        app.update(|wb, _, _| {
            let tests = &mut wb.disk.tree.tests;
            (tests.changing, tests.looking) = (changing, looking);
        });
        let burst = 100;
        for n in 0..burst {
            makes(app, &project, &format!("b{n:03}.txt"));
            app.advance(ms(20));
        }
        assert_eq!(work(app).1, expected, "with {apart} ms between two");
        app.advance(ms(apart + GATHER));
        app.advance(ms(apart + GATHER));
        assert!(rows(app).contains(&format!("b{:03}.txt", burst - 1)));
        app.advance(ms(10 * apart));
        makes(app, &project, "later.txt");
        app.advance(GATHERED);
        assert!(rows(app).contains(&"later.txt".to_owned()), "{apart}");
    }
}

/// One change asks the tree about the row that came and about no other, whatever its folder
/// holds. A look that finds nothing new asks nothing.
#[gpui::test]
fn a_change_asks_about_its_row_alone(cx: &mut TestAppContext) {
    for files in [6, 600] {
        let mut opened = open_project_with(cx, true, files);
        let (app, project) = opened.parts();
        watched(app);
        let asked = |app: &ViewTest<Workbench>| {
            let work = app.read(|wb, _| wb.explorer.tree.take_work());
            (work.syncs, work.relisted, work.asked)
        };
        asked(app);
        makes(app, &project, "made.txt");
        app.advance(GATHERED);
        // The row, and whether it has children.
        assert_eq!(asked(app), (1, 1, 2), "{files}, it came");
        app.advance(NEXT);
        removes(app, &project, "made.txt");
        app.advance(GATHERED);
        assert_eq!(asked(app), (1, 1, 0), "{files}, it went");
        app.advance(NEXT);
        let (looks, _) = work(app);
        reports(app, &[(What::Added, "never.txt")]);
        app.advance(GATHERED);
        assert_eq!(work(app).0, looks + 1);
        assert_eq!(asked(app), (0, 0, 0), "{files}, nothing new");
    }
}

/// Many folders are due at once and their listings take long: the small ones show first, and the
/// others follow, once every folder has rested as long as those took.
#[gpui::test]
fn the_small_folders_show_first(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let folders = ["a", "b", "c", "d", "e"];
    for (at, name) in folders.iter().enumerate() {
        std::fs::create_dir(project.join(name)).expect("a folder");
        // The first folder is the largest one.
        for n in 0..=(folders.len() - at) {
            std::fs::write(project.join(name).join(format!("{n}.txt")), "").expect("a file");
        }
    }
    app.click("explorer-refresh");
    // From the last one up, so that each row is on screen when it is clicked.
    for name in folders.iter().rev() {
        app.click(&row_of(app, name));
    }
    watched(app);
    app.advance(NEXT);
    // Three looks reach the end of a turn.
    let each = TURN / 2 - 1;
    app.update(|wb, _, _| wb.disk.tree.tests.looking = each);
    for name in folders {
        makes(app, &project, &format!(r"{name}\made.txt"));
    }
    app.advance(GATHERED);
    let made = |app: &ViewTest<Workbench>| {
        let shown = rows(app).into_iter();
        let made = shown.filter_map(|row| Some(row.strip_suffix("/made.txt")?.to_owned()));
        made.collect::<Vec<_>>()
    };
    assert_eq!(made(app), ["c", "d", "e"]);
    app.advance(Duration::from_millis(3 * each) - MOMENT);
    assert_eq!(made(app), ["c", "d", "e"]);
    app.advance(MOMENT);
    assert_eq!(made(app), folders);
}

/// More folders change all the time than one job looks at, and the small ones are ready again
/// each time. The large ones, which the first job leaves, come first in the next one.
#[gpui::test]
fn every_folder_gets_its_turn(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let names: Vec<String> = (0..12).map(|n| format!("f{n:02}")).collect();
    for (at, name) in names.iter().enumerate() {
        std::fs::create_dir(project.join(name)).expect("a folder");
        let files = if at < 10 { 0 } else { 9 };
        for n in 0..files {
            std::fs::write(project.join(name).join(format!("{n}.txt")), "").expect("a file");
        }
    }
    app.click("explorer-refresh");
    for name in &names {
        let id = id_of(app, name);
        app.update(|wb, _, cx| wb.explorer_toggle(id, NodeKind::Directory, cx));
    }
    watched(app);
    app.advance(NEXT);
    // Ten looks are a turn, and each folder rests as long as all of them took.
    app.update(|wb, _, _| wb.disk.tree.tests.looking = TURN / 10);
    let first = |app: &ViewTest<Workbench>| {
        let shown = rows(app).into_iter();
        let first = shown.filter_map(|row| Some(row.strip_suffix("/made 0.txt")?.to_owned()));
        first.collect::<Vec<_>>()
    };
    for (round, shown) in [(0, 10), (1, 12), (2, 12)] {
        for name in &names {
            makes(app, &project, &format!(r"{name}\made {round}.txt"));
        }
        app.advance(NEXT);
        assert_eq!(first(app), names[..shown], "round {round}");
    }
}

/// A folder too deep to be listed unfolds with the line that says so. Nothing can be found there: it
/// is asked for once, and is not due for ever.
#[gpui::test]
fn a_folder_too_deep_does_not_stay_due(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let names: Vec<String> = (1..=DEPTH).map(|level| format!("{level:02}")).collect();
    std::fs::create_dir_all(project.join(names.join(r"\"))).expect("folders of the project");
    app.click("explorer-refresh");
    for name in &names {
        let id = id_of(app, name);
        app.update(|wb, _, cx| wb.explorer_toggle(id, NodeKind::Directory, cx));
    }
    let deepest = id_of(app, &names[DEPTH - 1]);
    let refused = app.read(|wb, _| wb.explorer.session().error_of(deepest));
    assert_eq!(refused, Some(ExplorerError::Depth));
    watched(app);
    app.advance(NEXT);
    assert!(!app.read(|wb, _| wb.tree_looks()));
}

/// Folders that are gone by the time they are due are asked for once, however many they are.
#[gpui::test]
fn folders_that_are_gone_do_not_stay_due(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, _) = opened.parts();
    watched(app);
    app.advance(NEXT);
    let (looks, _) = work(app);
    app.update(|wb, _, cx| {
        let now = disk_now(cx);
        let gone = (1 << 40..).take(2 * MOST + 1).map(NodeId);
        wb.disk.tree.wants(gone, now);
        wb.disk_look_due(now, cx);
        assert!(!wb.tree_looks());
    });
    assert_eq!(work(app).0, looks);
}

/// While the project is watched, the window's activation looks at the project's own folder
/// alone, which nobody reports moved. When the watch ended, it looks at every folder that shows,
/// once a second at most, and starts another watch.
#[gpui::test]
fn an_activation_looks_where_nothing_is_watched(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    watched(app);
    let turn_to = |app: &mut ViewTest<Workbench>| {
        app.advance(Duration::from_secs(1));
        app.deactivate();
        app.activate();
    };
    let write = |name: &str| std::fs::write(project.join("src").join(name), "").expect("a file");
    turn_to(app);
    let (looks, _) = work(app);
    turn_to(app);
    assert_eq!(work(app), (looks + 1, 0), "the project's folder");
    // The watch ends: what it did not say any more is found once, then at each activation.
    write("one.rs");
    app.update(|wb, _, _| wb.project_watch().expect("it is followed").ends());
    app.advance(GATHERED);
    assert_eq!(work(app), (looks + 3, 1));
    assert!(rows(app).contains(&"src/one.rs".to_owned()));
    write("two.rs");
    turn_to(app);
    assert_eq!(work(app), (looks + 5, 2));
    assert!(rows(app).contains(&"src/two.rs".to_owned()));
    let over = app.read(|wb, _| wb.project_watch().map(|watch| watch.is_over()));
    assert_eq!(over, Some(false), "another watch");
    write("three.rs");
    app.deactivate();
    app.activate();
    assert_eq!(work(app), (looks + 5, 2), "within the same second");
    // The new watch opens, and has every folder looked at.
    watched(app);
    app.advance(NEXT);
    assert!(rows(app).contains(&"src/three.rs".to_owned()));
}

/// The project's folder is moved away: nobody says so, and the next activation finds it. The
/// rows stay below the reason, which goes when the folder is back.
#[gpui::test]
fn a_project_folder_that_was_moved_is_found_on_activation(cx: &mut TestAppContext) {
    let elsewhere = Profile::create();
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    watched(app);
    let away = elsewhere.0.join("moved");
    let before = rows(app);
    let turn_to = |app: &mut ViewTest<Workbench>| {
        app.advance(Duration::from_secs(1));
        app.deactivate();
        app.activate();
    };
    std::fs::rename(&project, &away).expect("another program moves the project");
    turn_to(app);
    assert_eq!(rows(app), before, "it may pass");
    app.advance(Duration::from_millis(PROVE));
    let root = id_of(app, "<root>");
    let refused = app.read(|wb, _| wb.explorer.session().error_of(root));
    assert_eq!(refused, Some(ExplorerError::Unavailable));
    let shown = rows(app);
    assert_eq!((shown[0].as_str(), &shown[1..]), ("!", &before[..]));
    std::fs::rename(&away, &project).expect("and back");
    turn_to(app);
    assert_eq!(rows(app), before);
}

/// The project's folder is deleted, which ends its watch. Its rows stay, below the reason once that
/// is found again.
#[gpui::test]
fn a_project_folder_that_was_deleted_says_so(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    watched(app);
    let before = rows(app);
    std::fs::remove_dir_all(&project).expect("another program deletes the project");
    app.update(|wb, _, _| wb.project_watch().expect("it is followed").ends());
    app.advance(GATHERED);
    assert_eq!(rows(app), before, "it may pass");
    app.advance(Duration::from_millis(PROVE));
    let root = id_of(app, "<root>");
    let refused = app.read(|wb, _| wb.explorer.session().error_of(root));
    assert_eq!(refused, Some(ExplorerError::Unavailable));
    let shown = rows(app);
    assert_eq!((shown[0].as_str(), &shown[1..]), ("!", &before[..]));
}

/// The disk moves on in folders that are folded and inside files: no frame, no timer, no look.
/// The same after changes that showed. A folder that holds what it did after its notices is looked
/// at, and nothing is drawn.
#[gpui::test]
fn at_rest_there_is_no_timer_and_no_frame(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "docs"));
    watched(app);
    for round in 0..2 {
        makes(app, &project, &format!("made {round}.txt"));
        app.advance(NEXT);
        removes(app, &project, &format!("made {round}.txt"));
        app.advance(NEXT);
        // What the steps so far left behind.
        app.fire_timers();
        assert_at_rest(app, &[]);
        let looks = app.read(|wb, _| wb.tree_looks());
        assert!(!looks, "the test channel finds it idle");
        let (before, frames) = (work(app), app.frames_requested());
        reports(
            app,
            &[
                (What::Added, r"target\debug\main.o"),
                (What::Added, r"src\other.rs"),
                (What::Removed, r"src\lib.rs"),
                (What::Modified, "notes.txt"),
                (What::Modified, "src"),
                (What::Added, r".git\index.lock"),
                (What::RenamedTo, ".git"),
            ],
        );
        assert_eq!(app.frames_requested(), frames);
        assert_at_rest(app, &[]);
        assert_eq!(work(app), before);
        let (looks, changes) = before;
        let frames = app.frames_requested();
        reports(app, &[(What::Added, "never.txt")]);
        app.elapse(GATHERED);
        assert_eq!(work(app), (looks + 1, changes));
        assert_eq!(app.frames_requested(), frames);
    }
}

/// While the Explorer is not on screen its tree follows the disk and asks for no frame. It shows
/// what changed when it is back.
#[gpui::test]
fn a_tree_that_is_not_on_screen_asks_for_no_frame(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    for name in ["src", "docs"] {
        app.click(&row_of(app, name));
    }
    watched(app);
    app.click("code-activity-search");
    // The project's memory has written what is open.
    app.fire_timers();
    let ((_, changes), frames) = (work(app), app.frames_requested());
    app.elapse(NEXT);
    assert_eq!(app.frames_requested(), frames, "the control");
    makes(app, &project, r"src\made.rs");
    app.elapse(GATHERED);
    assert_eq!(work(app).1, changes + 1);
    assert_eq!(app.frames_requested(), frames);
    app.elapse(NEXT);
    // An unfolded folder that goes is followed no more, with no frame to say so.
    let told = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.disk.tree.tests.told);
    let before = told(app);
    removes(app, &project, "docs");
    app.elapse(GATHERED);
    assert_eq!(told(app), before + 1);
    assert_eq!(app.frames_requested(), frames);
    app.click("code-activity-explorer");
    let shown = rows(app);
    assert!(shown.contains(&"src/made.rs".to_owned()) && !shown.contains(&"docs".to_owned()));
}

/// The folders that show are told to the watch and to the pace when one unfolds, folds or goes,
/// and not for a file that comes or that opens: it costs every unfolded folder.
#[gpui::test]
fn the_folders_that_show_are_told_when_they_change(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    app.click(&row_of(app, "src"));
    watched(app);
    type Step = fn(&mut ViewTest<Workbench>, &Path);
    let steps: [(&str, Step, usize); 5] = [
        ("a file comes", |app, p| makes(app, p, r"src\made.rs"), 0),
        (
            "a file opens",
            |app, _| app.click(&row_of(app, "lib.rs")),
            0,
        ),
        ("one unfolds", |app, _| app.click(&row_of(app, "docs")), 1),
        ("one folds", |app, _| app.click(&row_of(app, "docs")), 1),
        ("one goes", |app, p| removes(app, p, "src"), 1),
    ];
    for (why, step, times) in steps {
        let told = |app: &ViewTest<Workbench>| app.read(|wb, _| wb.disk.tree.tests.told);
        let before = told(app);
        step(app, &project);
        app.advance(NEXT);
        assert_eq!(told(app) - before, times, "{why}");
    }
}

/// The test channel does not take the window for idle while a folder is due or being looked at. One
/// that waits for the person is neither.
#[gpui::test]
fn a_folder_that_waits_for_the_person_is_not_looked_at(cx: &mut TestAppContext) {
    let mut opened = open_project_with(cx, false, 0);
    let (app, project) = opened.parts();
    watched(app);
    assert_eq!(busy(app), [""; 0]);
    makes(app, &project, "made.txt");
    assert_eq!(busy(app), ["disk"], "it is due");
    hold_answers(app, true);
    app.advance(GATHERED);
    assert_eq!(busy(app), ["disk"], "it is being looked at");
    app.click("edit-layout");
    assert_eq!(busy(app), [""; 0], "it waits for the end of Edit");
    app.click("edit-conclude");
    assert_eq!(busy(app), ["disk"]);
    answer(app);
    app.settle();
    hold_answers(app, false);
    app.advance(NEXT);
    assert_eq!(busy(app), [""; 0]);
}

/// Whatever a notice names, the tree shows what the disk holds.
#[gpui::test]
fn a_notice_that_lies_changes_nothing(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    let project: &Path = &project;
    app.click(&row_of(app, "src"));
    watched(app);
    let before = rows(app);
    for lie in [
        (What::Added, "never.txt"),
        (What::Removed, "notes.txt"),
        (What::RenamedTo, r"src\..\..\outside.txt"),
        (What::Added, r"SRC\LIB.RS"),
        (What::Removed, r"src\never.rs"),
        (What::Added, r"..\outside.txt"),
        (What::Added, ""),
        (What::Added, r"\"),
        (What::Added, r"src\"),
    ] {
        reports(app, &[lie]);
        app.advance(NEXT);
        assert_eq!(rows(app), before, "{lie:?}");
        assert_eq!(work(app).1, 0, "{lie:?}");
    }
    assert!(project.join("notes.txt").exists());
}
