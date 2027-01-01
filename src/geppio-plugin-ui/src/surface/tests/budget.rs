//! What a frame costs, and where a view ends: what is new is paid once and what is there is paid
//! again, both by the kind of each node, and past what a view may cost one sign stands for all the rest.

use geppui::testing::ViewTest;
use gpui::{Role, TestAppContext};

use super::{Host, fill, first_frame, give, listed, name, open, resize, show, shown, told};
use crate::draw::cost;
use crate::draw::fill::{DRAW_COST, VIEW_COST};
use crate::testkit::{
    LONG, a_flag, button, code, column, copy_button, field, list, rich, row, scroll, segmented,
    select, set, switch, tabs, text,
};
use crate::values::Values;
use crate::words::{IN_A_LINE, LINE_COST, WIDTHS, WRAP, cost_of};

/// What stands for all that the view has no room for, once at the most.
const REST: &str = "area-not-shown";

/// What a text of Latin letters costs on a control: one that is cut there is laid out once more, as
/// much of it as a line shows.
fn on_a_control(text: &str) -> usize {
    cost_of(text) + LINE_COST + text.len().min(IN_A_LINE)
}

/// What it costs where it goes on in other lines: half of its letters again.
fn on_many_lines(text: &str) -> usize {
    cost_of(text) + WRAP + text.chars().count() / 2
}

/// The same for one with a letter that is written from the right: its lines are made at more widths.
fn on_lines_from_the_right(text: &str) -> usize {
    on_many_lines(text) + WIDTHS * cost_of(text)
}

/// What a text of so many letters in a line costs once it was drawn: no line shows more of it.
pub(super) fn once_drawn(letters: usize) -> usize {
    cost::TEXT_AGAIN + letters.min(IN_A_LINE) * cost::LETTERS_AGAIN / 100
}

/// The nodes on screen whose id starts so.
fn count(host: &mut ViewTest<Host>, prefix: &str) -> usize {
    let all = host.elements().into_iter();
    all.filter(|own| own.id.starts_with(prefix)).count()
}

/// Draws the area once more though nothing changed.
fn once_more(host: &mut ViewTest<Host>) {
    host.update(|host, _, cx| host.surface.area.update(cx, |_, cx| cx.notify()));
}

