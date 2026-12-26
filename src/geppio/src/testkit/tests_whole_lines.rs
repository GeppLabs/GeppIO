//! No end of a text is lost past the edge of its place. Git's comparison scrolls to the end of
//! each line that it shows, whatever its letters take. A text of two fonts goes on to the next line
//! where the letters, as they are drawn, have no more room.
use geppio_core::git::GitComparison;
use geppio_core::git::diff::side_by_side;
use geppio_core::git::status::WORKING_BASIS;
use gpui::{Pixels, ScrollDelta, ScrollEvent, TestAppContext, point, px};

use crate::git_view::Shown;

/// How much of a line the narrower side of the comparison shows, CSS px.
const SIDE: f32 = 446.0;

/// In the tests a letter of the comparison takes 8.4 px and one of a box's number 6, with 6 more
/// for the box itself. The columns of these lines take less than that.
#[gpui::test]
fn the_end_of_a_line_of_the_comparison_can_be_reached(cx: &mut TestAppContext) {
    let mut app = super::open(cx);
    let boxes = format!("x = 1 //{} ; evil()", "\u{1}".repeat(200));
    let wide = format!("/* {} */ evil();", "\u{4e2d}".repeat(200));
    for (line, width) in [
        (boxes, 17.0 * 8.4 + 200.0 * (6.0 * 6.0 + 6.0)),
        (wide, 214.0 * 8.4),
    ] {
        let modified = format!("one\n{line}\n");
        app.update(|wb, _, cx| {
            let diff = side_by_side("one\n", &modified, None);
            let comparison = GitComparison {
                name: "a.txt".into(),
                original: "one\n".into(),
                modified: modified.clone(),
                basis: WORKING_BASIS,
            };
            wb.git.comparison = Some(Shown::new(comparison, diff));
            wb.git.diff_left = 0.0;
            cx.notify();
        });
        app.settle();
        let position = app.bounds("git-diff").center();
        app.cx().simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(-1e6), px(0.0))),
            ..Default::default()
        });
        app.settle();
        let left = app.read(|wb, _| wb.git.diff_left);
        // It ends there: no more than a few columns are empty.
        let end = left + SIDE - width;
        assert!((0.0..50.0).contains(&end), "{line:.20}: {left}, {width}");
    }
}

/// With the fonts of the system: those that a commit's row and the preview of a replacement have,
/// and Arabic letters, whose forms are wider or narrower where a word ends.
#[cfg(windows)]
#[gpui::test]
fn no_line_of_two_fonts_is_wider_than_its_place(cx: &mut TestAppContext) {
    use geppui::testing::ViewTest;
    use geppui::wrapped_text;
    use gpui::{Context, IntoElement, Render, TextRun, Window, div};

    const PLACE: f32 = 220.0;

    struct Nothing;
    impl Render for Nothing {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    let mut cx = TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        cx.test_function_name(),
        gpui_platform::current_platform(false).text_system(),
    );
    let mut view = ViewTest::open(&mut cx, (600.0, 400.0), |_, _| Nothing);
    // The lines of a text of which the first `at` bytes are in the first font.
    let mut lines = |text: &str, at: usize, fonts: [&'static str; 2]| {
        let run = |len: usize, font: &'static str| TextRun {
            len,
            font: gpui::font(font),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = [run(at, fonts[0]), run(text.len() - at, fonts[1])];
        let runs = runs.into_iter().filter(|run| run.len > 0).collect();
        let text = wrapped_text(text.to_owned()).runs(runs);
        view.update(|_, window, _| text.lines(px(12.0), px(PLACE), window))
    };
    let (ui, code) = ("Segoe UI", "Consolas");
    let hebrew = "\u{5dc}\u{5d0} \u{5dc}\u{5de}\u{5d7}\u{5d5}\u{5e7} ".repeat(12);
    let arabic = "\u{627}\u{644}\u{62d}\u{645}\u{62f} \u{639}\u{639}\u{639} ".repeat(20);
    for (text, at, fonts) in [
        (format!("Replace \u{5d0}{}", "i".repeat(80)), 8, [ui, code]),
        (format!("0123456789ab {hebrew}"), 12, [code, ui]),
        (
            format!("0123456789ab \u{5d0} {}", "WWMM ".repeat(20)),
            12,
            [code, ui],
        ),
        (arabic.clone(), 0, [ui, ui]),
        (arabic.replace(' ', ""), 0, [ui, code]),
    ] {
        let lines = lines(&text, at, fonts);
        let words: String = lines.iter().map(|(line, _)| line.as_ref()).collect();
        assert_eq!(words, text);
        assert!(lines.len() > 1);
        let room = |width: Pixels| width <= px(PLACE + 0.5);
        assert!(lines.iter().all(|(_, width)| room(*width)), "{lines:?}");
    }
    // One sign that has no room takes none from the words around it.
    let sign = "\u{1f600}\u{200d}".repeat(34);
    let around = lines(&hebrew, 0, [ui, ui]).len();
    let all = lines(&format!("{hebrew}{sign} {hebrew}"), 0, [ui, ui]);
    assert!(
        all.iter().any(|(line, _)| line.trim_end() == sign),
        "{all:?}"
    );
    assert!(all.len() <= 2 * around + 2, "{all:?}");
}
