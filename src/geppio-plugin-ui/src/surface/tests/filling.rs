//! A view that is more than one frame: in how many it is there, that it ends, and that each text is
//! drawn once for it. What comes meanwhile is in [`super::next`].

use geppio_plugin_api::protocol::SourceValue;
use geppui::testing::{ViewTest, counted};
use gpui::{Role, TestAppContext};

use super::in_view::signs;
use super::places::rect;
use super::{Host, fill, give, listed, name, next_frame, open, resize, show, told};
use crate::draw::cost;
use crate::draw::fill::{DRAW_COST, NEW_COST, TAKE_COST, VIEW_COST};
use crate::testkit::{a_text, button, column, list, prepared, row, scroll, set, tabs, text};
use crate::values::Values;
use crate::words::{AGAIN_COST, LINE_COST, SIGN_COST};

/// The scripts that the tables go by: letters, some from the right and some that change with those
/// beside them.
pub(super) const LATIN: char = 'a';
pub(super) const HEBREW: char = '\u{5d0}';
pub(super) const HINDI: char = '\u{915}';

/// The text number `n`, of so many letters from `first` on.
pub(super) fn said(n: usize, first: char, letters: usize) -> String {
    let number = format!("{n:04}");
    let of = |at: usize| {
        let nth = u32::try_from((n * 7 + at) % 20).unwrap_or(0);
        char::from_u32(u32::from(first) + nth).unwrap_or(first)
    };
    number.chars().chain((4..letters).map(of)).collect()
}

/// So many rows of `across` texts each, or just as many texts one below the other.
pub(super) fn page(rows: usize, across: usize, first: char, letters: usize) -> String {
    let cell = |n: usize| text(&format!("t{n}"), &said(n, first, letters), "");
    let of = |line: usize| {
        if across == 1 {
            return cell(line);
        }
        let cells: Vec<String> = (0..across).map(|at| cell(across * line + at)).collect();
        row("", &cells.iter().map(String::as_str).collect::<Vec<_>>())
    };
    listed(&(0..rows).map(of).collect::<Vec<_>>())
}

/// So many texts of signs, no two of which are the same one, that go on in other lines.
pub(super) fn of_signs(count: usize, signs: usize) -> String {
    listed(&of_these_signs(count, signs, |at| at))
}

/// The same, where the signs come again as often as in what people write: the one of the number `r`
/// about once for `r + 5` signs, of 2,500.
fn as_written(count: usize, signs: usize) -> Vec<String> {
    of_these_signs(count, signs, |at| {
        let share = (at as f64 * 0.618_034).fract();
        (5.0 * 501_f64.powf(share) - 5.0) as usize
    })
}

