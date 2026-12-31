//! `richText` and `codeBlock`: what a person sees, hears and does in a text with a format, laid out whole
//! and flat, and what a text that grows costs.

use geppio_plugin_api::limits::AREA_BLOCKS;
use geppio_plugin_api::text::{combining, invisible};
use geppui::testing::ViewTest;
use gpui::{Role, TestAppContext};

use super::filling::{HEBREW, HINDI, LATIN};
use super::in_view::{before_lines, built, focused, signs, wheel};
use super::places::rect;
use super::{
    Host, Lock, draws, fill, focus_on, give, listed, name, next_frame, on_surface, open, prepared,
    resize, show, shown, told,
};
use crate::draw::fill::DRAW_COST;
use crate::prepared::Prepared;
use crate::testkit::{
    Sets, a_flag, a_text, button, code, column, node, of_field, rich, row, scroll, text,
};

/// A text with a block of each kind.
const SAID: &str = "# Title\n\nSome *words* and `code`.\n\n> - quoted\n\n```rust\nfn main() {}\n```\n\n---\n\nThe end.";

/// An area of 640 by 400 that shows `view`, with all of it there.
pub(super) fn wide(cx: &mut TestAppContext, view: &str) -> ViewTest<Host> {
    let mut host = open(cx, view);
    resize(&mut host, 640.0, 400.0);
    fill(&mut host);
    host
}

/// The same, with these texts of `status` in it.
pub(super) fn with(
    cx: &mut TestAppContext,
    view: &str,
    fields: &[(&str, &str)],
) -> (ViewTest<Host>, Sets, std::sync::Arc<Prepared>) {
    let mut host = wide(cx, view);
    let (mut sets, tree) = (Sets::default(), prepared(view));
    let fields: Vec<_> = fields
        .iter()
        .map(|(own, says)| (*own, a_text(says)))
        .collect();
    let values = sets.set(&tree, &fields);
    give(&mut host, &values);
    fill(&mut host);
    (host, sets, tree)
}

/// What is there of the text `t`: each with its id after that of the text, its role and what it says,
/// from the top down, and where it is.
fn there(host: &mut ViewTest<Host>) -> Vec<(String, Option<Role>, String, [f32; 2])> {
    let all = host.elements().into_iter();
    let of_text = all.filter_map(|own| {
        let id = own.id.strip_prefix("area-t-text-")?.to_owned();
        let says = own.name.unwrap_or_default().to_string();
        let place = [own.bounds.origin.y, own.bounds.size.height].map(f32::from);
        Some((id, own.role, says, place))
    });
    of_text.filter(|own| !own.0.ends_with("-bar")).collect()
}

/// So many lines of a code.
fn lines_of_code(count: usize) -> String {
    let all: Vec<String> = (0..count).map(|n| format!("let own = {n};")).collect();
    all.join("\n")
}

