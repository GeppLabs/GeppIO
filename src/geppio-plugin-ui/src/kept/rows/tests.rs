use std::sync::Arc;

use gpui::px;

use super::*;
use crate::testkit::{a_flag, key, list, prepared, set};

fn rows(keys: &[&str]) -> Arc<Piece> {
    let rows: Vec<(&str, &str, &[&str])> = keys.iter().map(|key| (*key, "", &[][..])).collect();
    prepared(&list("rows", &rows, "")).root().clone()
}

/// A key keeps its number wherever it is, and one that comes back is another: what was kept of the
/// first is gone.
#[test]
fn a_number_is_of_one_key_and_never_used_again() {
    let first = rows(&["a", "b", "c"]);
    let mut own = Numbers::new(&first);
    assert_eq!(own.order(), [1, 2, 3]);
    let next = rows(&["c", "a", "d"]);
    assert!(own.follow(&next));
    assert_eq!(own.order(), [3, 1, 4]);
    assert_eq!(own.of(&key("b")), None);
    assert_eq!((own.key(3), own.key(2)), (Some(&key("c")), None));
    let again = rows(&["b", "a"]);
    assert!(own.follow(&again));
    assert_eq!(own.order(), [5, 1]);
    assert!(!own.follow(&again), "it is the same tree");
}

/// The revision tells the library that rows came, went or moved; nothing else does, or the list
/// would look for its rows again at every value.
#[test]
fn the_revision_changes_with_the_rows_that_show() {
    let two: [(&str, &str, &[&str]); 2] = [
        ("a", "", &[]),
        ("b", r#""visible":{"bind":"status.on"}"#, &[]),
    ];
    let piece = prepared(&list("rows", &two, "")).root().clone();
    let none = Arc::new(Values::default());
    let on = Arc::new(set(&none, &[("on", a_flag(true))]));
    let more = Arc::new(set(&on, &[("other", a_flag(true))]));
    let mut lines = Lines::new(&piece, &none, Present::default());
    let mut of = |piece: &Arc<Piece>, values: &Arc<Values>| {
        let shown = lines.shown(piece, values);
        (shown.count(), shown.revision)
    };
    assert_eq!(of(&piece, &none), (1, 0));
    assert_eq!(of(&piece, &on), (2, 1));
    assert_eq!(of(&piece, &more), (2, 1));
    assert_eq!(of(&rows(&["a", "b"]), &more), (2, 1), "the same rows");
    assert_eq!(of(&rows(&["b", "a"]), &more), (2, 2));
    assert_eq!(of(&rows(&["b"]), &more), (1, 3));
}

/// A row keeps the height that it had, wherever it is and whether it is drawn; one that goes takes it
/// along.
#[test]
fn the_heights_are_of_the_rows_that_there_are() {
    let values = Arc::new(Values::default());
    let piece = rows(&["a", "b", "c"]);
    let mut lines = Lines::new(&piece, &values, Present::default());
    for index in 0..2 {
        lines.shown(&piece, &values).sees(index)(px(30.0 + index as f32));
    }
    let mut of = |keys: &[&str]| {
        let shown = lines.shown(&rows(keys), &values).clone();
        let all: Vec<Option<Pixels>> = (0..keys.len()).map(|at| shown.height(at)).collect();
        (all, shown.highs.0.borrow().len())
    };
    assert_eq!(
        of(&["c", "b", "a"]),
        (vec![None, Some(px(31.0)), Some(px(30.0))], 2)
    );
    assert_eq!(of(&["b"]), (vec![Some(px(31.0))], 1));
    assert_eq!(of(&["a", "b"]), (vec![None, Some(px(31.0))], 1));
}

/// The rows are worked out once for a tree and its values, not once for each draw.
#[test]
fn the_rows_are_kept_while_nothing_changed() {
    let piece = rows(&["a", "b"]);
    let values = Arc::new(Values::default());
    let mut lines = Lines::new(&piece, &values, Present::default());
    let first = lines.shown(&piece, &values).clone();
    assert!(Rc::ptr_eq(&first, lines.shown(&piece, &values)));
}

/// Neither the numbers nor the rows keep a tree or its values: another thread lets go of those, and
/// a row that nobody can read again is none.
#[test]
fn a_list_keeps_no_tree() {
    let piece = rows(&["a", "b"]);
    let values = Arc::new(Values::default());
    let present = Present::default();
    present.set(&values);
    let mut lines = Lines::new(&piece, &values, present);
    let shown = lines.shown(&piece, &values).clone();
    assert_eq!(
        (Arc::strong_count(&piece), Arc::strong_count(&values)),
        (1, 1)
    );
    assert!(shown.list().is_some() && shown.values().is_some());
    drop((piece, values));
    assert!(shown.list().is_none() && shown.values().is_none());
    assert_eq!((shown.count(), shown.number(1)), (2, 2));
}
