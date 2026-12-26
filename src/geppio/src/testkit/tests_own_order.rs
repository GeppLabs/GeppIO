//! A text from outside keeps its own order wherever it is shown. A name, a line of a file or a
//! commit can hold a character that changes the order of the text and is not seen itself. In a
//! project full of them each screen shows the mark in its place: nothing that is laid out has one
//! ([`Turned`]), and no name, description or value that assistive technology reads.
//! What the application opens, searches and writes has the true name.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use geppio_app_core::notifications::{Level, Notification};
use geppio_app_core::questions::said;
use geppio_app_core::surfaces::PROJECT_REPORTS;
use geppio_core::document::dialogs::{overwrite, unsaved};
use geppio_core::git::GitComparison;
use geppio_core::git::history::{Detail, File, Page, Summary};
use geppio_core::git::status::WORKING_BASIS;
use geppio_core::layout::Region;
use geppio_core::workbench::model::{Composition, CompositionMode, UserBar};
use geppui::testing::ViewTest;
use gpui::{
    Bounds, Context, IntoElement, ParentElement, Render, ScrollDelta, ScrollEvent, Styled,
    TestAppContext, Window, point, px, size,
};

use super::Profile;
use super::tests_explorer::{element, options, row_of};
use super::tests_git::{Script, alone, open_git_window, refresh, snapshot};
use super::turned::{Turned, raw, turned};
use crate::git_fs::{Reply, Request};
use crate::i18n::{Msg, Text};
use crate::options::Options;
use crate::workbench::Workbench;

/// Would be read as `phototxt.jpg`.
const PHOTO: &str = "photo\u{202e}gpj.txt";
const SHOWN: &str = "photo\u{fffd}gpj.txt";
/// Each of the others that begin another order, what ends it, the letters that are not seen,
/// three that break a line or hide, one that nothing is to use any more, one that sets a note
/// between the lines, and a blank letter, which is one of them beside a right-to-left letter.
const FOLDER: &str = concat!(
    "\u{202a}a\u{202b}b\u{202c}c\u{202d}d\u{2066}e\u{2067}f\u{2068}g\u{2069}",
    "h\u{200e}i\u{200f}j\u{61c}k\u{70f}l\u{85}m\u{2028}n\u{9f}o\u{206e}p\u{3164}q\u{fffa}r"
);
const MARKED: &str = concat!(
    "\u{fffd}a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}e\u{fffd}f\u{fffd}g\u{fffd}",
    "h\u{fffd}i\u{fffd}j\u{fffd}k\u{fffd}l\u{fffd}m\u{fffd}n\u{fffd}o\u{fffd}p\u{fffd}q\u{fffd}r"
);

/// A file in two folders, whose names would trade places.
const SIGN: &str = "\u{5d0}/1/sign.txt";

/// The project's folder.
const PROJECT: &str = "pro\u{202e}ject";
const PROJECT_SHOWN: &str = "pro\u{fffd}ject";

/// A file of Git's lists, which show its name before its folder's. The mark of this one takes a
/// byte more than it does.
const INSIDE: &str = "a\u{61c}b/c.txt";
const INSIDE_SHOWN: &str = "a\u{fffd}b/c.txt";

/// A sentence of so many words, with a letter that is not seen at each end, and what is shown of
/// it. One of 60 takes more than one line in every place, and the last one has a word.
fn sentence(words: usize) -> [String; 2] {
    let words = "\u{5dc}\u{5d0} ".repeat(words);
    ["\u{200f}", "\u{fffd}"].map(|end| format!("{end}{}{end}", words.trim_end()))
}

/// The words in the name of a file: in the search and in Quick Open it takes more than one line.
const LONG: usize = 40;

