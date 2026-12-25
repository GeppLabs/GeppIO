//! A text from outside keeps its own order wherever it is shown. A name, a line of a file or a
//! commit can hold a character that turns the direction of the text after it and is not seen
//! itself. In a project full of them each screen shows the mark in its place: nothing that is
//! laid out has one ([`Turned`]), and no name or description that assistive technology reads.
//! What the application opens, searches and writes has the true name.
use std::path::PathBuf;
use std::time::Duration;

use geppio_app_core::notifications::{Level, Notification};
use geppio_app_core::questions::said;
use geppio_core::document::dialogs::{overwrite, unsaved};
use geppio_core::git::GitComparison;
use geppio_core::git::history::{Detail, File, Page, Summary};
use geppio_core::git::status::WORKING_BASIS;
use geppio_core::layout::Region;
use geppio_core::workbench::model::{Composition, CompositionMode, UserBar};
use geppui::editor::words::reorders;
use geppui::testing::ViewTest;
use gpui::TestAppContext;

use super::Profile;
use super::tests_explorer::{element, options, row_of};
use super::tests_git::{Script, alone, open_git_window, refresh, snapshot};
use super::turned::Turned;
use crate::floating::Kind;
use crate::git_fs::{Reply, Request};
use crate::i18n::{Msg, Text};
use crate::options::Options;
use crate::workbench::Workbench;

/// Would be read as `phototxt.jpg`.
const PHOTO: &str = "photo\u{202e}gpj.txt";
const SHOWN: &str = "photo\u{fffd}gpj.txt";
/// Each of the others that begin another order, and what ends it.
const FOLDER: &str = "\u{202a}a\u{202b}b\u{202c}c\u{202d}d\u{2066}e\u{2067}f\u{2068}g\u{2069}";
const MARKED: &str = "\u{fffd}a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}e\u{fffd}f\u{fffd}g\u{fffd}";

/// The project's folder.
const PROJECT: &str = "pro\u{202e}ject";
const PROJECT_SHOWN: &str = "pro\u{fffd}ject";

/// A file of Git's lists, which show its name before its folder's.
const INSIDE: &str = "a\u{202e}b/c.txt";
const INSIDE_SHOWN: &str = "a\u{fffd}b/c.txt";

/// The application, and what it lays out.
struct Walk {
    app: ViewTest<Workbench>,
    turned: Turned,
    /// The project's folder, there only where one is open.
    project: PathBuf,
    _folders: [Profile; 2],
}

impl Walk {
    /// Without a project.
    fn start(cx: &TestAppContext) -> Self {
        let (cx, turned) = Turned::listen(cx);
        let folders = [Profile::create(), Profile::create()];
        Self::with(cx, turned, folders, None)
    }

    /// GeppIO Code with a project of such names.
    fn open(cx: &TestAppContext) -> Self {
        let (cx, turned) = Turned::listen(cx);
        let folders = [Profile::create(), Profile::create()];
        let project = folders[1].0.join(PROJECT);
        let write = |name: &str, text: &str| {
            std::fs::write(project.join(name), text).expect("a file of the test project");
        };
        for folder in [FOLDER, ".geppio"] {
            std::fs::create_dir_all(project.join(folder)).expect("a folder of the test project");
        }
        write(PHOTO, "a needle \u{202e}here\n");
        write(&format!("{FOLDER}/inner.txt"), "another needle\n");
        write(".geppio/tools.json", REPORT);
        let mut walk = Self::with(cx, turned, folders, Some(project));
        walk.app.click("app-geppio-code");
        walk.app.click("explorer-pick");
        walk
    }

    fn with(
        mut cx: TestAppContext,
        turned: Turned,
        folders: [Profile; 2],
        project: Option<PathBuf>,
    ) -> Self {
        let options = Options {
            profile: Some(super::real_profile(&folders[0].0)),
            project: project.clone(),
            ..options()
        };
        let mut app = super::open_with(&mut cx, options);
        app.activate();
        Self {
            app,
            turned,
            project: project.unwrap_or_default(),
            _folders: folders,
        }
    }

