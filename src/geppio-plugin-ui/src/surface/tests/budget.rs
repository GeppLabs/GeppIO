//! What one draw may cost: nodes and texts are paid from one budget, in the order of the tree, and
//! what it has no room for is not built.

use geppui::testing::ViewTest;
use gpui::{Role, TestAppContext};

use super::{Host, give, name, open, resize, shown};
use crate::draw::cost::{self, DRAW_COST};
use crate::testkit::{
    LONG, a_flag, button, column, field, list, row, scroll, segmented, select, set, switch, tabs,
    text,
};
use crate::values::Values;
use crate::words::{IN_A_LINE, LINE_COST, cost_of, size_of};

/// What stands for all that a draw did not pay for, once at the most.
const REST: &str = "area-not-shown";

fn listed(children: &[String]) -> String {
    let children: Vec<&str> = children.iter().map(String::as_str).collect();
    column("", &children)
}

/// What a text of Latin letters costs on one line, which may be cut: as much of it as a line shows
/// is shaped once more.
fn on_a_line(text: &str) -> usize {
    cost_of(text) + LINE_COST + text.len().min(IN_A_LINE)
}

/// What it costs where it goes on in other lines: half of it again.
fn on_many_lines(text: &str) -> usize {
    cost_of(text) + cost::WRAP + size_of(text) / 2
}

/// The same for one with a letter that is written from the right: its lines are made at two widths.
fn on_lines_from_the_right(text: &str) -> usize {
    on_many_lines(text) + 2 * cost_of(text)
}

/// The nodes on screen whose id starts so.
fn count(host: &mut ViewTest<Host>, prefix: &str) -> usize {
    let all = host.elements().into_iter();
    all.filter(|own| own.id.starts_with(prefix)).count()
}

