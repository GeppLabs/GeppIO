//! How a scroll scenario reads where a list is: the report of a list that builds only its
//! shown rows, the check that a wheel command moved by its pages, and where the pointer rests
//! over a scroll bar.
use serde_json::{Value, json};

use super::drive::{Scrolled, bar_rest, even};
use super::numbers;

fn report() -> Value {
    json!({"rows": 4096, "top": 1100.0, "max": 89_560.0, "shown": [50, 75], "built": [47, 78]})
}

/// `report()` with `key` set to `value`.
fn with(key: &str, value: Value) -> Value {
    let mut changed = report();
    changed[key] = value;
    changed
}

#[test]
fn a_tree_s_report_is_read_whole_and_in_shape() {
    assert_eq!(
        Scrolled::read(&report()),
        Some(Scrolled {
            rows: 4096,
            top: 1100.0,
            max: 89_560.0,
            shown: (50, 75),
            built: (47, 78),
        })
    );
    // At either end of its range, and with no rows.
    assert!(Scrolled::read(&with("top", json!(0))).is_some());
    assert!(Scrolled::read(&with("top", json!(89_560.4))).is_some());
    let empty = json!({"rows": 0, "top": 0, "max": 0, "shown": [0, 0], "built": [0, 0]});
    assert!(Scrolled::read(&empty).is_some());
    for (key, value) in [
        ("rows", json!(null)),
        ("rows", json!(-1)),
        ("rows", json!("4096")),
        ("rows", json!(40)),
        ("top", json!(-1.0)),
        ("top", json!(89_561.0)),
        ("top", json!("1100")),
        ("max", json!(null)),
        ("max", json!(-0.5)),
        ("shown", json!([75, 50])),
        ("shown", json!([40, 60])),
        ("shown", json!([50])),
        ("shown", json!([50, 75, 80])),
        ("shown", json!(null)),
        ("built", json!([47, 4097])),
        ("built", json!([51, 78])),
        ("built", json!([47.5, 78])),
    ] {
        assert_eq!(
            Scrolled::read(&with(key, value.clone())),
            None,
            "{key}: {value}"
        );
    }
    assert_eq!(Scrolled::read(&json!(null)), None);
}

#[test]
fn a_frame_shows_the_rows_at_its_place() {
    let at = |top: f64, shown: (usize, usize)| Scrolled {
        rows: 4096,
        top,
        max: 89_560.0,
        shown,
        built: (0, 4096),
    };
    // Rows of 22 px: 1,100 px down is row 50 exactly; 560 px down is inside row 25.
    assert!(at(0.0, (0, 25)).shows_its_place(22.0));
    assert!(at(1100.0, (50, 75)).shows_its_place(22.0));
    assert!(at(560.0, (25, 51)).shows_its_place(22.0));
    assert!(
        at(1100.0 - 1e-9, (50, 75)).shows_its_place(22.0),
        "rounding at a start"
    );
    // The frame showed other rows, or none, or the rows' height is unknown.
    assert!(!at(1100.0, (49, 74)).shows_its_place(22.0));
    assert!(!at(1100.0, (51, 76)).shows_its_place(22.0));
    assert!(!at(1100.0, (50, 50)).shows_its_place(22.0));
    assert!(!at(1100.0, (50, 75)).shows_its_place(0.0));
    assert!(!at(1100.0, (50, 75)).shows_its_place(f64::NAN));
}

/// The rows `numbers` of a list of rows of 28 px, that is `down` pixels down in a box from y 100.
fn rows(numbers: std::ops::RangeInclusive<u32>, down: f64) -> Value {
    let row = |number: u32| {
        let y = 100.0 + f64::from(number - 1) * 28.0 - down;
        json!({"id": format!("list-row-{number}"), "bounds": [10.0, y, 250.0, 28.0]})
    };
    json!({"elements": numbers.map(row).collect::<Vec<_>>()})
}

#[test]
fn rows_of_one_height_say_where_their_list_is() {
    let list = [10.0, 100.0, 265.0, 300.0];
    let read = |tree: &Value| even(tree, "list-row-", list, 28.0);
    // At the top, and three pages of 300 px down, where row 33 is the first.
    assert_eq!(read(&rows(1..=13, 0.0)), Some(0.0));
    assert_eq!(read(&rows(33..=44, 900.0)), Some(900.0));
    // The tree may name them in any order, and has more of them than the box shows.
    let mut more = rows(30..=50, 900.0);
    more["elements"].as_array_mut().unwrap().reverse();
    assert_eq!(read(&more), Some(900.0));
    // None at all, a gap at either end of the box or between two rows, a row out of its place, one
    // of another height, one without a number and one without bounds.
    assert_eq!(read(&json!({"elements": []})), None);
    assert_eq!(read(&rows(34..=44, 900.0)), None);
    assert_eq!(read(&rows(33..=42, 900.0)), None);
    let spoilt = |change: &dyn Fn(&mut Vec<Value>)| {
        let mut tree = rows(33..=44, 900.0);
        change(tree["elements"].as_array_mut().unwrap());
        read(&tree)
    };
    assert_eq!(spoilt(&|_| {}), Some(900.0));
    assert_eq!(spoilt(&|rows| drop(rows.remove(4))), None);
    assert_eq!(spoilt(&|rows| rows[4]["bounds"][1] = json!(120.0)), None);
    assert_eq!(spoilt(&|rows| rows[4]["bounds"][3] = json!(40.0)), None);
    assert_eq!(spoilt(&|rows| rows[4]["id"] = json!("list-row-own")), None);
    assert_eq!(spoilt(&|rows| rows[4]["bounds"] = Value::Null), None);
}

#[test]
fn a_command_moved_by_exactly_its_pages() {
    assert!(numbers::moved_by_pages(1200.0, 2, 600));
    assert!(numbers::moved_by_pages(1200.9, 2, 600));
    assert!(numbers::moved_by_pages(-3000.0, -5, 600));
    assert!(!numbers::moved_by_pages(1201.5, 2, 600));
    assert!(!numbers::moved_by_pages(600.0, 2, 600), "one page of two");
    assert!(!numbers::moved_by_pages(0.0, 1, 600), "nothing moved");
    assert!(!numbers::moved_by_pages(600.0, -1, 600), "the wrong way");
    assert!(!numbers::moved_by_pages(f64::NAN, 1, 600));
}

#[test]
fn the_pointer_rests_in_the_middle_of_the_scroll_bar_s_gutter() {
    // A list 265 px wide from x 10, whose rows end 15 px before its right edge: the gutter's
    // middle is at x 267.5, 125 px right of the list's centre (142.5).
    let list = [10.0, 100.0, 265.0, 541.0];
    assert_eq!(bar_rest(list, [10.0, 120.0, 250.0, 22.0]), Some((125, 0)));
    // Rows across the whole list, or a gutter too narrow to aim at: none.
    assert_eq!(bar_rest(list, [10.0, 120.0, 265.0, 22.0]), None);
    assert_eq!(bar_rest(list, [10.0, 120.0, 262.0, 22.0]), None);
    assert_eq!(bar_rest(list, [10.0, 120.0, f64::NAN, 22.0]), None);
}