    /// Nothing that `place` shows turns its text, neither drawn nor read.
    #[track_caller]
    fn keeps_its_order(&mut self, place: &str) {
        self.app.settle();
        let mut drawn = self.turned.take();
        drawn.retain(|text| text.contains(reorders));
        assert!(drawn.is_empty(), "{place} draws {drawn:?}");
        for shown in self.app.elements() {
            for read in [&shown.name, &shown.description].into_iter().flatten() {
                assert!(
                    !read.contains(reorders),
                    "{place}: {} is {read:?}",
                    shown.id
                );
            }
        }
    }

    /// The tooltip of `id` is `text`, which nothing else on the screen is.
    #[track_caller]
    fn has_the_tooltip(&mut self, id: &str, text: &str) {
        self.app.settle();
        self.turned.take();
        self.app.hover(id);
        self.app.advance(Duration::from_millis(600));
        let drawn = self.turned.take();
        assert!(drawn.contains(text), "the tooltip of {id}: {drawn:?}");
        let raw = drawn.iter().any(|text| text.contains(reorders));
        assert!(!raw, "the tooltip of {id}: {drawn:?}");
    }

    /// The name of `id`.
    #[track_caller]
    fn name(&mut self, id: &str) -> String {
        let name = element(&mut self.app, id).name;
        name.unwrap_or_else(|| panic!("{id} has a name"))
            .to_string()
    }
}

/// A report that a project brings, with such a character in each of its texts.
const REPORT: &str = r#"{ "kind": "geppio-project-reports", "version": 1, "reports": [{
    "id": "quality", "title": "Qua\u202elity", "blocks": [
        { "type": "text", "text": "Of the \u202elast run." },
        { "type": "list", "items": ["Bu\u202eild"] },
        { "type": "table", "columns": ["Ch\u202eeck"], "rows": [["Te\u202ests"]] }
    ] }] }"#;

#[gpui::test]
fn what_is_laid_out_is_listened_to(cx: &mut TestAppContext) {
    let (cx, turned) = Turned::listen(cx);
    let run = gpui::TextStyle::default().to_run(5);
    let text_system = gpui::WindowTextSystem::new(cx.text_system().clone());
    for text in ["a\u{202e}b", "a\u{fffd}b", "plain"] {
        text_system.layout_line(text, gpui::px(12.0), std::slice::from_ref(&run), None);
    }
    assert_eq!(
        turned.take().into_iter().collect::<Vec<_>>(),
        ["a\u{202e}b", "a\u{fffd}b"]
    );
    assert!(turned.take().is_empty());
}

#[gpui::test]
fn the_explorer_and_the_documents(cx: &mut TestAppContext) {
    let mut walk = Walk::open(cx);
    let (file, folder) = (row_of(&walk.app, PHOTO), row_of(&walk.app, FOLDER));
    assert_eq!(
        (walk.name(&file), walk.name(&folder)),
        (SHOWN.into(), MARKED.into())
    );
    let project = walk.name("project-chip");
    assert!(project.contains(PROJECT_SHOWN), "{project:?}");
    walk.keeps_its_order("the Explorer");
    walk.app.click(&folder);
    walk.app.click(&file);
    walk.app.press("enter");
    // The file itself was opened, by its true name.
    let open = walk
        .app
        .read(|wb, _| wb.documents.current().map(|d| d.name.clone()));
    assert_eq!(open.as_deref(), Some(PHOTO));
    assert_eq!(walk.name("document-tab-1"), SHOWN);
    walk.keeps_its_order("an open document");
    // What its tooltips say: where the chosen item is, where the document is, and its state.
    let tips = walk.app.read(|wb, _| {
        let (explorer, tr) = (&wb.explorer, crate::i18n::current());
        let place = explorer.tree.place(explorer.session(), tr);
        [place, wb.document_title_tip(), Some(wb.document_status().1)]
    });
    for tip in tips {
        let tip = tip.expect("a tooltip");
        assert!(tip.starts_with(SHOWN), "{tip:?}");
    }
    // Its name in a field, which writes the true one with what was typed after it.
    walk.app.click(&file);
    walk.app.press("f2");
    assert!(walk.app.exists("explorer-form-name"));
    walk.keeps_its_order("the name in a field");
    walk.app.press("end");
    walk.app.type_text("x");
    walk.app.press("enter");
    walk.app.advance(Duration::from_secs(1));
    let renamed = format!("{PHOTO}x");
    assert!(walk.project.join(&renamed).is_file());
    assert!(!walk.project.join(PHOTO).exists());
    let file = row_of(&walk.app, &renamed);
    assert_eq!(walk.name(&file), format!("{SHOWN}x"));
    walk.keeps_its_order("the new name");
}

