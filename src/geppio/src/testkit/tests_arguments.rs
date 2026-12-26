//! A name in a text reorders nothing around it, as Windows itself lays the text out: where each
//! letter is drawn is read, with the fonts of the system. The texts are a plugin's and the
//! application's own.
use geppio_plugin_api::view::{Data, Lines, filled};
use geppui::testing::ViewTest;
use geppui::wrapped_text;
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, px};

use crate::i18n::{Locale, Msg, Text, Tr, joined, own_path};

struct Nothing;

impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// What a person sees of `line`, from the left to the right: the first Hebrew letters as `A`, `B`
/// and so on, and nothing for what takes no room.
fn seen(line: &str, window: &Window) -> String {
    let run = window.text_style().to_run(line.len());
    let system = window.text_system();
    let lines = system.shape_text(line.to_owned().into(), px(12.0), &[run], None, None);
    let layout = &lines.expect("a line")[0].unwrapped_layout;
    let glyphs = layout.runs.iter().flat_map(|run| run.glyphs.iter());
    let mut places: Vec<_> = glyphs
        .map(|glyph| (glyph.position.x, glyph.index))
        .collect();
    places.sort_by(|one, other| one.partial_cmp(other).expect("a place"));
    let letters = places
        .iter()
        .filter_map(|(_, at)| line[*at..].chars().next());
    letters
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{2068}' | '\u{2069}'))
        .map(|c| match c {
            '\u{5d0}'..='\u{5d9}' => char::from(b'A' + (c as u32 - 0x5d0) as u8),
            c => c,
        })
        .collect()
}

/// `text` with its capitals from `A` to `J` as the first Hebrew letters.
fn hebrew(text: &str) -> String {
    let letter = |c: char| match c {
        'A'..='J' => char::from_u32(0x5d0 + c as u32 - 'A' as u32).expect("a letter"),
        c => c,
    };
    text.chars().map(letter).collect()
}

#[gpui::test]
fn an_argument_reorders_nothing_around_it(cx: &mut TestAppContext) {
    let mut cx = TestAppContext::build_with_text_system(
        cx.dispatcher.clone(),
        cx.test_function_name(),
        gpui_platform::current_platform(false).text_system(),
    );
    let mut view = ViewTest::open(&mut cx, (600.0, 400.0), |_, _| Nothing);
    let fill = |text: &str, args: &[&str]| {
        let args: Vec<_> = args
            .iter()
            .map(|arg| Data::new(&hebrew(arg)).expect("data"))
            .collect();
        filled(&hebrew(text), &args, Lines::One)
    };
    for (text, args, expected) in [
        // The numbers and the sign after it, and before it.
        (
            "delete {0} 1 - 2 now",
            &["ABC DEF"][..],
            "delete FED CBA 1 - 2 now",
        ),
        ("{0}: 3", &["AB"], "BA: 3"),
        ("1 - 2 {0}", &["AB"], "1 - 2 BA"),
        ("{0} 3 - 4", &["AB 12"], "12 BA 3 - 4"),
        // Another one right after it, or after a sign.
        ("{0}{1} 3", &["AB", "CD"], "BADC 3"),
        ("{0} / {1}", &["AB", "CD"], "BA / DC"),
        ("{0}{1}", &["AB", "1 - 2"], "BA1 - 2"),
        // One that goes as the text does.
        ("delete {0} 1 - 2 now", &["a.txt"], "delete a.txt 1 - 2 now"),
        // A text that goes to the left goes on after an argument that does. After another one, what
        // follows is in its place as well.
        ("AB {0} 1 - 2 CD", &["EF"], "DC 2 - 1 FE BA"),
        ("AB {0} 1 - 2 CD", &["a.txt"], "BA a.txt 1 - 2 DC"),
        // What it brings itself is still seen.
        ("{0} 1 - 2", &["AB\u{200f}"], "BA\u{fffd} 1 - 2"),
    ] {
        let line = fill(text, args);
        assert_eq!(view.update(|_, window, _| seen(&line, window)), expected);
    }
    let tr = Tr(Locale::En);
    let tabs = |name: &str| tr.f(Msg::ProjectLastOther, &[&hebrew(name), "3"]);
    let nested = Text::new(Msg::CommonDeleteConfirmTitle).arg(hebrew("AB"));
    let nested = Text::new(Msg::CompositionsDependencyReason)
        .arg(nested)
        .arg("1 - 2");
    for (line, expected) in [
        (tabs("AB 12"), "Last project: 12 BA \u{b7} 3 tabs"),
        (tabs("a b"), "Last project: a b \u{b7} 3 tabs"),
        (tr.text(&nested), "Delete BA? \u{2014} 1 - 2"),
        (
            joined(&[&hebrew("AB"), &hebrew("CD")], " \u{2192} "),
            "BA \u{2192} DC",
        ),
        (
            joined(&[&hebrew("AB"), "2026-12-25"], " \u{b7} "),
            "BA \u{b7} 2026-12-25",
        ),
        // A file and its folder in Git's lists, and the parts of a path.
        (joined(&[&hebrew("AB"), "1"], "  "), "BA  1"),
        (joined(&["1", &hebrew("AB")], "  "), "1  BA"),
        (own_path(&hebrew("src/AB/1/b.txt")), "src/BA/1/b.txt"),
        (own_path(&hebrew("AB/CD/1")), "BA/DC/1"),
        (
            tr.f(Msg::DocumentsCloseTabNamed, &[&hebrew("AB/1 - 2/CD")]),
            "Close tab BA/1 - 2/DC",
        ),
    ] {
        assert_eq!(view.update(|_, window, _| seen(&line, window)), expected);
    }
    // Each line of a text goes its own way.
    let args = [Data::new(&hebrew("CD")).expect("data")];
    let text = filled(&hebrew("AB\ndelete {0} 1 - 2"), &args, Lines::Many);
    let line = text.split('\n').nth(1).expect("a second line");
    let line = view.update(|_, window, _| seen(line, window));
    assert_eq!(line, "delete DC 1 - 2");
    // The same on each line of one that is cut in the middle of the argument.
    let text = fill("delete {0} 1 - 2 now", &["ABC DEF GHI ABC DEF GHI"]);
    let lines = view.update(|_, window, _| {
        let lines = wrapped_text(text).lines(px(12.0), px(90.0), window);
        let lines = lines
            .iter()
            .map(|(line, _)| seen(line, window).trim().to_owned());
        lines.collect::<Vec<_>>()
    });
    assert!(lines.len() > 2, "{lines:?}");
    assert!(
        lines[0].starts_with("delete ") && lines[0].ends_with("CBA"),
        "{lines:?}"
    );
    assert!(
        lines
            .last()
            .is_some_and(|line| line.ends_with("IHG 1 - 2 now")),
        "{lines:?}"
    );
}