/// Every kind costs something, so no tree of many small nodes is drawn at a price that nobody
/// counted: as many as are paid for are there, and one more is not. A name that is only announced
/// costs nothing.
#[gpui::test]
fn every_kind_is_paid_for(cx: &mut TestAppContext) {
    let go = on_a_line("Go");
    let title = tabs("t", "a", &[("a", &[])], "");
    let kinds: Vec<(&str, String, usize)> = vec![
        ("column", column("", &[]), cost::STACK),
        ("row", row("", &[]), cost::STACK),
        ("scroll", scroll("k", &[]), cost::SCROLL),
        ("divider", r#"{"kind":"divider"}"#.to_owned(), cost::DIVIDER),
        ("text", text("k", "x", ""), cost::TEXT + on_a_line("x")),
        (
            "text, wrap",
            text("k", "x", r#""wrap":true"#),
            cost::TEXT + on_many_lines("x"),
        ),
        (
            "text, wrap, from the right",
            text("k", "\u{5d0}", r#""wrap":true"#),
            cost::TEXT + on_lines_from_the_right("\u{5d0}"),
        ),
        (
            "icon",
            r#"{"kind":"icon","icon":"add"}"#.to_owned(),
            cost::ICON,
        ),
        (
            "badge",
            r#"{"kind":"badge","text":{"data":"x"}}"#.to_owned(),
            cost::BADGE + on_a_line("x"),
        ),
        (
            "empty",
            r#"{"kind":"empty","title":{"data":"x"},"body":{"data":"yy"}}"#.to_owned(),
            cost::EMPTY + on_many_lines("x") + on_many_lines("yy"),
        ),
        ("button", button("k", ""), cost::BUTTON + go),
        (
            "button, iconOnly",
            button("k", r#""icon":"add","iconOnly":true"#),
            cost::BUTTON,
        ),
        (
            "textField",
            field("k", r#""value":"xyz""#),
            cost::FIELD + cost_of("xyz"),
        ),
        ("toggle", switch("toggle", "k", ""), cost::SWITCH + go),
        ("checkbox", switch("checkbox", "k", ""), cost::SWITCH + go),
        (
            "select",
            select("k", &["a", "bb"], r#""value":"bb""#),
            cost::SELECT + on_a_line("bb") + 2 * cost::OPTION,
        ),
        (
            "segmented",
            segmented("k", &["a", "bb"], ""),
            cost::SEGMENTED + 2 * cost::SEGMENT + cost_of("a") + cost_of("bb"),
        ),
        ("list", list("k", &[], ""), cost::LIST),
        (
            "tabs",
            title.replace(r#""key":"t""#, r#""key":"k""#),
            cost::TABS + cost::TITLE + on_a_line("a"),
        ),
    ];
    for (kind, view, each) in kinds {
        // In a row the column is one thing: past a number of nodes it would be laid flat.
        let fits = (DRAW_COST - 2 * cost::STACK) / each;
        let mut paid = |count: usize| {
            let nodes: Vec<String> = (0..count)
                .map(|n| view.replacen(r#""key":"k""#, &format!(r#""key":"k{n}""#), 1))
                .collect();
            // Of a text that is not paid for this sign is all that shows, too.
            let all = open(cx, &row("", &[&listed(&nodes)])).elements();
            !all.iter()
                .any(|own| own.name.as_deref() == Some("\u{2026}"))
        };
        assert!(fits < 4_000, "{kind}: more than a tree has");
        assert!(paid(fits), "{kind}: {fits} are paid for");
        assert!(!paid(fits + 1), "{kind}: one more than {fits}");
    }
}

/// Once something is not paid for, nothing else is built, though a small node would have room: what
/// a person sees is the beginning of the tree, and one sign that there is more.
#[gpui::test]
fn past_the_budget_one_sign_stands_for_all_the_rest(cx: &mut TestAppContext) {
    let each = cost::BUTTON + on_a_line("Go");
    let fits = (DRAW_COST - cost::STACK) / each;
    let mut nodes: Vec<String> = (0..fits + 500)
        .map(|n| button(&format!("b{n}"), ""))
        .collect();
    nodes.push(r#"{"kind":"divider"}"#.to_owned());
    nodes.push(text("last", "x", ""));
    // In a row at the end of another column, the sign is where the rest would be.
    let mut host = open(cx, &row("", &[&listed(&nodes), &text("beside", "x", "")]));
    let paid = (DRAW_COST - 2 * cost::STACK) / each;
    assert_eq!(
        count(&mut host, "area-b"),
        paid,
        "of {} buttons",
        nodes.len()
    );
    let more = shown(&mut host, REST);
    assert_eq!(more.role, Some(Role::Paragraph));
    assert_eq!(more.name.as_deref(), Some("\u{2026}"));
    assert_eq!(count(&mut host, REST), 1);
    assert!(!host.exists("area-last") && !host.exists("area-beside"));
    // It is right under the last node that was paid for.
    let last = host.bounds(&format!("area-b{}", paid - 1));
    assert_eq!(more.bounds.top(), last.bottom());
}

/// A text is cut where the budget ends, so that a person reads some of it: as much as is paid for
/// when its line is shaped twice. The sign that there is more is its own. A node that is hidden
/// spends nothing.
#[gpui::test]
fn a_text_is_cut_where_the_budget_ends(cx: &mut TestAppContext) {
    let long = r#"{"kind":"text","text":{"text":"long"}}"#;
    let each = cost::TEXT + on_a_line(&"x".repeat(LONG));
    let around = 2 * cost::STACK;
    let fits = (DRAW_COST - around) / each;
    let mut children = vec![r#"{"kind":"text","text":{"text":"long"},"visible":false}"#];
    children.extend(vec![long; fits]);
    let last = text("last", &"x".repeat(LONG), "");
    let past = text("past", "x", r#""visible":{"bind":"status.on"}"#);
    children.extend([last.as_str(), past.as_str()]);
    // In a row the column is one thing: with so much text it would be laid flat.
    let mut host = open(cx, &row("", &[&column("", &children)]));
    let whole = name(&mut host, &format!("area-at-0-{fits}")).unwrap();
    assert_eq!(whole.chars().count(), LONG, "the last one that fits");
    let left = (DRAW_COST - around) % each - cost::TEXT;
    let cut = name(&mut host, "area-last").unwrap();
    assert_eq!(cut.chars().count(), left / 2 - LINE_COST);
    assert!(cut.ends_with('\u{2026}'));
    assert!(!host.exists(REST), "the text says it");
    give(&mut host, &set(&Values::default(), &[("on", a_flag(true))]));
    assert!(!host.exists("area-past"));
}

/// One that is written from the right costs more where it goes on in other lines, so less of it is
/// drawn, and what is drawn is within the budget.
#[gpui::test]
fn a_text_from_the_right_is_cut_by_what_its_lines_cost(cx: &mut TestAppContext) {
    let own = text("own", &"\u{5d0}".repeat(4_000), r#""wrap":true"#);
    let mut host = open(cx, &column("", &[&own]));
    let cut = name(&mut host, "area-own").unwrap();
    assert!(cut.ends_with('\u{2026}'));
    let spent = cost::PART + cost::TEXT + on_lines_from_the_right(&cut);
    assert!(spent <= DRAW_COST && 4 * spent > 3 * DRAW_COST, "{spent}");
}

/// The rows of a list take what the rest leaves, though they come before it in the tree: a long
/// list hides nothing that is always in view. Each list says by itself that it has more.
#[gpui::test]
fn the_rows_of_lists_are_paid_last(cx: &mut TestAppContext) {
    let long = "x".repeat(4_000);
    let texts: Vec<String> = (0..4).map(|n| text(&format!("t{n}"), &long, "")).collect();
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
            &text("foot", &long, ""),
        ],
    );
    let mut host = open(cx, &view);
    // Room for all the rows.
    resize(&mut host, 200.0, 400.0);
    assert_eq!(name(&mut host, "area-foot"), Some(long));
    let one = cost::TEXT + on_a_line(&"x".repeat(4_000));
    let each = cost::ROW_FILLED + 4 * one;
    let before = cost::STACK + 2 * cost::LIST + 10 * cost::PLACE + one;
    let whole = (DRAW_COST - before) / each;
    assert!(whole > 0 && whole < 8, "{whole}");
    assert!(host.exists(&format!("area-rows-r{}-t3", whole - 1)));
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
    let fits = (DRAW_COST - 2 * cost::STACK) / each;
    let menus: Vec<String> = (0..=fits).map(menu).collect();
    let mut host = open(cx, &row("", &[&listed(&menus)]));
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
    let fits = (DRAW_COST - cost::STACK) / each;
    let lists: Vec<String> = (0..=fits)
        .map(|n| list(&format!("l{n}"), &rows, ""))
        .collect();
    let mut host = open(cx, &listed(&lists));
    assert!(host.exists(&format!("area-l{}", fits - 1)));
    assert!(!host.exists(&format!("area-l{fits}")) && host.exists(REST));
    assert!(built(&mut host) <= fits * IN_VIEW);
    // One that is as high as the window has fewer rows than it paid for, too.
    let mut host = open(cx, &lists[0]);
    resize(&mut host, 200.0, 480.0);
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
