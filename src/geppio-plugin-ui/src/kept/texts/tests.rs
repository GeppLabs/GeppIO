use geppui::rich_text::limits::BLOCK_LINES;

use super::*;
use crate::testkit::{code, piece, prepared, rich};
use crate::written::As;

/// A text of so many paragraphs.
fn read(count: usize) -> Arc<Read> {
    let all: Vec<String> = (0..count).map(|n| format!("p{n}")).collect();
    Arc::new(Read::whole(&all.join("\n\n"), As::Formatted))
}

/// A tree with a text of each of these keys.
fn tree(keys: &[&str]) -> Arc<Prepared> {
    let texts: Vec<String> = keys.iter().map(|key| rich(key, "x", "")).collect();
    let children: Vec<&str> = texts.iter().map(String::as_str).collect();
    prepared(&crate::testkit::column("", &children))
}

/// How many parts the text `key` of `tree` has, of which this was read.
fn parts(texts: &mut Texts, tree: &Prepared, key: &str, read: &Arc<Read>) -> usize {
    let own = piece(tree, &format!("area-{key}"));
    let text = texts.of(own, read, false).expect("events name it");
    text.drawn.count()
}

/// A text is given its blocks when it shows, and after that those which changed: not again in the next
/// frame, or for another node.
#[test]
fn a_text_is_given_what_changed() {
    let (tree, mut texts) = (tree(&["a"]), Texts::default());
    let (first, more) = (read(100), read(103));
    texts.begin(1);
    assert_eq!(parts(&mut texts, &tree, "a", &first), 100);
    assert_eq!(texts.given(), 100);
    for contents in [1, 2, 3] {
        texts.begin(contents);
        assert_eq!(parts(&mut texts, &tree, "a", &first), 100);
        assert_eq!(texts.given(), 0, "{contents}");
    }
    texts.begin(4);
    assert_eq!(parts(&mut texts, &tree, "a", &more), 103);
    assert_eq!(texts.given(), 3);
    // Another one has none of them.
    texts.begin(5);
    let other = Arc::new(Read::whole("another", As::Formatted));
    assert_eq!(parts(&mut texts, &tree, "a", &other), 1);
    assert_eq!(texts.given(), 1);
}

/// The controls have other ids when a code that could be copied is not as it was, so the keyboard does not
/// stay on one of them; and what was read of the one before goes to whoever lets go of it, and nobody else
/// has it.
#[test]
fn another_code_has_other_controls() {
    let (tree, mut texts) = (tree(&["a"]), Texts::default());
    let read = |text: &str| Arc::new(Read::whole(text, As::Formatted));
    let says = |sign: &str| read(&format!("```\n{sign}\n```"));
    let copy = |texts: &Texts, nth: &str| texts.with(&format!("area-a-text{nth}-copy-0")).is_some();
    for (contents, sign, own) in [(1, "x", ""), (2, "y", "-2"), (3, "x", "-3")] {
        texts.begin(contents);
        parts(&mut texts, &tree, "a", &says(sign));
        for nth in ["", "-2", "-3"] {
            assert_eq!(copy(&texts, nth), nth == own, "{sign}: {nth}");
        }
    }
    let gone = texts.gone();
    assert_eq!(gone.len(), 2);
    assert!(gone.iter().all(|own| Arc::strong_count(own) == 1));
    // What stands after it is another, and they stay; the one before it is let go of all the same.
    for (contents, after) in [(4, "and more|"), (5, "and more of it|"), (6, "")] {
        texts.begin(contents);
        parts(
            &mut texts,
            &tree,
            "a",
            &read(&format!("```\nx\n```\n\n{after}")),
        );
        assert!(copy(&texts, "-3") && texts.gone().len() == 1, "{after}");
    }
    texts.end();
    assert_eq!((texts.count(), texts.gone().len()), (0, 1));
}