/// `text` was cut before it was laid out: a line has its beginning and another one its end.
#[track_caller]
fn goes_on(drawn: &BTreeSet<String>, text: &str, place: &str) {
    let part = |line: &&String| (5..text.len()).contains(&line.len());
    let lines: Vec<&String> = drawn.iter().filter(part).collect();
    let first = lines.iter().any(|line| text.starts_with(*line));
    let last = lines.iter().any(|line| text.ends_with(*line));
    assert!(first && last, "{place}: {lines:?}");
}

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
        for folder in [FOLDER, ".geppio", "\u{5d0}/1"] {
            std::fs::create_dir_all(project.join(folder)).expect("a folder of the test project");
        }
        write(SIGN, "x\n");
        write(PHOTO, "a needle\u{61c} \u{202e}here 1\u{200f} - \u{85}2\n");
        let inner = format!("another needle\u{61c}{}\n", sentence(60)[0]);
        write(&format!("{FOLDER}/inner.txt"), &inner);
        write(&format!("{}.txt", sentence(LONG)[0]), "a needle\u{61c}\n");
        write(".geppio/tools.json", &REPORT.replace('@', &sentence(60)[0]));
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

    /// Nothing that `place` shows turns its text, neither drawn nor read. Gives what was drawn.
    #[track_caller]
    fn keeps_its_order(&mut self, place: &str) -> BTreeSet<String> {
        self.app.settle();
        let drawn = self.turned.take();
        let unmarked: Vec<_> = drawn.iter().filter(|text| turned(text)).collect();
        assert!(unmarked.is_empty(), "{place} draws {unmarked:?}");
        for shown in self.app.elements() {
            let read = [&shown.name, &shown.description, &shown.value];
            for read in read.into_iter().flatten() {
                assert!(!turned(read), "{place}: {} is {read:?}", shown.id);
            }
        }
        drawn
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
        let raw = drawn.iter().any(|text| turned(text));
        assert!(!raw, "the tooltip of {id}: {drawn:?}");
    }

    /// Turns the wheel over `area` until all of `id` is in view there, as a person does before a
    /// press.
    #[track_caller]
    fn scroll_to(&mut self, area: &str, id: &str) {
        let view = self.app.bounds(area);
        let seen = |at: Bounds<_>| at.top() >= view.top() && at.bottom() <= view.bottom();
        for _ in 0..40 {
            if seen(self.app.bounds(id)) {
                return;
            }
            self.app.cx().simulate_event(ScrollEvent {
                position: point(view.left() + px(4.0), view.center().y),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
                ..Default::default()
            });
            self.app.settle();
        }
        let at = self.app.bounds(id);
        assert!(seen(at), "{id} is at {at:?}, out of {view:?}");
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
        { "type": "text", "text": "Of the \u202elast\u000b run." },
        { "type": "text", "text": "@" },
        { "type": "list", "items": ["Bu\u202eild", "- @"] },
        { "type": "table", "columns": ["Ch\u202eeck"], "rows": [["Te\u202ests"], ["= @"]] }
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
    // The application's own letter is not to be a mark, and one from outside is.
    assert!(!super::turned::turned("\u{5d0}\u{200e}1") && super::turned::turned("a\u{200e}1"));
}

/// The words of a title that takes the three lines that it may.
const TITLE: usize = 25;

/// So many words as they are shown, with the number of their place at each end.
fn message(place: usize, words: usize) -> String {
    format!("{place}{}{place}", sentence(words)[1])
}

/// The components that show a message, or a question, of more than one line.
struct Messages;

impl Render for Messages {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = |place| message(place, 60);
        gpui::div()
            .size_full()
            .child(geppui::message_bar("bar", text(1)))
            .child(geppui::toast("toast", text(2), 20.0))
            .child(geppui::dialog("dialog", message(3, TITLE)))
            .child(geppui::pressable::tooltip_view(text(4), cx))
    }
}