/// The system shows these itself: they are read before it is asked to.
#[gpui::test]
fn the_questions_of_the_system(_cx: &mut TestAppContext) {
    let path = format!("C:/{PROJECT}/{PHOTO}");
    for question in [unsaved(PHOTO, Some(&path)), overwrite(&path)] {
        let [message, detail] = said(&question, crate::i18n::current());
        assert!(detail.contains(SHOWN) && detail.contains(PROJECT_SHOWN));
        assert!(!message.contains(reorders) && !detail.contains(reorders));
    }
}

#[gpui::test]
fn quick_open_and_the_search(cx: &mut TestAppContext) {
    let mut walk = Walk::open(cx);
    walk.app.click("code-quick-open");
    walk.app.type_text("gpj");
    walk.app.advance(Duration::from_secs(1));
    assert_eq!(walk.name("quick-open-row-0"), SHOWN);
    walk.keeps_its_order("Quick Open");
    walk.app.press("escape");
    walk.app.click("code-activity-search");
    walk.app.click("code-search-query");
    walk.app.type_text("needle");
    walk.app.press("enter");
    walk.app.advance(Duration::from_secs(1));
    let found: Vec<String> = (0..2)
        .map(|i| walk.name(&format!("code-search-result-{i}")))
        .collect();
    assert!(found.iter().any(|name| name.contains(SHOWN)), "{found:?}");
    assert!(found.iter().any(|name| name.contains(MARKED)), "{found:?}");
    walk.keeps_its_order("the search's results");
    walk.app.click("code-search-replace");
    walk.app.click("code-search-replacement");
    walk.app.type_text("pin\u{202e}s");
    walk.app.click("code-search-replace-all");
    walk.app.click("code-search-replace-preview");
    walk.app.advance(Duration::from_secs(1));
    assert!(walk.app.exists("code-search-replace-confirm"));
    walk.keeps_its_order("the replacement's preview");
    // What is written is the text that was typed.
    walk.app.click("code-search-replace-confirm");
    walk.app.advance(Duration::from_secs(1));
    walk.keeps_its_order("the replacement's outcome");
    let text = std::fs::read_to_string(walk.project.join(PHOTO)).expect("the file");
    assert_eq!(text, "a pin\u{202e}s \u{202e}here\n");
}