/// Which codes a change is of, whichever way it is: one that got longer or shorter, in its block or with
/// another one, and one that stands elsewhere. Nobody could copy one at the end of a text that goes on.
#[test]
fn the_ids_go_by_what_could_be_copied() {
    let tree = tree(&["a"]);
    let own = piece(&tree, "area-a");
    let long = "x\n".repeat(BLOCK_LINES);
    let code = |says: &str| format!("```\n{says}\n```\n\n");
    let (x, y, full) = (code("x"), code("y"), code(long.trim_end()));
    let more = code(&format!("{long}x"));
    for (growing, before, after, is_another) in [
        (false, x.clone(), code("x\nx"), true),
        (false, more.clone(), full.clone(), true),
        (false, full.clone(), more.clone(), true),
        (false, full.clone() + "End", more.clone() + "End", true),
        (false, format!("One\n\n{x}"), x.clone(), true),
        (false, format!("{x}{y}"), format!("{x}{x}"), true),
        (false, format!("{x}{y}"), format!("{x}End"), true),
        (false, format!("{x}End"), format!("{x}{y}"), false),
        (false, format!("{x}One|"), format!("{x}Two|"), false),
        (false, "One".into(), "Two".into(), false),
        (true, x.clone(), y.clone(), false),
        (true, more.clone(), full.clone(), false),
        (true, format!("{x}{y}"), format!("{x}{x}"), false),
        (true, format!("{x}{y}"), format!("{y}{y}"), true),
        (true, format!("{x}End"), format!("{y}End"), true),
    ] {
        let mut texts = Texts::default();
        let mut nth = |contents: u64, says: &str| {
            texts.begin(contents);
            let read = Arc::new(Read::whole(says, As::Formatted));
            texts.of(own, &read, growing).expect("events name it").nth
        };
        assert_eq!(nth(1, &before), 1);
        let expected = 1 + u32::from(is_another);
        assert_eq!(nth(2, &after), expected, "{growing}: {before} {after}");
    }
}

/// Where other words stand in more than the last of as many blocks, what lays them out hears of it: they may
/// all be as high as others are.
#[test]
fn it_says_when_more_than_the_last_block_is_another() {
    let (tree, mut texts) = (tree(&["a"]), Texts::default());
    let own = piece(&tree, "area-a");
    let mut others = |contents: u64, says: &str| {
        texts.begin(contents);
        let read = Arc::new(Read::whole(says, As::Formatted));
        texts.of(own, &read, false).expect("events name it").others
    };
    let said = ["a\n\nb", "a\n\nb and c", "a\n\nd", "b\n\ne", "b"];
    let told: Vec<u32> = (1..).zip(said).map(|(n, own)| others(n, own)).collect();
    assert_eq!(told, [1, 1, 1, 2, 2]);
}

