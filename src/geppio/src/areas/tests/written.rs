//! A text that an area shows with its format, or as code, is read as its tree is prepared: off the
//! interface's thread, so much in a turn, and only what is new of it.

use geppio_plugin_ui::Values;

use super::*;

/// How long a turn takes where a test counts them.
const TURN: Duration = Duration::from_millis(10);
/// As many values as go at once, and how long the next one waits then ([`super::pace`]).
const RUN: usize = 30;
const NEXT: Duration = Duration::from_millis(66);

/// A `richText` or a `codeBlock` of what the plugin sets for `field` of `status`.
fn written(kind: &str, key: &str, field: &str) -> Value {
    let text = json!({"bind": format!("status.{field}")});
    json!({"kind": kind, "key": key, "text": text})
}

/// Sets this text for `field` of `status`, or takes it away.
fn sets(field: &str, says: Option<&str>) -> MethodCall {
    let field = FieldName::parse(field).expect("a field of the tests");
    let value = says.map(|says| SourceValue::text(says).expect("it is not too long"));
    MethodCall::UiValues {
        source: Name::parse("status").expect("a source of the tests"),
        values: BTreeMap::from([(field, value)]),
    }
}

/// Time passes for the interface.
fn passes(held: &mut Held, time: Duration) {
    held.app.cx().executor().advance_clock(time);
    held.app.settle();
}

/// How long the plugin of `widget` waits for its next turn; `None` when nothing of it waits.
fn waits(held: &mut Held, widget: &str) -> Option<Duration> {
    let of = at(widget).0;
    held.app.update(|shell, _, cx| {
        let now = cx.background_executor().now();
        shell.areas.read(cx).owners[&of].waits(now)
    })
}

/// So many paragraphs of a hundred letters, which begin with `begins`.
fn long(begins: &str, bytes: usize) -> String {
    let rest = format!("{}\n\n", "words ".repeat(16) + "x");
    let mut own = format!("{begins}\n\n");
    while own.len() + rest.len() <= bytes {
        own += &rest;
    }
    own
}

/// A text is there with the tree that shows it. It grows, another one takes its place, and it goes, all by
/// what its plugin sets, and no tree is prepared for that.
#[gpui::test]
fn a_text_is_there_with_its_tree(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.asks("one", sets("a", Some("# Title\n\nWords")));
    let view = column(&[
        written("richText", "t", "a"),
        written("codeBlock", "c", "a"),
    ]);
    held.drawn("one", &view);
    let came = held.area("one", |area| area.came);
    // A code that could be copied has another number when it changes, one that only got longer too.
    let says = |held: &mut Held, nth: &str| {
        ["t-text-0", "t-text-1", "c-code*-lines-0"]
            .map(|own| held.says("one", &own.replace('*', nth)))
    };
    let some = |own: &str| Some(own.to_owned());
    assert_eq!(
        says(&mut held, ""),
        [some("Title"), some("Words"), some("Code")]
    );
    for (nth, next, there) in [
        (
            "-2",
            Some("# Title\n\nWords and more"),
            [some("Title"), some("Words and more"), some("Code")],
        ),
        ("-3", Some("Another"), [some("Another"), None, some("Code")]),
        ("-3", None, [None, None, None]),
        ("-4", Some("Back"), [some("Back"), None, some("Code")]),
    ] {
        held.asks("one", sets("a", next));
        held.look();
        assert_eq!(says(&mut held, nth), there, "{next:?}");
    }
    assert_eq!(held.area("one", |area| area.came), came);
}

/// What an area showed is let go of when it closes, and read again when it opens; and what the plugin set
/// is still there.
#[gpui::test]
fn a_text_is_read_for_the_areas_that_show_it(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "two"]);
    held.asks("one", sets("a", Some("Words")));
    held.drawn("one", &written("richText", "t", "a"));
    held.drawn("two", &written("richText", "t", "a"));
    for widget in ["one", "two"] {
        assert_eq!(held.says(widget, "t-text-0").as_deref(), Some("Words"));
    }
    held.shows(&["two"]);
    assert!(held.area("two", |area| !area.reads.is_empty()));
    held.asks("two", sets("a", Some("Words and more")));
    held.look();
    let says = held.says("two", "t-text-0");
    assert_eq!(says.as_deref(), Some("Words and more"));
    held.shows(&["one", "two"]);
    held.drawn("one", &written("richText", "t", "a"));
    let says = held.says("one", "t-text-0");
    assert_eq!(says.as_deref(), Some("Words and more"));
    assert_eq!(waits(&mut held, "one"), None);

    // Once no area shows it, what was read of it is not held any more, though nothing else happens.
    let MethodCall::UiValues { source, values } = sets("a", Some("Words and more")) else {
        panic!("it sets a value");
    };
    let as_it_was_set = Values::default().with(&BTreeMap::from([(source, values)]));
    let holds_more =
        |held: &Held| held.areas(|areas| *areas.owners[&at("one").0].values != as_it_was_set);
    held.shows(&["one"]);
    assert!(holds_more(&held));
    held.shows(&[]);
    assert!(!holds_more(&held));
}