fn of_these_signs(count: usize, signs: usize, which: impl Fn(usize) -> usize) -> Vec<String> {
    let own = |n: usize| -> String {
        let all = (n * signs..(n + 1) * signs).map(&which);
        let all = all.map(|own| 0x4e00 + u32::try_from(own).unwrap_or(0));
        all.filter_map(char::from_u32).collect()
    };
    let one = |n: usize| text(&format!("t{n}"), &own(n), r#""wrap":true"#);
    (0..count).map(one).collect()
}

/// An area of so many lines that shows nothing yet.
pub(super) fn tall(cx: &mut TestAppContext, lines: usize) -> ViewTest<Host> {
    let mut host = open(cx, &text("before", "x", ""));
    resize(&mut host, 640.0, 18.0 * lines as f32);
    fill(&mut host);
    told(&mut host);
    host
}

/// The frames until all of what was just shown is there: none is over what a frame may cost, and
/// after them the area is at rest.
pub(super) fn frames(host: &mut ViewTest<Host>) -> usize {
    fill(host);
    host.assert_quiet();
    let frames = told(host);
    for own in &frames {
        let most = DRAW_COST.max(own.again + NEW_COST);
        assert!(own.new + own.again <= most, "{own:?}");
    }
    let last = frames.iter().rposition(|own| !own.empty.is_empty());
    last.map_or(1, |last| last + 2)
}

/// How long a view takes that was never drawn: a frame or two for most, and more in scripts whose
/// letters cost more.
#[gpui::test]
fn a_view_is_there_after_some_frames(cx: &mut TestAppContext) {
    let of_letters = [(43, 1), (43, 4), (203, 1), (57, 6)].map(|(rows, across)| {
        let found = [LATIN, HEBREW, HINDI].map(|first| {
            let mut host = tall(cx, rows);
            show(&mut host, &page(rows, across, first, 40));
            frames(&mut host)
        });
        (rows, across, found)
    });
    let expected = [
        (43, 1, [1, 1, 2]),
        (43, 4, [2, 4, 10]),
        (203, 1, [3, 9, 20]),
        (57, 6, [4, 13, 33]),
    ];
    assert_eq!(of_letters, expected);
    let of_signs = [(43, 40), (12, 300)].map(|(count, signs)| {
        let mut host = tall(cx, 43);
        show(&mut host, &listed(&as_written(count, signs)));
        frames(&mut host)
    });
    assert_eq!(of_signs, [23, 41]);
}

/// A text with more signs than a whole frame has is drawn in some of them, further each time, and all
/// of it in the end; what comes after it has its turn then.
#[gpui::test]
fn a_text_goes_on_from_frame_to_frame(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    let (own, after) = (of_signs(1, 300), text("after", "x", ""));
    show(&mut host, &column("", &[&own, &after]));
    let mut lengths = Vec::new();
    loop {
        let says = name(&mut host, "area-t0").unwrap_or_default();
        assert!(!says.ends_with('\u{2026}'), "more of it is to come");
        lengths.push(says.chars().count());
        if !next_frame(&mut host) {
            break;
        }
    }
    assert!(
        lengths.is_sorted() && lengths.first() < lengths.last(),
        "{lengths:?}"
    );
    assert_eq!(lengths.last(), Some(&300));
    assert!(host.exists("area-after"));
}

/// Until all of it is there a text has the place that it has in the end: as wide as there is room, in
/// other lines where it goes on in those, with what was there before beside and under it.
#[gpui::test]
fn a_text_that_goes_on_keeps_to_its_place(cx: &mut TestAppContext) {
    let view = |own: &str| {
        let beside = row("", &[own, &button("go", "")]);
        column("", &[&beside, &text("under", "x", "")])
    };
    let signs: String = (0x4e00..0x4e00 + 300).filter_map(char::from_u32).collect();
    for wrap in [false, true] {
        let more = format!(r#""wrap":{wrap}"#);
        let mut host = tall(cx, 43);
        show(&mut host, &view(&text("t", "x", &more)));
        fill(&mut host);
        show(&mut host, &view(&text("t", &signs, &more)));
        let mut places = Vec::new();
        loop {
            places.push(["area-t", "area-go", "area-under"].map(|id| rect(&mut host, id)));
            if !next_frame(&mut host) {
                break;
            }
        }
        assert!(places.len() > 4, "{}", places.len());
        let [own, go, under] = places[places.len() - 1];
        assert!(own.0 + own.2 <= go.0 && go.0 + go.2 <= 640.0);
        for now in &places {
            assert!(now[0].0 + now[0].2 <= now[1].0, "wrap: {wrap}, {now:?}");
            // How wide the whole of it is, is about known.
            assert!(
                (now[1].0 - go.0).abs() < 8.0,
                "wrap: {wrap}, {now:?}, {go:?}"
            );
            // How many lines there are to be is not known before they are laid out.
            assert!(wrap || now[2] == under);
        }
    }
}

/// A sign that was drawn is cheap from then on, wherever it comes again; in another size or weight it
/// is another sign.
#[gpui::test]
fn a_sign_is_paid_once_for_each_look(cx: &mut TestAppContext) {
    let spent = |host: &mut ViewTest<Host>, view: &str| -> usize {
        told(host);
        show(host, view);
        fill(host);
        told(host).iter().map(|own| own.new).sum()
    };
    let mut host = tall(cx, 4);
    let one = |key: &str, signs: &str, more: &str| text(key, signs, more);
    let first = spent(&mut host, &one("a", "\u{4e00}\u{4e01}", ""));
    let other = spent(&mut host, &one("b", "\u{4e01}\u{4e00}", ""));
    assert_eq!(first - other, 2 * (SIGN_COST - AGAIN_COST));
    let heading = spent(
        &mut host,
        &one("a", "\u{4e00}\u{4e01}", r#""variant":"heading""#),
    );
    assert_eq!(heading, first);
}

/// Whatever comes in above it, a text that was there is no new one; and once a view is there the
/// tree before it is gone.
#[gpui::test]
fn what_was_there_is_not_new_elsewhere(cx: &mut TestAppContext) {
    let view = |count: usize| {
        let texts: Vec<String> = (0..count).rev().map(|n| said(n, LATIN, 40)).collect();
        // Without keys, so that their ids are others.
        let texts: Vec<String> = texts
            .iter()
            .map(|own| format!(r#"{{"kind":"text","text":{{"data":"{own}"}}}}"#))
            .collect();
        listed(&texts)
    };
    let mut host = tall(cx, 43);
    show(&mut host, &view(30));
    fill(&mut host);
    told(&mut host);
    show(&mut host, &view(31));
    let [frame] = &told(&mut host)[..] else {
        panic!("it is one frame");
    };
    // The column is there, and so are 30 of the texts.
    let one = cost::TEXT + LINE_COST + 40;
    assert_eq!((frame.new, frame.empty.len()), (one, 0));
    assert!(frame.again < VIEW_COST);
}

/// Other values are taken for the price of the nodes of the tree, once: there is as much less for what
/// is new in that frame.
#[gpui::test]
fn taking_values_costs_by_the_nodes(cx: &mut TestAppContext) {
    let shown = 40;
    let bound = |n: usize| {
        let field = n % shown;
        format!(r#"{{"kind":"text","key":"t{n}","text":{{"bind":"status.v{field}"}}}}"#)
    };
    let all: Vec<String> = (0..2_000).map(bound).collect();
    let view = listed(&all);
    let nodes = prepared(&view).nodes().len();
    assert_eq!(nodes, 2_001);
    let letters = 1_000;
    let values = |moment: usize| {
        let own = |n: usize| {
            let text = format!("{n}.{moment} {}", "x".repeat(letters));
            (format!("v{n}"), text[..letters].to_owned())
        };
        let all: Vec<(String, String)> = (0..shown).map(own).collect();
        let all: Vec<(&str, Option<SourceValue>)> = all
            .iter()
            .map(|(key, own)| (key.as_str(), a_text(own)))
            .collect();
        set(&Values::default(), &all)
    };
    let mut host = tall(cx, shown);
    show(&mut host, &view);
    give(&mut host, &values(0));
    fill(&mut host);
    told(&mut host);
    give(&mut host, &values(1));
    fill(&mut host);
    let frames = told(&mut host);
    let one = cost::PART + cost::TEXT + LINE_COST + letters;
    // The last text that there is something for goes as far as that.
    assert_eq!(frames[0].new, DRAW_COST - TAKE_COST * nodes, "{frames:?}");
    // In the next one that is over: it has a whole draw for what is there and what is new.
    let next = frames[1].new + frames[1].again;
    assert!(next <= DRAW_COST && next + one > DRAW_COST, "{frames:?}");
}

/// Whatever scrolls and whatever it holds, all in view is there in the end, whole, and the area is at
/// rest: a bar that comes makes the place narrower, rows come after what they are beside, and one who
/// reads with assistive technology has what is past the edges after that.
#[gpui::test]
fn a_fill_ends_whatever_it_is_of(cx: &mut TestAppContext) {
    let signs_of = 40;
    let texts = as_written(60, signs_of);
    let all: Vec<&str> = texts.iter().map(String::as_str).collect();
    let one = |n: usize| text(&format!("only{n}"), &said(n, LATIN, signs_of), "");
    let keys: Vec<String> = (0..60).map(|n| format!("r{n}")).collect();
    let rows = keys.iter().zip(all.chunks(1));
    let rows: Vec<(&str, &str, &[&str])> = rows.map(|(key, own)| (key.as_str(), "", own)).collect();
    let views = [
        ("a bar that comes", listed(&texts)),
        (
            "a scroll",
            column("", &[&one(0), &scroll("s", &all), &one(1)]),
        ),
        ("a list", column("", &[&one(0), &list("rows", &rows, "")])),
        (
            "a tab",
            tabs("tabs", "one", &[("one", &all), ("two", &[])], ""),
        ),
    ];
    for (what, view) in &views {
        for reads in [false, true] {
            let mut host = tall(cx, 43);
            if reads {
                host.cx().simulate_accessibility_activation();
            }
            show(&mut host, view);
            assert!(frames(&mut host) > 1, "{what}");
            assert_eq!(signs(&mut host), 0, "{what}, read: {reads}");
            let all = host.elements().into_iter();
            let of_texts =
                all.filter(|own| own.id.contains("-t") && own.role == Some(Role::Paragraph));
            let long: Vec<usize> = of_texts
                .map(|own| own.name.map_or(0, |name| name.chars().count()))
                .collect();
            // The rows of a list are twice as high as a line. None of what is there is the
            // beginning of a text.
            assert!(long.len() >= 20, "{what}, read: {reads}, {}", long.len());
            assert!(
                long.iter().all(|own| *own == signs_of),
                "{what}, read: {reads}"
            );
            // What is there is known: another frame has nothing new.
            told(&mut host);
            host.update(|host, _, cx| host.surface.area.update(cx, |_, cx| cx.notify()));
            let once_more = told(&mut host);
            assert!(
                once_more.iter().all(|own| own.new == 0),
                "{what}, read: {reads}, {once_more:?}"
            );
        }
    }
}

/// A text past the edge that is more than a whole draw is not there for who reads on, and nobody asks
/// for it: the first frame that adds nothing is the last. Where nobody reads only that of the view adds
/// something.
#[gpui::test]
fn what_never_fits_past_the_edge_is_not_waited_for(cx: &mut TestAppContext) {
    let mut all: Vec<String> = (0..50)
        .map(|n| text(&format!("n{n}"), &said(n, LATIN, 20), ""))
        .collect();
    all.extend(of_these_signs(1, 1_000, |at| at));
    all.push(text("after", "x", ""));
    for reads in [false, true] {
        let mut host = tall(cx, 43);
        if reads {
            host.cx().simulate_accessibility_activation();
        }
        fill(&mut host);
        told(&mut host);
        show(&mut host, &listed(&all));
        fill(&mut host);
        host.assert_quiet();
        let frames = told(&mut host);
        let idle = frames.iter().position(|own| own.new == 0);
        assert!(idle.is_none_or(|at| at + 1 == frames.len()), "{frames:?}");
        let adding = frames.iter().filter(|own| own.new > 0).count();
        assert_eq!(adding > 1, reads, "{frames:?}");
        assert_eq!(host.exists("area-n49"), reads);
        assert!(!host.exists("area-t0") && !host.exists("area-after"));
    }
}

/// In how many frames a view ever is there, each text in it is laid out once; one more line above
/// lays out itself, and another width nothing.
#[gpui::test]
fn a_fill_lays_out_each_text_once(cx: &mut TestAppContext) {
    let mut cx = counted(cx);
    let mut host = tall(&mut cx, 90);
    // The sign at the end of a text that is cut is a line of its own, and so is each letter as the
    // framework looks for the first time how wide it is.
    let letters: String = ('0'..='9').chain('a'..='t').cycle().take(400).collect();
    show(&mut host, &text("cut", &letters, ""));
    fill(&mut host);
    told(&mut host);
    let laid = |host: &mut ViewTest<Host>, act: &dyn Fn(&mut ViewTest<Host>)| {
        let before = host.shaped_lines();
        act(host);
        fill(host);
        host.shaped_lines() - before
    };
    let (rows, across) = (50, 6);
    let own = laid(&mut host, &|host| {
        show(host, &page(rows, across, LATIN, 40))
    });
    assert_eq!(own, rows * across);
    assert!(told(&mut host).len() > 1, "it is more than one frame");
    let narrower = |host: &mut ViewTest<Host>| {
        for step in 1..=20 {
            resize(host, 640.0 - 20.0 * step as f32, 1_620.0);
            fill(host);
        }
    };
    assert_eq!(laid(&mut host, &narrower), 0);
    // Without keys, so that a line that comes in above changes the id of each.
    let of_lines = |count: usize| {
        let texts = (0..count).rev().map(|n| said(n, LATIN, 600));
        let texts: Vec<String> = texts
            .map(|own| format!(r#"{{"kind":"text","wrap":true,"text":{{"data":"{own}"}}}}"#))
            .collect();
        listed(&texts)
    };
    resize(&mut host, 640.0, 1_620.0);
    assert_eq!(laid(&mut host, &|host| show(host, &of_lines(12))), 12);
    assert_eq!(laid(&mut host, &|host| show(host, &of_lines(13))), 1);
    assert_eq!(laid(&mut host, &narrower), 0);
}