#[gpui::test]
fn a_message_goes_on_in_its_own_order(cx: &mut TestAppContext) {
    let (mut cx, turned) = Turned::listen(cx);
    let mut view = ViewTest::open(&mut cx, (600.0, 800.0), |_, _| Messages);
    view.settle();
    let drawn = turned.take();
    for (at, words, place) in [
        (1, 60, "bar"),
        (2, 60, "toast"),
        (3, TITLE, "dialog"),
        (4, 60, "tooltip"),
    ] {
        goes_on(&drawn, &message(at, words), place);
    }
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
        assert!(!message.contains(raw) && !detail.contains(raw));
    }
    let [_, detail] = said(&overwrite("C:/\u{5d0}/1/b.txt"), crate::i18n::current());
    assert_eq!(detail, "C:/\u{5d0}\u{200e}/1/b.txt");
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
    walk.app.click("code-quick-open");
    walk.app.type_text("\u{5dc}\u{5d0}");
    walk.app.advance(Duration::from_secs(1));
    let drawn = walk.keeps_its_order("a long path in Quick Open");
    goes_on(
        &drawn,
        &format!("{}.txt\u{200e}", sentence(LONG)[1]),
        "a path",
    );
    walk.app.press("escape");
    walk.app.click("code-activity-search");
    walk.app.click("code-search-query");
    walk.app.type_text("needle\u{61c}");
    walk.app.press("enter");
    walk.app.advance(Duration::from_secs(1));
    let found: Vec<String> = (0..3)
        .map(|i| walk.name(&format!("code-search-result-{i}")))
        .collect();
    assert!(found.iter().any(|name| name.contains(SHOWN)), "{found:?}");
    assert!(found.iter().any(|name| name.contains(MARKED)), "{found:?}");
    let drawn = walk.keeps_its_order("the search's results");
    let line = format!("another needle\u{fffd}{}", sentence(60)[1]);
    goes_on(&drawn, &line, "what was found");
    goes_on(
        &drawn,
        &format!("{}.txt\u{200e}", sentence(LONG)[1]),
        "a file",
    );
    walk.app.click("code-search-replace");
    walk.app.click("code-search-replacement");
    walk.app.type_text("pin\u{61c}s");
    walk.app.click("code-search-replace-all");
    walk.app.click("code-search-replace-preview");
    walk.app.advance(Duration::from_secs(1));
    assert!(walk.app.exists("code-search-replace-confirm"));
    walk.keeps_its_order("the replacement's preview");
    // What is written is the text that was typed.
    walk.scroll_to("code-search-scroll", "code-search-replace-confirm");
    walk.app.click("code-search-replace-confirm");
    walk.app.advance(Duration::from_secs(1));
    walk.keeps_its_order("the replacement's outcome");
    let text = std::fs::read_to_string(walk.project.join(PHOTO)).expect("the file");
    let rest = "\u{202e}here 1\u{200f} - \u{85}2\n";
    let told = walk.app.read(|wb, _| wb.trace_search().to_string());
    assert_eq!(text, format!("a pin\u{61c}s {rest}"), "{told}");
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
    let [long, long_shown] = sentence(60);
    let commit = |id| Summary {
        id,
        hash: "0123456789ab".into(),
        author: match id {
            1 => "An \u{202e}author".into(),
            _ => format!("by {long}"),
        },
        date: "2026-12-25T00:00:00.000Z".into(),
        subject: match id {
            1 => "A \u{202e}subject".into(),
            _ => long.clone(),
        },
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
    let drawn = walk.keeps_its_order("Git's history");
    goes_on(&drawn, &format!("0123456789ab {long_shown}"), "a subject");
    let author = format!("by {long_shown}\u{200e} \u{b7} 2026-12-25T00:00:00.000Z");
    goes_on(&drawn, &author, "an author");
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
        message: format!("A \u{202e}subject\n\nAnd its \u{2067}text\u{c}!\n- {long}\n"),
        parents: Vec::new(),
        files: [(7, INSIDE), (8, "\u{5d0}/1")]
            .map(|(id, name)| File {
                id,
                name: name.into(),
                status: 'A',
            })
            .into(),
    };
    walk.app.update(|wb, _, cx| {
        wb.git.commit = Some(detail);
        cx.notify();
    });
    assert_eq!(walk.name("git-window-history-file-7"), INSIDE_SHOWN);
    assert_eq!(walk.name("git-window-history-file-8"), "\u{5d0}\u{200e}/1");
    let drawn = walk.keeps_its_order("a commit");
    goes_on(&drawn, &format!("- {long_shown}"), "a commit's message");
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
    a_long_path_is_told(&mut walk);
}