#[gpui::test]
fn git(cx: &mut TestAppContext) {
    let mut walk = Walk::open(cx);
    let git = Script::install(&mut walk.app);
    let mut status = snapshot(&[(1, PHOTO, ' ', 'M'), (2, INSIDE, 'M', ' ')]);
    status.name = "pro\u{202e}ject".into();
    status.branch = "ma\u{202e}in".into();
    git.says(status);
    refresh(&mut walk.app);
    // A file that was saved is asked about by its true name.
    let file = row_of(&walk.app, PHOTO);
    walk.app.click(&file);
    walk.app.press("enter");
    walk.app.click("editor-left-1");
    walk.app.type_text("x");
    git.says_the_same();
    walk.app.press("ctrl-s");
    assert_eq!(git.asked(), [Request::Status, alone(&[PHOTO])]);
    open_git_window(&mut walk.app);
    assert_eq!(walk.name("git-window-file-working-1"), SHOWN);
    walk.keeps_its_order("Git's changes");
    // A file is staged by its number in the list.
    git.then(Ok(Reply::Mutated));
    git.says_the_same();
    walk.app.click("git-window-action-working-1");
    assert!(git.asked().contains(&Request::Stage(1)));
    walk.has_the_tooltip("git-window-file-index-2", INSIDE_SHOWN);
    let commit = |id| Summary {
        id,
        hash: "0123456789ab".into(),
        author: "An \u{202e}author".into(),
        date: "2026-12-25T00:00:00.000Z".into(),
        subject: "A \u{202e}subject".into(),
    };
    // The script answers for the changes alone: what Git says of the history is put in its place.
    walk.app.click("git-window-history");
    walk.app.update(|wb, _, cx| {
        wb.git.history_error = None;
        wb.git.history = Some(Page {
            snapshot: 1,
            commits: vec![commit(1), commit(2)],
            cursor: None,
            detached: false,
            unborn: false,
            limited: false,
        });
        cx.notify();
    });
    assert_eq!(
        walk.name("git-window-commit-1"),
        "0123456789ab A \u{fffd}subject"
    );
    walk.keeps_its_order("Git's history");
    let Summary {
        hash,
        author,
        date,
        subject,
        ..
    } = commit(1);
    let detail = Detail {
        id: 1,
        hash,
        author,
        date,
        subject,
        message: "A \u{202e}subject\n\nAnd its \u{2067}text\n".into(),
        parents: Vec::new(),
        files: vec![File {
            id: 7,
            name: INSIDE.into(),
            status: 'A',
        }],
    };
    walk.app.update(|wb, _, cx| {
        wb.git.commit = Some(detail);
        cx.notify();
    });
    assert_eq!(walk.name("git-window-history-file-7"), INSIDE_SHOWN);
    walk.keeps_its_order("a commit");
    walk.has_the_tooltip("git-window-history-file-7", INSIDE_SHOWN);
    walk.app.click("git-window-changes");
    git.then(Ok(Reply::Comparison(GitComparison {
        name: PHOTO.into(),
        original: "one\n".into(),
        modified: "tw\u{202e}o\n".into(),
        basis: WORKING_BASIS,
    })));
    walk.app.click("git-window-file-working-1");
    assert!(walk.app.read(|wb, _| wb.git.comparison.is_some()));
    walk.keeps_its_order("a comparison");
}

#[gpui::test]
fn a_report(cx: &mut TestAppContext) {
    let mut walk = Walk::open(cx);
    walk.app
        .update(|wb, _, cx| wb.floating_open(Kind::Tools, None, cx));
    walk.app.advance(Duration::from_secs(1));
    assert_eq!(walk.name("tools-article"), "Qua\u{fffd}lity");
    walk.keeps_its_order("a report");
}

#[gpui::test]
fn the_project_s_name_and_a_notification(cx: &mut TestAppContext) {
    let mut walk = Walk::start(cx);
    walk.app.update(|wb, _, cx| {
        wb.prefs.project_name = PROJECT.into();
        let text = Text::with(Msg::CommonDeleteConfirmTitle, [PHOTO]);
        let item = Notification::own("test", Level::Info, Msg::CommonNotes, text, 0.0);
        let list = &mut wb.panels.notifications;
        list.post(item.detailed("What \u{202e}failed"));
        // A plugin's name and words are its own, as they are written.
        let (name, words) = ("Ag\u{202e}enda", "Can\u{202e}not");
        let theirs = Notification::of_plugin("p", name, "test", Level::Info, words, 0.0);
        list.post(theirs);
        cx.notify();
    });
    let name = walk.name("project-chip");
    assert!(name.contains(PROJECT_SHOWN), "{name:?}");
    walk.keeps_its_order("the project's name");
    walk.app.click("project-chip");
    walk.keeps_its_order("the project's menu");
    walk.app.click("project-info");
    walk.keeps_its_order("what the project is");
    walk.app.press("escape");
    walk.app.click("project-chip");
    walk.app.click("project-rename");
    assert!(walk.app.exists("rename-name"));
    walk.keeps_its_order("the project's name in its field");
    walk.app.press("escape");
    walk.app.click("bell");
    walk.app.settle();
    let drawn = walk.turned.take();
    let plugin = "Ag\u{fffd}enda";
    for text in ["What \u{fffd}failed", plugin, "Can\u{fffd}not"] {
        assert!(drawn.contains(text), "{text:?}: {drawn:?}");
    }
    assert!(!drawn.iter().any(|text| text.contains(reorders)));
    walk.keeps_its_order("the notifications");
    for id in ["notification-2", "notification-dismiss-2"] {
        let name = walk.name(id);
        assert!(name.contains(plugin), "{id}: {name:?}");
    }
}