/// Every kind costs something, so no tree of many small nodes is drawn at a price that nobody
/// counted: what is new pays by its kind, once, and pays again in each frame after it. Of a node that
/// is no text the two are the same. A name that is only announced costs nothing.
#[gpui::test]
fn every_kind_is_paid_for(cx: &mut TestAppContext) {
    const COUNT: usize = 20;

    type Kind = (&'static str, fn(&str) -> String, usize, Option<usize>);
    let go = on_a_control("Go");
    let kinds: Vec<Kind> = vec![
        ("column", |_| column("", &[]), cost::STACK, None),
        ("row", |_| row("", &[]), cost::STACK, None),
        ("scroll", |key| scroll(key, &[]), cost::SCROLL, None),
        (
            "divider",
            |_| r#"{"kind":"divider"}"#.to_owned(),
            cost::DIVIDER,
            None,
        ),
        (
            "text",
            |key| text(key, key, ""),
            cost::TEXT + cost_of("k00"),
            Some(once_drawn(3)),
        ),
        (
            "text, wrap",
            |key| text(key, key, r#""wrap":true"#),
            cost::TEXT + on_many_lines("k00"),
            Some(once_drawn(3)),
        ),
        (
            "text, wrap, from the right",
            |key| text(key, &format!("\u{5d0}{key}"), r#""wrap":true"#),
            cost::TEXT + on_lines_from_the_right("\u{5d0}k00"),
            Some(once_drawn(4)),
        ),
        (
            "richText",
            |key| rich(key, key, ""),
            cost::STACK + cost::PART + cost::TEXT + on_many_lines("k00"),
            Some(cost::STACK + cost::PART + once_drawn(3)),
        ),
        (
            "richText, in a quotation",
            |key| rich(key, &format!("> {key}"), ""),
            cost::STACK + cost::PART + cost::LEVEL + cost::TEXT + on_many_lines("k00"),
            Some(cost::STACK + cost::PART + cost::LEVEL + once_drawn(3)),
        ),
        (
            "codeBlock",
            |key| code(key, key, ""),
            cost::STACK + cost::PART + cost::OF_CODE + cost::TEXT + cost_of("k00"),
            Some(cost::STACK + cost::PART + cost::OF_CODE + once_drawn(3)),
        ),
        (
            "copyButton, over its text",
            |key| {
                let said = format!("t{key}");
                column("", &[&copy_button(key, &said), &rich(&said, key, "")])
            },
            cost::BUTTON + 2 * cost::STACK + cost::PART + cost::TEXT + on_many_lines("k00"),
            Some(cost::BUTTON + 2 * cost::STACK + cost::PART + once_drawn(3)),
        ),
        (
            "icon",
            |_| r#"{"kind":"icon","icon":"add"}"#.to_owned(),
            cost::ICON,
            None,
        ),
        (
            "badge",
            |_| r#"{"kind":"badge","text":{"data":"x"}}"#.to_owned(),
            cost::BADGE + on_a_control("x"),
            None,
        ),
        (
            "empty",
            |_| r#"{"kind":"empty","title":{"data":"x"},"body":{"data":"yy"}}"#.to_owned(),
            cost::EMPTY + on_many_lines("x") + on_many_lines("yy"),
            None,
        ),
        ("button", |key| button(key, ""), cost::BUTTON + go, None),
        (
            "button, iconOnly",
            |key| button(key, r#""icon":"add","iconOnly":true"#),
            cost::BUTTON,
            None,
        ),
        (
            "textField",
            |key| field(key, r#""value":"xyz""#),
            cost::FIELD + cost_of("xyz"),
            None,
        ),
        (
            "toggle",
            |key| switch("toggle", key, ""),
            cost::SWITCH + go,
            None,
        ),
        (
            "checkbox",
            |key| switch("checkbox", key, ""),
            cost::SWITCH + go,
            None,
        ),
        (
            "select",
            |key| select(key, &["a", "bb"], r#""value":"bb""#),
            cost::SELECT + on_a_control("bb") + 2 * cost::OPTION,
            None,
        ),
        (
            "segmented",
            |key| segmented(key, &["a", "bb"], ""),
            cost::SEGMENTED + 2 * cost::SEGMENT + cost_of("a") + cost_of("bb"),
            None,
        ),
        ("list", |key| list(key, &[], ""), cost::LIST, None),
        (
            "tabs",
            |key| tabs(key, &format!("a{key}"), &[(&format!("a{key}"), &[])], ""),
            cost::TABS + cost::TITLE + on_a_control("ak00"),
            None,
        ),
    ];
    for (kind, view, new, again) in kinds {
        let nodes: Vec<String> = (0..COUNT).map(|n| view(&format!("k{n:02}"))).collect();
        // The window has another scale after its first frame, so all of that is new twice.
        let mut host = open(cx, &text("before", "z", ""));
        told(&mut host);
        // In a row the column is one thing: past a number of nodes it would be laid flat.
        show(&mut host, &row("", &[&listed(&nodes)]));
        fill(&mut host);
        let around = 2 * cost::STACK;
        let frames = told(&mut host);
        let spent: usize = frames.iter().map(|own| own.new).sum();
        assert_eq!(spent, around + COUNT * new, "{kind}");
        once_more(&mut host);
        let frames = told(&mut host);
        let [frame] = &frames[..] else {
            panic!("{kind}: {frames:?}");
        };
        let once = COUNT * again.unwrap_or(new);
        assert_eq!((frame.new, frame.again), (0, around + once), "{kind}");
    }
}

/// A view ends where drawing it again would cost too much, and one sign says that there is more. It is
/// there from the first frame on, at the same place, before what it stands under was drawn. Nothing
/// comes after it, though a small node would have room.
#[gpui::test]
fn past_what_a_view_costs_one_sign_stands_for_all_the_rest(cx: &mut TestAppContext) {
    let each = cost::BUTTON + on_a_control("Go");
    let fits = (VIEW_COST - 2 * cost::STACK) / each;
    let mut nodes: Vec<String> = (0..fits + 100)
        .map(|n| button(&format!("b{n}"), ""))
        .collect();
    nodes.push(r#"{"kind":"divider"}"#.to_owned());
    nodes.push(text("last", "x", ""));
    // In a row at the end of another column, the sign is where the rest would be.
    let view = row("", &[&listed(&nodes), &text("beside", "x", "")]);
    let mut host = open(cx, &text("t", "x", ""));
    let first = first_frame(&mut host, &view);
    assert_eq!(count(&mut host, REST), 1);
    let at = host.bounds(REST);
    assert!(first.new <= DRAW_COST && count(&mut host, "area-b") <= fits);
    fill(&mut host);
    assert_eq!(count(&mut host, "area-b"), fits, "of {}", nodes.len());
    let more = shown(&mut host, REST);
    assert_eq!(more.role, Some(Role::Paragraph));
    assert_eq!(more.name.as_deref(), Some("\u{2026}"));
    assert_eq!((count(&mut host, REST), more.bounds), (1, at));
    assert!(!host.exists("area-last") && !host.exists("area-beside"));
    // It is right under the last node of the view.
    let last = host.bounds(&format!("area-b{}", fits - 1));
    assert_eq!(more.bounds.top(), last.bottom());
}

/// A text is cut where the view ends, so that a person reads some of it, and its sign that there is
/// more is its own. A node that is hidden costs nothing.
#[gpui::test]
fn a_text_is_cut_where_the_view_ends(cx: &mut TestAppContext) {
    let long = r#"{"kind":"text","text":{"text":"long"}}"#;
    let (each, around) = (once_drawn(LONG), 2 * cost::STACK);
    let fits = (VIEW_COST - around) / each;
    let mut children = vec![r#"{"kind":"text","text":{"text":"long"},"visible":false}"#];
    children.extend(vec![long; fits]);
    let last = text("last", &"x".repeat(LONG), "");
    let past = text("past", "x", r#""visible":{"bind":"status.on"}"#);
    children.extend([last.as_str(), past.as_str()]);
    // In a row the column is one thing: with so much text it would be laid flat.
    let mut host = open(cx, &row("", &[&column("", &children)]));
    fill(&mut host);
    let whole = name(&mut host, &format!("area-at-0-{fits}")).unwrap();
    assert_eq!(whole.chars().count(), LONG, "the last one that fits");
    let left = (VIEW_COST - around) % each;
    let cut = name(&mut host, "area-last").unwrap();
    let units = cut.chars().count();
    assert!(once_drawn(units) <= left && once_drawn(units + 1) > left);
    assert!(cut.ends_with('\u{2026}') && units > 1);
    assert!(!host.exists(REST), "the text says it");
    give(&mut host, &set(&Values::default(), &[("on", a_flag(true))]));
    fill(&mut host);
    assert!(!host.exists("area-past"));
}

/// What a text costs again goes by its lines and by the letters that they show: all of them where they
/// go on in other lines, and where they are cut no more than a line has room for.
#[gpui::test]
fn a_text_is_paid_again_by_its_lines_and_letters(cx: &mut TestAppContext) {
    const LETTERS: usize = 1_000;

    let (long, wraps) = ("x".repeat(LETTERS), r#""wrap":true"#);
    let lines = |count: usize| vec!["x"; count].join(r"\n");
    let of_lines = |count: usize| {
        cost::TEXT_AGAIN + (count - 1) * cost::LINE_AGAIN + count * cost::LETTERS_AGAIN / 100
    };
    let all = cost::TEXT_AGAIN + LETTERS * cost::LETTERS_AGAIN / 100;
    let mut host = open(cx, &text("before", "z", ""));
    for (own, more, again) in [
        (&long, "", once_drawn(IN_A_LINE)),
        (&long, wraps, all),
        (&lines(300), "", of_lines(300)),
        (&lines(300), wraps, of_lines(300)),
    ] {
        show(&mut host, &text("t", own, more));
        fill(&mut host);
        told(&mut host);
        once_more(&mut host);
        let frame = &told(&mut host)[0];
        assert_eq!((frame.new, frame.again), (0, again), "{more}");
    }
    // The view ends in one after as many of its lines as it has room for.
    let (each, around) = (of_lines(380), 2 * cost::STACK);
    let fits = (VIEW_COST - around) / each;
    let texts: Vec<String> = (0..=fits)
        .map(|n| text(&format!("t{n}"), &lines(380), ""))
        .collect();
    show(&mut host, &row("", &[&listed(&texts)]));
    fill(&mut host);
    let cut = name(&mut host, &format!("area-t{fits}")).unwrap();
    let (count, left) = (cut.split('\n').count(), (VIEW_COST - around) % each);
    assert!(cut.ends_with('\u{2026}') && count < 380);
    assert!(of_lines(count) <= left && of_lines(count + 2) > left);
}

/// A text that is more than a whole draw ends where that does: another frame would take it no
/// further. One that is written from the right costs more where it goes on in other lines.
#[gpui::test]
fn a_text_that_is_more_than_a_draw_ends_with_it(cx: &mut TestAppContext) {
    let own = text("own", &"\u{5d0}".repeat(4_000), r#""wrap":true"#);
    let mut host = open(cx, &column("", &[&own]));
    fill(&mut host);
    host.assert_quiet();
    let cut = name(&mut host, "area-own").unwrap();
    assert!(cut.ends_with('\u{2026}'));
    let cut = cut.trim_end_matches('\u{2026}');
    let spent = cost::PART + cost::TEXT + on_lines_from_the_right(cut);
    let one_more = spent + 14;
    assert!(spent <= DRAW_COST && one_more > DRAW_COST, "{spent}");
}

/// The rows of a list take what the rest of the view leaves, though they come before it in the tree: a
/// long list hides nothing that is always in view. Each list says by itself that it has more.
#[gpui::test]
fn the_rows_of_lists_are_paid_last(cx: &mut TestAppContext) {
    const TEXTS: usize = 32;

    let long = r#""text":{"text":"long"}"#;
    let texts: Vec<String> = (0..TEXTS)
        .map(|n| format!(r#"{{"kind":"text","key":"t{n}",{long}}}"#))
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let keys: Vec<String> = (0..9).map(|n| format!("r{n}")).collect();
    let rows: Vec<(&str, &str, &[&str])> = keys
        .iter()
        .map(|key| (key.as_str(), "", &texts[..]))
        .collect();
    let one = [("r0", "", &[][..])];
    let view = column(
        "",
        &[
            &list("rows", &rows, ""),
            &list("others", &one, ""),
            &format!(r#"{{"kind":"text","key":"foot",{long}}}"#),
        ],
    );
    let mut host = open(cx, &view);
    // Room for all the rows.
    resize(&mut host, 200.0, 400.0);
    fill(&mut host);
    let foot = name(&mut host, "area-foot").unwrap();
    assert_eq!(foot.chars().count(), LONG);
    let one = once_drawn(LONG);
    let each = cost::ROW_FILLED + TEXTS * one;
    let before = cost::STACK + 2 * cost::LIST + 10 * cost::PLACE + one;
    let whole = (VIEW_COST - before) / each;
    assert!(whole > 0 && whole < 8, "{whole}");
    assert!(host.exists(&format!("area-rows-r{}-t{}", whole - 1, TEXTS - 1)));
    // One text is cut there; nothing is drawn of the rows after it.
    let next = format!("area-rows-r{whole}");
    let cut = host.elements().into_iter().filter(|own| {
        own.id.starts_with(&next)
            && own
                .name
                .as_ref()
                .is_some_and(|name| name.ends_with('\u{2026}'))
    });
    assert_eq!(cut.count(), 1);
    assert_eq!(count(&mut host, &format!("area-rows-r{}", whole + 1)), 0);
    // Nothing is left for the other list, which says so.
    assert_eq!(
        name(&mut host, "area-others-r0-not-shown").as_deref(),
        Some("\u{2026}")
    );
    // The rows are there all the same, for the keys and the bar.
    assert!(host.exists("area-rows-row-9"));
    assert!(host.exists("area-others-row-1"));
}

/// A closed menu pays for what it shows of the option that is chosen, and next to nothing for the
/// others, whatever they say: nobody sees them.
#[gpui::test]
fn a_closed_menu_pays_for_the_option_that_it_shows(cx: &mut TestAppContext) {
    let options: Vec<String> = (0..60)
        .map(|n| {
            let long = "x".repeat(if n == 3 { 1_000 } else { 20 });
            format!(r#"{{"key":"k{n}","label":{{"data":"{long}"}}}}"#)
        })
        .collect();
    let options = options.join(",");
    let menu = |n: usize| {
        format!(
            r#"{{"kind":"select","key":"n{n}","label":{{"text":"go"}},"value":"k3","options":[{options}]}}"#
        )
    };
    let each = cost::SELECT + 60 * cost::OPTION + 2 * (LINE_COST + IN_A_LINE);
    let fits = (VIEW_COST - 2 * cost::STACK) / each;
    let menus: Vec<String> = (0..=fits).map(menu).collect();
    let mut host = open(cx, &row("", &[&listed(&menus)]));
    fill(&mut host);
    assert!(host.exists(&format!("area-n{}", fits - 1)));
    assert!(!host.exists(&format!("area-n{fits}")) && host.exists(REST));
}

/// A list lays out a place for each row in view, and a few more, though nothing is in them. It pays
/// for as many as the window has room for before its rows are known, so the rows of many lists are
/// no more than were paid for.
#[gpui::test]
fn the_places_of_rows_are_paid_with_their_list(cx: &mut TestAppContext) {
    // The window is 480 high, a row 28.
    const IN_VIEW: usize = 18 + 1 + 2 * 3;

    let keys: Vec<String> = (0..80).map(|n| format!("r{n}")).collect();
    let rows: Vec<(&str, &str, &[&str])> =
        keys.iter().map(|key| (key.as_str(), "", &[][..])).collect();
    let each = cost::LIST + IN_VIEW * cost::PLACE;
    let fits = (VIEW_COST - cost::STACK) / each;
    let lists: Vec<String> = (0..=fits)
        .map(|n| list(&format!("l{n}"), &rows, ""))
        .collect();
    let mut host = open(cx, &listed(&lists));
    fill(&mut host);
    assert!(host.exists(&format!("area-l{}", fits - 1)));
    assert!(!host.exists(&format!("area-l{fits}")) && host.exists(REST));
    assert!(built(&mut host) <= fits * IN_VIEW);
    // One that is as high as the window has fewer rows than it paid for, too.
    let mut host = open(cx, &lists[0]);
    resize(&mut host, 200.0, 480.0);
    fill(&mut host);
    assert_eq!(built(&mut host), 21);
}

/// The rows that one draw of the area builds.
fn built(host: &mut ViewTest<Host>) -> usize {
    host.settle();
    host.update(|host, _, cx| {
        host.surface.area.update(cx, |area, cx| {
            (area.draws, area.built) = (0, 0);
            cx.notify();
        });
    });
    host.read(|host, cx| {
        let area = host.area(cx);
        assert_eq!(area.draws, 1);
        area.built
    })
}