/// The dialog of a comparison, when its file has a path of some 400 characters: in the lowest
/// window that the application has, all of it is there but the end of its title, which has a sign,
/// and the tooltip and assistive technology have the whole of it.
fn a_long_path_is_told(walk: &mut Walk) {
    let window = size(px(1000.0), px(720.0));
    walk.app.cx().simulate_resize(window);
    let (letters, words) = (
        "a\u{202e}folder/".repeat(45),
        "a \u{202e}folder/".repeat(40),
    );
    for path in [letters, words, sentence(8)[0].repeat(20)] {
        let title = walk.app.update(|wb, _, cx| {
            let shown = wb.git.comparison.as_mut().expect("a comparison");
            shown.comparison.name = path.clone();
            cx.notify();
            crate::i18n::tr(cx).f(Msg::GitComparisonTitle, &[&path])
        });
        let drawn = walk.keeps_its_order("a long path");
        let mut cut = drawn
            .iter()
            .filter_map(|line| line.strip_suffix('\u{2026}'));
        assert!(cut.any(|start| title.contains(start)), "{drawn:?}");
        for id in ["git-comparison", "git-comparison-close", "git-diff"] {
            let place = walk.app.bounds(id);
            let inside = place.is_contained_within(&Bounds::new(point(px(0.0), px(0.0)), window));
            assert!(inside, "{id}: {place:?}");
        }
        assert_eq!(walk.name("git-comparison"), title);
        walk.has_the_tooltip("git-comparison-title", &title);
        walk.app.hover("git-diff");
    }
}

#[gpui::test]
fn a_report(cx: &mut TestAppContext) {
    let mut walk = Walk::open(cx);
    walk.app
        .update(|wb, _, cx| wb.floating_open(&PROJECT_REPORTS, None, cx));
    walk.app.advance(Duration::from_secs(1));
    assert_eq!(walk.name("tools-article"), "Qua\u{fffd}lity");
    let drawn = walk.keeps_its_order("a report");
    for start in ["", "- ", "= "] {
        let text = format!("{start}{}", sentence(60)[1]);
        goes_on(&drawn, &text, "a report");
    }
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
        let [name, words, more] = ["1 ", "2 ", "3 "].map(|at| format!("{at}{}", sentence(60)[0]));
        let long = Notification::of_plugin("q", &name, "test", Level::Info, words, 0.0);
        list.post(long.detailed(more));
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
    walk.app.update(|wb, _, cx| {
        wb.prefs.project_name = sentence(60)[0].clone();
        cx.notify();
    });
    walk.app.click("project-chip");
    walk.app.click("project-info");
    let drawn = walk.keeps_its_order("a long name of the project");
    goes_on(&drawn, &sentence(60)[1], "what the project is");
    walk.app.press("escape");
    walk.app.click("bell");
    walk.app.settle();
    let drawn = walk.turned.take();
    let plugin = "Ag\u{fffd}enda";
    for text in ["What \u{fffd}failed", plugin, "Can\u{fffd}not"] {
        assert!(drawn.contains(text), "{text:?}: {drawn:?}");
    }
    assert!(!drawn.iter().any(|text| text.contains(raw)));
    for start in ["1 ", "2 ", "3 "] {
        let text = format!("{start}{}", sentence(60)[1]);
        goes_on(&drawn, &text, "a notification");
    }
    walk.keeps_its_order("the notifications");
    for id in ["notification-2", "notification-dismiss-2"] {
        let name = walk.name(id);
        assert!(name.contains(plugin), "{id}: {name:?}");
    }
}

/// Such a name in a message has a letter after it that keeps the rest in its place: the
/// application's own one, which is no mark. The same letter in what comes from outside is one.
#[gpui::test]
fn a_message_with_a_right_to_left_name(cx: &mut TestAppContext) {
    const NAME: &str = "\u{5d0}\u{200e}\u{5d1}\u{200e}";
    const SHOWN: &str = "\u{5d0}\u{fffd}\u{5d1}\u{fffd}";
    let mut walk = Walk::start(cx);
    walk.app.update(|wb, _, cx| {
        let text = Text::with(Msg::CommonDeleteConfirmTitle, [NAME]);
        let item = Notification::own("test", Level::Info, Msg::CommonNotes, text, 0.0);
        let list = &mut wb.panels.notifications;
        list.post(item.detailed(format!("{NAME} 1")));
        let store = &mut wb.store.waited();
        for (id, name) in [("bar:test", NAME), ("bar:other", "Tools\u{200e}")] {
            let bar = UserBar {
                id: id.into(),
                name: name.into(),
                user_named: true,
                icon: "widgets".into(),
                archived: false,
                members: Vec::new(),
                positions: Default::default(),
            };
            let saved = wb.session.save_bar(&bar, &wb.ports.surfaces, store);
            saved.expect("the bar in the draft");
        }
        cx.notify();
    });
    walk.app.click("bell");
    walk.app.settle();
    let drawn = walk.turned.take();
    for text in [format!("Excluir {SHOWN}\u{200e}?"), format!("{SHOWN} 1")] {
        assert!(drawn.contains(&text), "{text:?}: {drawn:?}");
    }
    walk.app.press("escape");
    walk.app.click("edit-layout");
    walk.app.click("catalog-tab-compositions");
    walk.app.click("saved-bars");
    let name = walk.name("bar-card-more-bar-test");
    assert!(name.contains(&format!("{SHOWN}\u{200e}")), "{name:?}");
    let name = walk.name("bar-card-more-bar-other");
    assert!(name.ends_with("Tools\u{fffd}"), "{name:?}");
    walk.keeps_its_order("the bars");
}

