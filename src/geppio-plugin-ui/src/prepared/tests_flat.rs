//! What is laid flat, by how much it holds and where it is.

use super::FEW;
use crate::testkit::{
    code, column, field, list, of_field, prepared, row, scroll, select, tabs, text,
};

/// What holds more than a few nodes is laid flat: the area, where nothing else in it takes or shares
/// out the room that is left, or the outermost `scroll`.
#[test]
fn what_holds_much_is_laid_flat() {
    let of = |count: usize| {
        let texts: Vec<String> = (0..count)
            .map(|n| text(&format!("n{n}"), "x", ""))
            .collect();
        texts
    };
    let with = |more: &str, first: &[&str], count: usize| {
        let rest = of(count);
        let rest = rest.iter().map(String::as_str);
        let all: Vec<&str> = first.iter().copied().chain(rest).collect();
        column(more, &all)
    };
    let as_row = |view: String| view.replacen(r#""column""#, r#""row""#, 1);
    let grows = column(r#""grow":true"#, &[]);
    let part = with("", &[], FEW);
    for (view, flat) in [
        (with("", &[], FEW - 1), false),
        (with("", &[], FEW), true),
        (with("", &[&part], 0), true),
        (tabs("t", "a", &[("a", &[&part])], ""), true),
        (as_row(with("", &[], FEW)), false),
        (with("", &[&scroll("s", &[])], FEW), false),
        (with("", &[&list("l", &[], "")], FEW), false),
        // An area gives the free room to what grows, and nobody sees it but where it moves something.
        (with(r#""grow":true"#, &[], FEW), true),
        (with(r#""justify":"end""#, &[], FEW), true),
        (with(r#""grow":true,"justify":"end""#, &[], FEW), false),
        (with(r#""grow":true"#, &[&grows], FEW), false),
        (with("", &[&grows], FEW), true),
    ] {
        assert_eq!(prepared(&view).is_flat(), flat, "{view}");
    }
    let lines = of(FEW + 1);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let few = scroll("few", &lines[..FEW]);
    let inner = scroll("inner", &lines);
    let outer = scroll("outer", &[&inner]);
    let last = scroll("last", &lines);
    // One that is as wide as what is in it has to know all of that: beside others, and where a column
    // gives what is in it the width that it needs.
    let own = |key: &str| scroll(key, &lines);
    let rest = row(
        "",
        &[&column(r#""grow":true"#, &[&own("rest")]), &own("beside")],
    );
    let narrow = column(r#""align":"center""#, &[&own("narrow")]);
    let of_a_row = row("", &[&column("", &[&own("as-wide")])]);
    // Nor is one that is as high as what is in it: in a row that wraps, and in one of a list.
    let grown = |key: &str| column(r#""grow":true"#, &[&own(key)]);
    let wraps = row(r#""wrap":true"#, &[&grown("wrapped")]);
    let of_a_list = list("l", &[("r", "", &[&grown("in-a-list")])], "");
    let in_tabs = tabs("t", "a", &[("a", &[&own("tab")])], "");
    let in_tabs = column(r#""align":"end""#, &[&in_tabs]);
    let all = [
        &few, &outer, &last, &rest, &narrow, &of_a_row, &wraps, &of_a_list, &in_tabs,
    ]
    .map(String::as_str);
    let tree = prepared(&column("", &all));
    let long = tree.pieces().filter(|own| own.is_long());
    let long: Vec<_> = long
        .map(|own| own.key().expect("it has one").as_str())
        .collect();
    assert_eq!(long, ["outer", "last", "rest", "tab"]);
}

/// Much text counts as more nodes, whoever writes it, and so does a text that the plugin may make
/// longer while the tree stays.
#[test]
fn much_text_counts_as_more_nodes() {
    let many = |own: &str, count: usize| {
        let all: Vec<String> = (0..count)
            .map(|n| own.replace("KEY", &format!("k{n}")))
            .collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        column("", &all)
    };
    let paragraph = |letters: usize| {
        let data = "x".repeat(letters);
        format!(r#"{{"kind":"text","text":{{"data":"{data}"}}}}"#)
    };
    let of_the_tables =
        |key: &str, args: &str| format!(r#"{{"kind":"text","text":{{"text":"{key}"{args}}}}}"#);
    let args = format!(r#","args":["{}"]"#, "x".repeat(1_000));
    let signs = paragraph(1).replace(r#""x""#, "\"\u{4e00}\"");
    let bound = r#"{"kind":"text","text":{"bind":"status.text"}}"#;
    let options: Vec<String> = (0..70).map(|n| format!("k{n}")).collect();
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    let menu = select("KEY", &options, "");
    let written = format!(r#""value":"{}""#, "x".repeat(600));
    for (own, few) in [
        (paragraph(1), FEW - 1),
        (paragraph(600), 10),
        (of_the_tables("long", ""), 3),
        (of_the_tables("longer", &args), 2),
        // One sign costs as much as hundreds of letters.
        (signs, 10),
        (bound.to_owned(), 3),
        (menu, 1),
        // Of a field, what the plugin writes in it.
        (field("KEY", ""), FEW - 1),
        (field("KEY", &written), 10),
        (code("KEY", &"x".repeat(600), ""), 10),
        // How long a text with a format gets that the plugin sets, nobody knows here.
        (of_field("richText", "KEY", "text", ""), 0),
    ] {
        assert!(!prepared(&many(&own, few)).is_flat(), "{few}: {own}");
        assert!(prepared(&many(&own, few + 1)).is_flat(), "{few}: {own}");
        // The same of a `scroll`, whose own node is none of these.
        let long = |count: usize| {
            let tree = prepared(&scroll("s", &[&many(&own, count)]));
            tree.pieces().any(|own| own.is_long())
        };
        assert!(!long(few) && long(few + 1), "{few}: {own}");
    }
}