/// A plugin that sets as much as it may holds another one up for one turn; its own texts come over the
/// next ones, one after the other, with no time between them.
#[gpui::test]
fn a_long_text_holds_no_other_plugin_up(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "three"]);
    let fields = ["a", "b", "c", "d"];
    let texts = fields.map(|own| written("richText", own, own));
    held.drawn("one", &column(&texts));
    held.app.update(|shell, _, cx| {
        shell.areas.update(cx, |areas, _| areas.takes = TURN);
    });
    let own = long("First", 240_000);
    for field in fields {
        held.asks("one", sets(field, Some(&own)));
    }
    held.draws("three", &text("t", "drawn"));
    held.looks();
    held.takes();
    let (mut turns, mut other) = (0, None);
    while held.areas(|areas| areas.under.is_some()) {
        passes(&mut held, TURN);
        turns += 1;
        assert!(turns < 20, "it never ends");
        let there = held.says("three", "t").is_some();
        other = other.or(there.then_some(turns));
    }
    assert!(other <= Some(2), "{other:?}");
    // Less than ten times what a turn reads, lines and all, and the tree of the other one.
    assert_eq!(turns, 11);
    assert_eq!(held.says("one", "a-text-0").as_deref(), Some("First"));
    assert_eq!(waits(&mut held, "one"), None);
}

/// The rest of a text waits for no pace, and brings nothing else before its own.
#[gpui::test]
fn the_rest_of_a_text_brings_nothing_with_it(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    let fields = ["a", "b"];
    let mut all = vec![count()];
    all.extend(fields.map(|own| written("richText", own, own)));
    held.drawn("one", &column(&all));
    for says in 1..=RUN {
        held.asks("one", counts(&says.to_string()));
        held.look();
    }
    let own = long("First", 240_000);
    for field in fields {
        held.asks("one", sets(field, Some(&own)));
    }
    held.looks();
    held.takes();
    assert!(waits(&mut held, "one") > Some(Duration::ZERO));
    held.app.update(|shell, _, cx| {
        shell.areas.update(cx, |areas, _| areas.takes = TURN);
    });
    // The first turn begins, and what is set from here on waits for the pace again.
    passes(&mut held, NEXT);
    held.asks("one", counts("late"));
    held.looks();
    held.takes();
    let mut turns = 0;
    while held.areas(|areas| areas.under.is_some()) {
        passes(&mut held, TURN);
        turns += 1;
        assert_eq!(held.says("one", "count").as_deref(), Some("30"), "{turns}");
        assert!(turns < 20, "it never ends");
    }
    assert_eq!(turns, 5);
    assert!(waits(&mut held, "one") > Some(Duration::ZERO));
    passes(&mut held, NEXT);
    passes(&mut held, TURN);
    assert_eq!(held.says("one", "count").as_deref(), Some("late"));
}

/// A defect in the preparation of one tree costs no text of another area, and where one ends the reading
/// itself its texts are read again from their beginning: what shows is right.
#[gpui::test]
fn a_reading_that_was_lost_begins_again(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one", "two"]);
    held.asks("one", sets("a", Some("Words")));
    held.drawn("one", &written("richText", "t", "a"));
    held.app.update(|shell, _, cx| {
        shell
            .areas
            .update(cx, |areas, _| areas.breaks = Some(surface("two")));
    });
    held.draws("two", &written("richText", "t", "a"));
    held.asks("one", sets("a", Some("Words and more")));
    held.look();
    let says = |held: &mut Held| held.says("one", "t-text-0");
    assert_eq!(says(&mut held).as_deref(), Some("Words and more"));
    assert_eq!(held.says("two", "t-text-0"), None);
    let of = at("one").0;
    held.app.update(|shell, _, cx| {
        shell.areas.update(cx, |areas, _| {
            drop(areas.owners.get_mut(&of).map(Owner::reads));
        });
    });
    assert_eq!(says(&mut held).as_deref(), Some("Words and more"));
    held.asks("one", sets("a", Some("Words and more of them")));
    held.look();
    assert_eq!(says(&mut held).as_deref(), Some("Words and more of them"));
}

/// Another language prepares every tree again, and a text that was set stays as it is and goes on.
#[gpui::test]
fn a_text_stays_in_another_language(cx: &mut TestAppContext) {
    let mut held = Held::new(cx);
    held.shows(&["one"]);
    held.asks("one", sets("a", Some("Words")));
    let view = column(&[written("richText", "t", "a"), control("button", "go")]);
    held.draws("one", &view);
    held.looks();
    let report = held.plugins.take();
    held.app.update(|shell, window, cx| {
        shell.areas.update(cx, |areas, cx| {
            areas.follow(report, window, cx);
            assert!(areas.under.is_some());
        });
        speaks(Preference::PtBr, cx);
    });
    held.follow();
    assert_eq!(held.says("one", "go").as_deref(), Some("Ir"));
    assert_eq!(held.says("one", "t-text-0").as_deref(), Some("Words"));
    held.asks("one", sets("a", Some("Words and more")));
    held.look();
    let says = held.says("one", "t-text-0");
    assert_eq!(says.as_deref(), Some("Words and more"));
}
