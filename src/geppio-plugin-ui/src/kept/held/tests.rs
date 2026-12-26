use std::sync::Arc;

use super::*;
use crate::prepared::Prepared;
use crate::testkit::{field, key, prepared, segmented};

/// The root of a view.
fn root(view: &str) -> Arc<Piece> {
    let prepared: Arc<Prepared> = prepared(view);
    prepared.root().clone()
}

fn written(text: &str) -> Held {
    Held::Text(Data::new(text).unwrap())
}

fn value(text: &str, revision: u64) -> Arc<Piece> {
    let more = format!(r#""value":"{text}","revision":{revision}"#);
    root(&field("f", &more))
}

fn appeared(piece: &Piece) -> Own {
    let mut own = Own::new(piece).unwrap();
    assert!(own.take_news(), "what appears is written in what draws it");
    own
}

#[test]
fn a_node_that_appears_holds_what_its_tree_gives() {
    assert_eq!(*appeared(&value("a", 3)).held(), written("a"));
    let chosen = root(&segmented("s", &["a", "b"], r#""value":"b""#));
    assert_eq!(appeared(&chosen).chosen(), Some(&key("b")));
    let column = root(r#"{"kind":"column","children":[]}"#);
    assert!(Own::new(&column).is_none(), "a column holds nothing");
}

/// What the person did stays while the number is the one applied last, whatever value comes with
/// it.
#[test]
fn another_value_applies_with_another_revision() {
    let mut own = appeared(&value("a", 1));
    own.did(written("typed"), 7);
    own.follow(&value("b", 1), None);
    assert_eq!(*own.held(), written("typed"));
    assert!(!own.take_news());
    for revision in [2, 1] {
        own.follow(&value("b", revision), None);
        assert_eq!(*own.held(), written("b"));
        own.did(written("typed"), 8);
    }
}

/// The number is noted though the value is the same, so the next tree changes nothing by it.
#[test]
fn an_equal_value_is_no_news() {
    let mut own = appeared(&value("a", 1));
    own.follow(&value("a", 2), None);
    assert!(!own.take_news(), "the caret stays where it is");
    own.did(written("typed"), 7);
    own.follow(&value("a", 2), None);
    assert_eq!(*own.held(), written("typed"));
    own.follow(&value("a", 3), None);
    assert!(own.take_news());
    assert!(!own.take_news(), "it is news once");
}

/// A run that just started knows nothing of what its area shows: its first tree applies what it
/// gives, whatever the numbers, but over what the person did and the run hears of.
#[test]
fn the_first_tree_of_a_run_applies_all_but_what_the_run_hears_of() {
    let after = |act: Option<u64>, hears_from: u64, revision: u64| {
        let mut own = appeared(&value("old", 1));
        if let Some(act) = act {
            own.did(written("typed"), act);
        }
        own.follow(&value("new", revision), Some(hears_from));
        own
    };
    for revision in [1, 3] {
        let held = |act, hears_from| after(act, hears_from, revision).held().clone();
        assert_eq!(held(None, 5), written("new"), "nobody typed");
        assert_eq!(held(Some(4), 5), written("new"), "it never hears of it");
        assert_eq!(held(Some(5), 5), written("typed"));
        assert_eq!(held(Some(6), 5), written("typed"));
        assert_eq!(
            held(Some(6), u64::MAX),
            written("new"),
            "a file hears nothing"
        );
    }
    // The number that came with it is the one applied last, though its value was not.
    let mut own = after(Some(5), 5, 3);
    own.follow(&value("new", 3), None);
    assert_eq!(*own.held(), written("typed"));
    own.follow(&value("new", 2), None);
    assert_eq!(*own.held(), written("new"));
    // What a tree gave is nobody's act any more, so the next run's first tree takes its place.
    own.follow(&value("newer", 2), Some(5));
    assert_eq!(*own.held(), written("newer"));
}

/// An option, a row or a tab that a tree leaves out was the person's choice, and is nobody's now.
#[test]
fn a_choice_that_is_gone_falls_back_to_the_tree() {
    let of = |options: &[&str], more: &str| root(&segmented("s", options, more));
    let mut own = appeared(&of(&["a", "b", "c"], r#""value":"a""#));
    own.did(Held::Chosen(Some(key("b"))), 1);
    own.follow(&of(&["b", "a"], r#""value":"a""#), None);
    assert_eq!(own.chosen(), Some(&key("b")));
    own.follow(&of(&["a", "c"], r#""value":"c""#), None);
    assert_eq!(own.chosen(), Some(&key("c")));
    assert!(!own.take_news(), "nobody asked to see it");
    own.did(Held::Chosen(Some(key("a"))), 2);
    own.follow(&of(&["c"], ""), None);
    assert_eq!(own.chosen(), None);
}