/// A code shows under the name that the library has for its language. In another one it is another code, and
/// one is known apart from a text of the same key.
#[test]
fn a_language_is_in_each_block() {
    let read = Arc::new(Read::whole(&"x\n".repeat(200), As::Code));
    let mut texts = Texts::default();
    for (contents, nth, more, name) in [
        (1, "", r#""language":"rs""#, Some("Rust")),
        (2, "-2", r#""language":"py""#, Some("Python")),
        (3, "-3", r#""language":"nothing-known""#, None),
        (4, "-3", "", None),
    ] {
        let tree = prepared(&code("a", "x", more));
        let own = piece(&tree, "area-a");
        texts.follow(&tree);
        texts.begin(contents);
        assert!(texts.of(own, &read, false).is_some());
        let given = texts.given();
        assert_eq!(given, if contents == 4 { 0 } else { 4 }, "{more}");
        assert_eq!(texts.of.values().map(|own| own.language).next(), Some(name));
        let shown = in_the_language(&read.passage(0).unwrap().block, name);
        assert_eq!(shown.kind, BlockKind::Code(name));
        assert!(texts.with(&format!("area-a-code{nth}-copy-0")).is_some());
        assert!(texts.with(&format!("area-a-text{nth}-copy-0")).is_none());
    }
}

/// Of a text that goes on only what is new is gone over for how high it is, with the code that it goes on
/// in: not one that ended before.
#[test]
fn what_stands_there_is_not_gone_over_again() {
    let (tree, mut texts) = (tree(&["a"]), Texts::default());
    let own = piece(&tree, "area-a");
    let long = "Words.\n\n".repeat(1_000);
    let (code, long_code) = (format!("\n\n```\n{}", "x\n".repeat(100)), "x\n".repeat(100));
    let mut says = long.clone();
    for (contents, more, given) in [
        (1, "", 1_000),
        (2, "One", 1),
        (3, " more", 1),
        (4, "\n\n```\nx", 1),
        (5, "\ny", 1),
        (6, "\n```\n\nWords.", 1),
        (7, " And more.", 1),
        (8, "", 0),
        // It is in two blocks, and closed, so one part. Then in four, of which three are new.
        (9, &code, 2),
        (10, &long_code, 3),
        (11, "```\n\nAfter", 1),
        (12, " it.", 1),
    ] {
        says += more;
        texts.begin(contents);
        let read = Arc::new(Read::whole(&says, As::Formatted));
        let text = texts.of(own, &read, true).expect("events name it");
        assert_eq!(texts.given(), given, "{more:?}");
        assert_eq!(text.rows.len(), text.drawn.count());
        assert_eq!(*text.rows, rows_of(&text, 0), "{more:?}");
    }
}

/// An area shows so many blocks of all its texts together and no more: from there on a text says that it
/// goes on, and has the rest when there is room again.
#[test]
fn an_area_has_room_for_so_many_blocks() {
    let (tree, mut texts) = (tree(&["a", "b", "c"]), Texts::default());
    let (most, half) = (read(AREA_BLOCKS), read(AREA_BLOCKS / 2));
    texts.begin(1);
    assert_eq!(parts(&mut texts, &tree, "a", &half), AREA_BLOCKS / 2);
    // The line at the end is a part too.
    assert_eq!(parts(&mut texts, &tree, "b", &most), AREA_BLOCKS / 2 + 1);
    assert_eq!(parts(&mut texts, &tree, "c", &half), 1);
    texts.begin(2);
    assert_eq!(parts(&mut texts, &tree, "b", &most), AREA_BLOCKS);
    assert_eq!(parts(&mut texts, &tree, "c", &half), 1);
    texts.begin(3);
    assert_eq!(parts(&mut texts, &tree, "c", &half), AREA_BLOCKS / 2);
    // Two of them had a line at the end when they were given more than that line alone.
    assert_eq!(texts.given(), 2 * AREA_BLOCKS + 2);
}

/// What the person did in a text that is hidden is there when it shows again, as long as the texts that
/// are kept are not too much; then only those stay that show.
#[test]
fn a_hidden_text_is_kept_while_there_is_room() {
    let (tree, mut texts) = (tree(&["a", "b"]), Texts::default());
    // As many blocks as an area shows are let stand, and two such texts are not.
    let long = |sign: &str| {
        let text = format!("{sign}\n\n").repeat(AREA_BLOCKS);
        Arc::new(Read::whole(&text, As::Formatted))
    };
    let (small, a, b) = (read(3), long("a"), long("b"));
    assert!(a.weight() < MOST && a.weight() + b.weight() > MOST);
    texts.begin(1);
    parts(&mut texts, &tree, "a", &small);
    texts.begin(2);
    parts(&mut texts, &tree, "b", &b);
    texts.begin(3);
    parts(&mut texts, &tree, "b", &b);
    assert_eq!(texts.count(), 2);
    texts.begin(4);
    parts(&mut texts, &tree, "a", &a);
    assert_eq!(texts.count(), 2);
    // Both are too much now, and the last frame showed one of them.
    texts.begin(5);
    assert_eq!(texts.count(), 1);
    assert_eq!(
        texts.gone().len(),
        2,
        "the small one, and the one that went"
    );
    texts.follow(&prepared(&rich("b", "x", "")));
    assert_eq!(texts.count(), 0, "the tree has it no more");
}

/// The part that has a control is found by the id that the control has, and in no other text.
#[test]
fn a_control_says_which_text_it_is_in() {
    let (tree, mut texts) = (tree(&["a", "a-b"]), Texts::default());
    let code = "x\n\n```\none\n```\n\ny";
    let code = Arc::new(Read::whole(code, As::Formatted));
    texts.begin(1);
    for key in ["a", "2-a-b"] {
        parts(&mut texts, &tree, key, &code);
    }
    let own = piece(&tree, "area-2-a-b").same().unwrap().clone();
    assert_eq!(texts.with("area-2-a-b-text-copy-1"), Some((own, 1)));
    for other in ["area-a-text-copy-0", "area-a-text-1", "area-c-text-copy-1"] {
        assert_eq!(texts.with(other), None, "{other}");
    }
}