/// A path has its parts in their order wherever it is shown or told.
#[gpui::test]
fn a_path_with_a_right_to_left_folder(cx: &mut TestAppContext) {
    const SHOWN: &str = "\u{5d0}\u{200e}/1/sign.txt";
    let mut walk = Walk::open(cx);
    let folder = row_of(&walk.app, "\u{5d0}");
    walk.app.click(&folder);
    let place = walk.app.read(|wb, _| {
        let (explorer, tr) = (&wb.explorer, crate::i18n::current());
        explorer.tree.place(explorer.session(), tr)
    });
    assert_eq!(place.as_deref(), Some("\u{5d0}\u{200e}"));
    walk.app.click("code-quick-open");
    walk.app.type_text("sign");
    walk.app.advance(Duration::from_secs(1));
    assert_eq!(walk.name("quick-open-row-0"), SHOWN);
    walk.app.press("enter");
    walk.app.advance(Duration::from_secs(1));
    walk.has_the_tooltip("document-tab-1", SHOWN);
    let git = Script::install(&mut walk.app);
    let mut status = snapshot(&[(1, SIGN, ' ', 'M'), (2, "\u{5d0}/2", ' ', 'M')]);
    status.branch = "\u{5d0}/1".into();
    let branch = crate::git_text::status_branch(crate::i18n::current(), &status);
    assert_eq!(branch, "\u{5d0}\u{200e}/1");
    git.says(status);
    refresh(&mut walk.app);
    walk.app.settle();
    walk.turned.take();
    open_git_window(&mut walk.app);
    let drawn = walk.keeps_its_order("Git's changes");
    let label = "sign.txt  \u{5d0}\u{200e}/1";
    assert!(drawn.contains(label), "{drawn:?}");
    // Of another file than the tab, whose tooltip is laid out already.
    let (row, shown) = ("git-window-file-working-2", "\u{5d0}\u{200e}/2");
    assert_eq!(walk.name(row), shown);
    walk.has_the_tooltip(row, shown);
}

/// The name a file had, in the tooltip of its row in the Explorer and in Git's list.
#[gpui::test]
fn a_file_that_had_a_right_to_left_name(cx: &mut TestAppContext) {
    const BEFORE: &str = "\u{5d0}\u{200e}";
    let mut walk = Walk::open(cx);
    let git = Script::install(&mut walk.app);
    let mut status = snapshot(&[(1, PHOTO, 'R', ' ')]);
    status.changes[0].previous = Some(BEFORE.into());
    git.says(status);
    refresh(&mut walk.app);
    let before = "\u{5d0}\u{fffd}\u{200e}";
    let description = Text::new(Msg::GitDecorationRenamed)
        .arg(Msg::GitStatusRenamed)
        .arg(Msg::GitDecorationUnchanged)
        .arg(BEFORE);
    let description = crate::i18n::text(&description);
    assert!(description.contains(before), "{description:?}");
    let row = row_of(&walk.app, PHOTO);
    let title = format!("{SHOWN} \u{2014} {description}\u{200e}");
    walk.has_the_tooltip(&row, &title);
    open_git_window(&mut walk.app);
    let title = format!("{before} \u{2192} {SHOWN}");
    walk.has_the_tooltip("git-window-file-index-1", &title);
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
