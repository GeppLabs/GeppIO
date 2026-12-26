use std::sync::Arc;

use gpui::{App, Window};

use super::focus::Place;
use super::*;
use crate::prepared::Run;
use crate::testkit::{RUN, field, key, node, prepared, prepared_by, row, segmented};
use crate::words::LINE_SIZE;

impl Kept {
    /// What the field `target` says on screen.
    pub(crate) fn written(&self, target: &Target, cx: &App) -> Option<String> {
        let own: Same = Arc::new((Kind::TextField, target.clone()));
        Some(self.fields.get(&own)?.entity.read(cx).text().to_owned())
    }

    /// The place that has the focus, drawn or not.
    pub(crate) fn focused(&self, window: &Window) -> Option<&Place> {
        self.focuses.focused(window)
    }

    /// The state of the list `key`.
    pub(crate) fn state_of(&self, key: &str) -> Option<ListState> {
        Some(self.lists.get(&list_of(&list_key(key)))?.state.clone())
    }

    /// How many are kept of each: focuses, fields, lists, titles of tabs, scrolls and heights.
    pub(crate) fn counts(&self) -> [usize; 6] {
        [
            self.focuses.count(),
            self.fields.len(),
            self.lists.len(),
            self.strips.len(),
            self.scrolls.len(),
            self.heights.count(),
        ]
    }
}

fn list_key(text: &str) -> NodeKey {
    key(text)
}

fn same(kind: Kind, own: &str) -> Same {
    Arc::new((kind, node(own)))
}

fn text(text: &str) -> Data {
    Data::new(text).unwrap()
}

/// What a field holds goes on from one tree to the next, in whatever place it is; a node of another
/// kind under its key, or none, is another node.
#[test]
fn what_a_tree_leaves_out_is_gone() {
    let own = same(Kind::TextField, "f");
    let of = field("f", "");
    let mut kept = Kept::default();
    kept.follow(&prepared(&of));
    kept.did(&own, Held::Text(text("typed")), 1);
    kept.follow(&prepared(&row("", &[&row("", &[&of])])));
    assert_eq!(kept.text(&own), Some(&text("typed")));
    kept.follow(&prepared(&segmented("f", &["a"], "")));
    assert_eq!(kept.text(&own), None);
    kept.follow(&prepared(&of));
    assert_eq!(kept.text(&own), Some(&text("")));
}

/// Only the first tree of a run is held against what the run hears of; those after it change what
/// they number anew.
#[test]
fn a_run_is_new_with_its_first_tree_alone() {
    let own = same(Kind::TextField, "f");
    let of = field("f", r#""value":"given""#);
    let mut kept = Kept::default();
    kept.follow(&prepared_by(&of, Run::FILE));
    let after = |kept: &mut Kept, run: Run| {
        kept.did(&own, Held::Text(text("typed")), 7);
        kept.follow(&prepared_by(&of, run));
        kept.text(&own).unwrap().raw().to_owned()
    };
    let run = |number: u64, hears_from: u64| Run { number, hears_from };
    assert_eq!(after(&mut kept, Run::FILE), "typed", "the same file");
    assert_eq!(after(&mut kept, run(1, 8)), "given");
    assert_eq!(after(&mut kept, run(1, 8)), "typed", "its second tree");
    assert_eq!(after(&mut kept, run(2, 7)), "typed", "it hears of it");
    assert_eq!(after(&mut kept, run(3, 8)), "given");
}

/// What the fields of an area hold has a limit of its own: a plugin could fill thousands of them, a
/// few in each tree, though no tree holds that much. A field past it is empty.
#[test]
fn what_the_fields_hold_has_a_limit() {
    let fits = TREE_SIZE / (LINE_SIZE + 4_096);
    let fields: Vec<String> = (0..fits + 2).map(|n| field(&format!("f{n}"), "")).collect();
    let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
    let view = row("", &fields);
    let mut kept = Kept::default();
    kept.follow(&prepared(&view));
    for n in 0..fits + 2 {
        let own = same(Kind::TextField, &format!("f{n}"));
        kept.did(&own, Held::Text(text(&"x".repeat(4_096))), 1);
    }
    kept.follow(&prepared_by(&view, RUN));
    let long = |n: usize| {
        let own = same(Kind::TextField, &format!("f{n}"));
        kept.text(&own).unwrap().raw().len()
    };
    assert!((0..fits).all(|n| long(n) == 4_096));
    assert_eq!((long(fits), long(fits + 1)), (0, 0));
}