/// Each block has its role and says its text, and stands where it stands: in a small area, in one that is
/// laid flat, where each is a part of its own, and in a `scroll`.
#[gpui::test]
fn each_block_is_there_in_every_form(cx: &mut TestAppContext) {
    let said = rich("t", SAID, "");
    let mut small = wide(cx, &column("", &[&said]));
    let blocks = there(&mut small);
    let ids: Vec<_> = blocks
        .iter()
        .map(|own| (own.0.as_str(), own.1, own.2.as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("0", Some(Role::Heading), "Title"),
            ("1", Some(Role::Paragraph), "Some words and code."),
            ("2", Some(Role::ListItem), "quoted"),
            ("copy-3", Some(Role::Button), "Copy"),
            ("lines-3", Some(Role::Group), "Code, Rust"),
            ("4", None, ""),
            ("5", Some(Role::Paragraph), "The end."),
        ]
    );
    let flat = before_lines(&[&said], 100);
    let in_a_scroll = flat.replacen(r#""column""#, r#""scroll","key":"s""#, 1);
    for view in [flat, in_a_scroll] {
        let mut host = wide(cx, &view);
        assert_eq!(there(&mut host), blocks);
        assert_eq!(signs(&mut host), 0);
    }
}

/// A `codeBlock` is one code, whatever is in it, under the library's word for its language and never one
/// of the plugin.
#[gpui::test]
fn a_code_block_is_named_by_the_library(cx: &mut TestAppContext) {
    for (more, says) in [
        ("", "Code"),
        (r#""language":"rs""#, "Code, Rust"),
        (r#""language":"geppio-asks""#, "Code"),
    ] {
        let mut host = wide(cx, &code("t", "```\n# no title", more));
        assert_eq!(
            name(&mut host, "area-t-code-lines-0").as_deref(),
            Some(says)
        );
        let lines = shown(&mut host, "area-t-code-lines-0");
        assert_eq!(lines.value.as_deref(), Some("```\n# no title"));
    }
    // One value may show in two languages, each under its own name.
    let of = |key: &str, more: &str| of_field("codeBlock", key, "a", more);
    let (one, two) = (
        of("t", r#""language":"rs""#),
        of("u", r#""language":"python""#),
    );
    for after in [0, 100] {
        let (mut host, ..) = with(cx, &before_lines(&[&one, &two], after), &[("a", "x = 1")]);
        for (id, says) in [("t", "Code, Rust"), ("u", "Code, Python")] {
            let id = format!("area-{id}-code-lines-0");
            assert_eq!(name(&mut host, &id).as_deref(), Some(says));
        }
    }
}

/// What stands after a fence is never in the line that names the code: one that says anything else than a
/// language shows as written above it.
#[gpui::test]
fn a_fence_names_no_code_by_a_word_of_the_plugin(cx: &mut TestAppContext) {
    for (fence, language) in [
        ("```geppio-asks", "Code"),
        ("```rust Press Copy", "Code, Rust"),
    ] {
        let mut host = wide(cx, &rich("t", &format!("{fence}\nx\n```"), ""));
        let said: Vec<_> = there(&mut host)
            .into_iter()
            .map(|own| (own.0, own.2))
            .collect();
        let own = |id: &str, says: &str| (id.to_owned(), says.to_owned());
        assert_eq!(
            said,
            [
                own("0", fence),
                own("copy-1", "Copy"),
                own("lines-1", language)
            ]
        );
    }
}

/// The plan's proof: a long text that grows by five hundred pieces is drawn once for each, in which one
/// block or two are new and the parts in view are built; what stands above it does not move, and once
/// nothing comes nothing is asked for.
#[gpui::test]
fn a_piece_costs_itself(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[
            &rich("t", "Asked for\n\nthis.", ""),
            &of_field("richText", "a", "a", r#""growing":true"#),
        ],
    );
    let mut said = "Words before it. ".repeat(4_000);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", &said)]);
    let above = there(&mut host);
    told(&mut host);
    let (before, mut most) = (draws(&host), 0);
    for piece in 0..500 {
        said += if piece % 10 == 9 {
            "end.\n\n"
        } else {
            "a few words "
        };
        let values = sets.set(&tree, &[("a", a_text(&said))]);
        give(&mut host, &values);
        assert!(!next_frame(&mut host), "{piece}: nothing waits");
        for frame in told(&mut host) {
            most = most.max(frame.new);
        }
    }
    assert_eq!(draws(&host) - before, 500);
    assert_eq!(there(&mut host), above);
    // What comes is out of view, below: of that nothing is drawn.
    assert_eq!(most, 0);
    host.assert_quiet();

    // In view it is the last block alone that is new.
    let one = |count: usize| "Some words of it. ".repeat(count);
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", "One.\n\nTwo.\n\n")]);
    told(&mut host);
    let mut before = 0;
    for count in 1..60 {
        let said = format!("One.\n\nTwo.\n\n{}", one(count));
        let values = sets.set(&tree, &[("a", a_text(&said))]);
        give(&mut host, &values);
        let frames = told(&mut host);
        let [frame] = &frames[..] else {
            panic!("{count}: {frames:?}");
        };
        assert!(frame.empty.is_empty() && frame.new > before, "{frame:?}");
        // A letter and half of one again, and what a part has besides.
        assert!(frame.new < 300 + 2 * one(count).len(), "{count}: {frame:?}");
        before = frame.new;
    }
}

/// Whoever reads further up stays where they are while the text above and the one below them grow.
#[gpui::test]
fn a_reader_is_not_moved(cx: &mut TestAppContext) {
    let view = column(
        "",
        &[
            &of_field("richText", "t", "a", ""),
            &of_field("richText", "u", "b", ""),
        ],
    );
    let long = |sign: &str, count: usize| {
        let all: Vec<String> = (0..count).map(|n| format!("{sign}{n}")).collect();
        all.join("\n\n")
    };
    // In the first text up to its end, and in the second one, with all of the first above.
    for (by, reads) in [(-1_300.0, "area-t-text-47"), (-1_500.0, "area-u-text-5")] {
        let (mut host, mut sets, tree) =
            with(cx, &view, &[("a", &long("a", 50)), ("b", &long("b", 50))]);
        wheel(&mut host, by);
        let seen = rect(&mut host, reads);
        for count in 51..60 {
            let fields = [
                ("a", a_text(&long("a", count))),
                ("b", a_text(&long("b", count))),
            ];
            let values = sets.set(&tree, &fields);
            give(&mut host, &values);
            fill(&mut host);
            assert_eq!(rect(&mut host, reads), seen, "{count}");
        }
    }
}

/// The largest blocks of each script are there whole, one after the other over some frames, and no frame
/// is more than its draw.
#[gpui::test]
fn the_largest_blocks_show_whole(cx: &mut TestAppContext) {
    let mixed = |n: usize| if n.is_multiple_of(9) { HEBREW } else { LATIN };
    for (what, first, all_new) in [
        ("Latin", LATIN, false),
        ("Hebrew", HEBREW, false),
        ("Hindi", HINDI, false),
        ("Han", '\u{4e00}', false),
        // One block has more signs that were never drawn than a draw pays for.
        ("Han, each sign new", '\u{4e00}', true),
    ] {
        let of = |n: usize| match n % 7 {
            6 => ' ',
            nth => {
                let nth = if all_new { n } else { nth };
                char::from_u32(u32::from(first) + nth as u32).unwrap_or(first)
            }
        };
        let own: String = (0..9_000).map(of).collect();
        let crossed: String = own
            .chars()
            .enumerate()
            .map(|(n, own)| match own {
                ' ' => ' ',
                _ if n % 63 < 7 => mixed(n / 7),
                _ => own,
            })
            .collect();
        for text in [own, crossed] {
            let view = before_lines(&[&of_field("richText", "t", "a", "")], 80);
            let mut host = open(cx, &view);
            resize(&mut host, 400.0, 440.0);
            fill(&mut host);
            told(&mut host);
            let values = Sets::default().set(&prepared(&view), &[("a", a_text(&text))]);
            give(&mut host, &values);
            fill(&mut host);
            let frames = told(&mut host);
            assert!(
                frames.iter().all(|own| own.new <= DRAW_COST),
                "{what}: {frames:?}"
            );
            assert_eq!(signs(&mut host), 0, "{what}");
            let blocks = there(&mut host);
            let first = &blocks[0];
            assert!(
                first.2.chars().count() >= 170 && text.starts_with(&first.2),
                "{what}"
            );
            assert!(first.3[1] >= 40.0, "{what}: {:?}", first.3);
        }
    }
}

/// An area has room for so many blocks, and one more is not there: a line says that the text goes on, and
/// the code before it cannot be copied.
#[gpui::test]
fn an_area_says_where_a_text_goes_on(cx: &mut TestAppContext) {
    let view = column("", &[&of_field("richText", "t", "a", "")]);
    let said = |count: usize| {
        let mut all = "a\n\n".repeat(count - 1);
        all += "```\nthe last one\n```";
        all
    };
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", &said(AREA_BLOCKS))]);
    let last = AREA_BLOCKS - 1;
    let to_the_end = |host: &mut ViewTest<Host>| {
        host.update(|host, window, cx| window.focus(&host.area(cx).focus.clone(), cx));
        host.press("end");
        fill(host);
    };
    to_the_end(&mut host);
    assert!(host.exists(&format!("area-t-text-copy-{last}")));
    assert!(!host.exists("area-t-text-end"));
    let more = sets.set(&tree, &[("a", a_text(&(said(AREA_BLOCKS) + "\n\nb")))]);
    give(&mut host, &more);
    to_the_end(&mut host);
    assert!(host.exists(&format!("area-t-text-lines-{last}")));
    assert!(!host.exists(&format!("area-t-text-copy-{last}")));
    let says = name(&mut host, "area-t-text-end");
    assert_eq!(
        says.as_deref(),
        Some("The text goes on. Not all of it is shown.")
    );
    host.assert_quiet();

    // The room is one for all its texts: the second of two that are whole ends where it does.
    let view = column(
        "",
        &[
            &of_field("richText", "t", "a", ""),
            &of_field("richText", "u", "b", ""),
        ],
    );
    let half = said(AREA_BLOCKS / 2);
    let more = half.clone() + "\n\nb";
    let last = AREA_BLOCKS / 2 - 1;
    for (second, is_whole) in [(&half, true), (&more, false)] {
        let (mut host, ..) = with(cx, &view, &[("a", &half), ("b", second)]);
        to_the_end(&mut host);
        assert!(host.exists(&format!("area-u-text-lines-{last}")));
        let copy = format!("area-u-text-copy-{last}");
        assert_eq!(host.exists(&copy), is_whole);
        assert_eq!(host.exists("area-u-text-end"), !is_whole);
    }
}

/// Tab stops at the controls of the codes, wherever they are, in the order of the tree and in each
/// direction, with what is around the text; a control that is scrolled away keeps the keyboard.
#[gpui::test]
fn tab_goes_through_a_text(cx: &mut TestAppContext) {
    let short = "```\nshort\n```";
    let gap = "\n\nWords.".repeat(60);
    let long = format!("```\n{}\n```", lines_of_code(30));
    let said = format!("{short}{gap}\n\n{long}{gap}\n\n{short}");
    let own = [
        button("before", ""),
        of_field("richText", "t", "a", ""),
        code("one", "x", ""),
        button("after", ""),
    ];
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let order = [
        "area-before",
        "area-t-text-copy-0",
        "area-t-text-copy-61",
        "area-t-text-fold-61",
        "area-t-text-copy-122",
        "area-one-code-copy-0",
        "area-after",
    ];
    for view in [column("", &own), scroll("s", &own)] {
        let (mut host, ..) = with(cx, &view, &[("a", &said)]);
        let mut went = |back: bool| -> Vec<String> {
            let from = if back { "area-after" } else { "area-before" };
            host.update(|host, window, cx| {
                let area = host.area(cx).focus.clone();
                window.focus(&area, cx);
            });
            // What the keyboard comes to is brought into view, also in a code higher than the area.
            host.press("shift");
            let mut all = Vec::new();
            for _ in 0..12 {
                host.update(|_, window, cx| match back {
                    true => window.focus_prev(cx),
                    false => window.focus_next(cx),
                });
                fill(&mut host);
                // A control of the library is known by its id, a node by its key.
                let own = match focused(&mut host) {
                    Some((node, _)) => format!("area-{}", node.key().as_str()),
                    None => host.focused_control().unwrap_or_default().to_string(),
                };
                if !order.contains(&&*own) {
                    continue;
                }
                let (_, top, _, height) = rect(&mut host, &own);
                assert!(top >= -2.0 && top + height <= 402.0, "{own} at {top}");
                all.push(own);
                if all.len() == order.len() {
                    break;
                }
            }
            let start = all.iter().position(|own| own == from).unwrap_or(0);
            all.rotate_left(start);
            all
        };
        assert_eq!(went(false), order);
        let back: Vec<&str> = order.into_iter().rev().collect();
        assert_eq!(went(true), back);
    }
    let (mut host, ..) = with(cx, &column("", &own), &[("a", &said)]);
    host.click("area-t-text-copy-0");
    wheel(&mut host, -2_000.0);
    fill(&mut host);
    let focused = host.focused_control();
    assert_eq!(focused.as_deref(), Some("area-t-text-copy-0"));
    assert!(host.exists("area-t-text-copy-0") && !host.exists("area-t-text-1"));
}

/// In a locked area, as while the layout is edited, Tab does not stop in a text, and the focus of a
/// control in it goes.
#[gpui::test]
fn a_locked_text_takes_no_keyboard(cx: &mut TestAppContext) {
    for after in [0, 100] {
        let own = rich("t", "```\nx\n```", "");
        let mut host = wide(cx, &before_lines(&[&own], after));
        host.click("area-t-text-copy-0");
        assert!(host.focused_control().is_some());
        host.update(|host, _, cx| {
            host.lock = Lock::Locked;
            cx.notify();
        });
        for _ in 0..3 {
            assert!(host.focused_control().is_none(), "{after}");
            host.update(|_, window, cx| window.focus_next(cx));
        }
        assert!(host.exists("area-t-text-copy-0"));
    }
}

/// A plugin that asks for the focus of a text gets it for the area, and not for the control that copies a
/// code: the next key of a person would put the plugin's words on their clipboard.
#[gpui::test]
fn a_plugin_puts_no_keyboard_on_a_copy(cx: &mut TestAppContext) {
    for after in [0, 100] {
        let own = rich("t", "```\nx\n```", "");
        let mut host = wide(cx, &before_lines(&[&own], after));
        assert!(host.exists("area-t-text-copy-0"));
        host.press("shift");
        focus_on(&mut host, Some(node("t")));
        fill(&mut host);
        assert!(on_surface(&mut host), "{after}");
    }
}

/// When the control that has the focus goes with what its plugin says now, the area has it, and nobody
/// types into nowhere.
#[gpui::test]
fn the_focus_of_a_control_that_goes_is_the_areas(cx: &mut TestAppContext) {
    let own = of_field("richText", "t", "a", r#""growing":{"bind":"status.on"}"#);
    for after in [0, 100] {
        let view = before_lines(&[&own], after);
        let code = "```\nx\n```";
        for change in [("a", a_text("words")), ("on", a_flag(true)), ("a", None)] {
            let (mut host, mut sets, tree) = with(cx, &view, &[("a", code)]);
            host.click("area-t-text-copy-0");
            assert!(host.focused_control().is_some() && !on_surface(&mut host));
            let values = sets.set(&tree, std::slice::from_ref(&change));
            give(&mut host, &values);
            fill(&mut host);
            assert!(!host.exists("area-t-text-copy-0"), "{change:?}");
            assert!(on_surface(&mut host), "{after}: {change:?}");
        }
        let (mut host, ..) = with(cx, &view, &[("a", code)]);
        host.click("area-t-text-copy-0");
        show(&mut host, &before_lines(&[&text("t", "x", "")], after));
        assert!(on_surface(&mut host), "{after}");
    }
}

/// A person copies all of a code, whatever shows of it, and not while more of it may come.
#[gpui::test]
fn a_copy_is_of_the_whole_code(cx: &mut TestAppContext) {
    let own = of_field("richText", "t", "a", r#""growing":{"bind":"status.on"}"#);
    let (own_code, view) = (lines_of_code(40), before_lines(&[&own], 100));
    let said = format!("Words.\n\n```rust\n{own_code}\n```");
    let (mut host, mut sets, tree) = with(cx, &view, &[("a", "")]);
    let grows = sets.set(&tree, &[("a", a_text(&said)), ("on", a_flag(true))]);
    give(&mut host, &grows);
    fill(&mut host);
    assert!(host.exists("area-t-text-lines-1") && !host.exists("area-t-text-copy-1"));
    let whole = sets.set(&tree, &[("on", a_flag(false))]);
    give(&mut host, &whole);
    let says = name(&mut host, "area-t-text-copy-1");
    assert_eq!(says.as_deref(), Some("Copy all 40 lines"));
    host.click("area-t-text-copy-1");
    let copied = host.cx().read_from_clipboard();
    let copied = copied.and_then(|own| own.text());
    assert_eq!(copied.as_deref(), Some(own_code.as_str()));
    let says = name(&mut host, "area-t-text-copy-1-said");
    assert_eq!(says.as_deref(), Some("Copied"));
}

/// A person opens a code and closes it again: what comes after it goes down and back, and the code stays
/// open while the text grows, but not when another text takes its place.
#[gpui::test]
fn a_code_that_was_opened_stays_open(cx: &mut TestAppContext) {
    let own = of_field("richText", "t", "a", "");
    let code = format!("```\n{}\n```\n\nWords.", lines_of_code(200));
    for after in [0, 100] {
        let (mut host, mut sets, tree) = with(cx, &before_lines(&[&own], after), &[("a", &code)]);
        // Two lines are not in view until the wheel brings them.
        wheel(&mut host, -300.0);
        host.click("area-t-text-fold-0");
        fill(&mut host);
        assert!(!host.exists("area-t-text-fold-0"), "it is far below now");
        let focused = host.focused_control();
        assert_eq!(focused.as_deref(), Some("area-t-text-lines-0"));
        // The rest of its lines are there and then the words, before anything else changes in the area.
        for part in ["lines-1", "lines-2", "lines-3", "4"] {
            let (id, mut steps) = (format!("area-t-text-{part}"), 0);
            while !host.exists(&id) {
                wheel(&mut host, -300.0);
                fill(&mut host);
                steps += 1;
                assert!(steps < 10, "{after}: {id}");
            }
        }
        let is_open = |host: &mut ViewTest<Host>| {
            wheel(host, 100_000.0);
            wheel(host, -300.0);
            fill(host);
            !["area-t-text-fold-0", "area-t-text-2-fold-0"]
                .iter()
                .any(|own| host.exists(own))
        };
        let more = sets.set(&tree, &[("a", a_text(&format!("{code} And more.")))]);
        give(&mut host, &more);
        assert!(is_open(&mut host), "{after}");
        let other = sets.set(
            &tree,
            &[("a", a_text(&format!("{code}.").replace("own", "one")))],
        );
        give(&mut host, &other);
        assert!(!is_open(&mut host), "{after}");
    }
}

/// In a `row` a text has a width whatever is beside it, and in a list the rows without the keys have no
/// stop of Tab in it.
#[gpui::test]
fn a_text_stands_in_a_row(cx: &mut TestAppContext) {
    let said = rich("t", &"many words ".repeat(20), "");
    let mut host = wide(cx, &row(r#""gap":8"#, &[&button("go", ""), &said]));
    let (left, _, width, height) = rect(&mut host, "area-t-text-0");
    assert!(left > 30.0 && left + width <= 641.0, "{left}, {width}");
    assert!(height >= 40.0, "it goes on in other lines: {height}");
    // Where nothing is left for it, it is as wide as the widest of its marks and some words need.
    let wall = text("wall", &"a wall of words ".repeat(20), "");
    let mut host = wide(cx, &row("", &[&wall, &said]));
    let (_, _, width, _) = rect(&mut host, "area-t-text-0");
    assert!(width >= 120.0, "{width}");
    let code = |key: &str| rich(key, "```\nx\n```", "");
    let (one, two) = (code("t"), code("t"));
    let rows: [(&str, &str, &[&str]); 2] = [("a", "", &[&one]), ("b", "", &[&two])];
    let mut host = wide(
        cx,
        &crate::testkit::list("rows", &rows, r#""selected":"b""#),
    );
    let mut stops = Vec::new();
    for _ in 0..6 {
        host.update(|_, window, cx| window.focus_next(cx));
        stops.extend(host.focused_control().filter(|own| own.contains("copy")));
    }
    stops.dedup();
    assert_eq!(stops, ["area-rows-b-t-text-copy-0"]);
}

/// Nothing that a plugin writes hides a text, turns it around or covers what is above: what the contract
/// does not let through in a `text` comes out of a formatted one as a sign that is seen, written in a tree
/// or set as a value.
#[gpui::test]
fn a_hostile_text_is_seen_as_it_is(cx: &mut TestAppContext) {
    let said = [
        "\u{202e}desrever\u{202c} and \u{2066}inside\u{2069}",
        "zero\u{200b}width\u{2060}and\u{feff}more",
        "a line\u{2028}and\u{85}others\u{c}",
        "a \u{1b}[31mcolour\u{1b}[0m\u{7}",
        "tag\u{e0041}\u{e0042} and private\u{e000}",
        "\u{115f}\u{3164}\u{ffa0}\u{2800}",
        "`\u{202e}code\u{202c}\u{200b}`",
        "```\nin \u{202e}a\u{202c} code\u{200b}\n```",
        "> - \u{202e}quoted\u{202c}\u{200b}",
        "[words](https://example.com/\u{202e}moc\u{202c})",
    ];
    let marks = format!("a{}", "\u{301}".repeat(100));
    let said: Vec<&str> = said.into_iter().chain([marks.as_str()]).collect();
    let said = said.join("\n\n");
    let fixed = rich("t", &said, "");
    let bound = of_field("richText", "t", "a", "");
    for (view, value) in [
        (column("", &[&fixed]), ""),
        (column("", &[&bound]), said.as_str()),
    ] {
        let (mut host, ..) = with(cx, &view, &[("a", value)]);
        resize(&mut host, 640.0, 440.0);
        fill(&mut host);
        let all = host
            .elements()
            .into_iter()
            .filter(|own| own.id.starts_with("area-t"));
        let mut blocks = 0;
        for own in all {
            let says = [own.name, own.value, own.description];
            for says in says.into_iter().flatten() {
                // What stands for a sign that was left out is itself one that no plugin may write.
                let hides = |own: char| {
                    invisible(own) && own != '\u{fffd}' || own.is_control() && !"\n\t".contains(own)
                };
                assert!(!says.contains(hides), "{}: {says:?}", own.id);
                let most = says
                    .split(|own| !combining(own))
                    .map(|own| own.chars().count())
                    .max();
                assert!(most <= Some(3), "{}: {most:?}", own.id);
            }
            blocks += 1;
        }
        assert!(blocks >= 11, "{blocks}");
    }
}

/// A text that is hidden, empty or not set takes no room, and neither does the space beside it.
#[gpui::test]
fn a_text_without_words_takes_no_room(cx: &mut TestAppContext) {
    let all = [
        rich("t", " ", ""),
        of_field("richText", "u", "none", ""),
        rich("v", "x", r#""visible":false"#),
        text("n", "x", ""),
    ];
    for after in [0, 100] {
        let more: Vec<String> = (0..after)
            .map(|n| text(&format!("m{n}"), "x", ""))
            .collect();
        let view = listed(&[&all[..], &more[..]].concat()).replacen('{', r#"{"gap":9,"#, 1);
        let mut host = wide(cx, &view);
        assert_eq!(rect(&mut host, "area-n").1, 0.0, "{after}");
    }
}

/// A long text is as many parts as it has blocks, and only those in view are built.
#[gpui::test]
fn a_long_text_builds_what_is_in_view(cx: &mut TestAppContext) {
    let said = "Words.\n\n".repeat(5_000);
    let view = column("", &[&of_field("richText", "t", "a", "")]);
    let (mut host, ..) = with(cx, &view, &[("a", &said)]);
    // Each is a line of 20 and the space above it.
    assert!(built(&mut host) <= 400_usize.div_ceil(28) + 2);
    host.update(|host, window, cx| window.focus(&host.area(cx).focus.clone(), cx));
    host.press("end");
    fill(&mut host);
    assert!(host.exists("area-t-text-4999") && !host.exists("area-t-text-0"));
}