/// A library shows the mark, and what is looked for in it is the true name.
#[gpui::test]
fn the_names_of_a_layout_and_of_a_bar(cx: &mut TestAppContext) {
    let mut walk = Walk::start(cx);
    walk.app.click("edit-layout");
    let layout = Composition {
        id: "composition:test".into(),
        name: "Eve\u{202e}ning".into(),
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
    let bar = |id: &str, name: &str| UserBar {
        id: id.into(),
        name: name.into(),
        user_named: true,
        icon: "widgets".into(),
        archived: false,
        members: Vec::new(),
        positions: Default::default(),
    };
    // By the true names the second comes first; by what is shown it would come last.
    let bars = [
        bar("bar:other", "Too\u{2192}ls"),
        bar("bar:test", "Too\u{202e}ls"),
    ];
    walk.app.update(|wb, _, cx| {
        let store = &mut wb.store.waited();
        for bar in &bars {
            let saved = wb.session.save_bar(bar, &wb.ports.surfaces, store);
            saved.expect("the bar in the draft");
        }
        let mut next = wb.session.draft().clone();
        next.organization.compositions = vec![layout];
        let saved = wb.session.commit_organization(next, store);
        saved.expect("the layout in the draft");
        cx.notify();
    });
    walk.app.click("catalog-tab-compositions");
    walk.app.click("layout-menu-tab-saved");
    let tile = "composition-tile-composition-test";
    let name = walk.name(tile);
    assert!(name.contains("Eve\u{fffd}ning"), "{name:?}");
    walk.keeps_its_order("the layouts");
    for (query, found) in [("e\u{202e}n", true), ("e\u{fffd}n", false)] {
        walk.app.update(|wb, _, cx| {
            let search = wb.compositions.search.clone();
            search.update(cx, |field, cx| field.set_text(query, cx));
            cx.notify();
        });
        assert_eq!(walk.app.exists(tile), found, "{query:?}");
    }
    walk.app.click("saved-bars");
    let card = "bar-card-more-bar-test";
    let name = walk.name(card);
    assert!(name.contains("Too\u{fffd}ls"), "{name:?}");
    walk.keeps_its_order("the bars");
    walk.app.update(|wb, _, cx| {
        wb.bars.library_sort = "name".into();
        cx.notify();
    });
    let place = |walk: &mut Walk, id| {
        let at = walk.app.bounds(id).origin;
        (at.y, at.x)
    };
    assert!(place(&mut walk, card) < place(&mut walk, "bar-card-more-bar-other"));
    for (query, found) in [("o\u{202e}l", true), ("o\u{fffd}l", false)] {
        walk.app.update(|wb, _, cx| {
            let search = wb.bars.library_search.clone();
            search.update(cx, |field, cx| field.set_text(query, cx));
            cx.notify();
        });
        assert_eq!(walk.app.exists(card), found, "{query:?}");
    }
    // The field of its form gets the true name, and shows the mark by itself.
    walk.app.update(|wb, _, cx| {
        wb.bars.library = false;
        wb.bars.context = Some(("bar:test".into(), Default::default()));
        cx.notify();
    });
    walk.app.click("bar-context-edit");
    let edited = walk
        .app
        .read(|wb, cx| wb.bars.name_field.read(cx).text().to_string());
    assert_eq!(edited, "Too\u{202e}ls");
    walk.keeps_its_order("a bar's form");
}
