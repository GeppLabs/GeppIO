//! One child added under a node or taken away ([`TreeState::insert_child`],
//! [`TreeState::remove_child`]): the host is asked about that child alone (nothing for one
//! taken away), the rows and every sibling's place are those a tree built afresh shows, a
//! cursor on rows that went moves to the parent; the same questions at 1,010 rows as at
//! 101,000.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::{TreeHierarchy, TreeState};
use crate::list::RowKey;

/// A key no listed node has: a line the host shows first under a node.
const LINE: RowKey = 1 << 40;

/// A hierarchy of explicit child lists: roots `1..=roots`, each with `each` children, the
/// child `i` of root `r` being `r * 1_000_000 + i`. It counts the questions.
struct Lists {
    children: RefCell<HashMap<Option<RowKey>, Vec<RowKey>>>,
    asked: Cell<usize>,
}

impl Lists {
    fn new(roots: u64, each: u64) -> Self {
        let mut children = HashMap::new();
        children.insert(None, (1..=roots).collect());
        for root in 1..=roots {
            let listed = (0..each).map(|i| root * 1_000_000 + i).collect();
            children.insert(Some(root), listed);
        }
        Self {
            children: RefCell::new(children),
            asked: Cell::new(0),
        }
    }

    fn taken(&self) -> usize {
        self.asked.replace(0)
    }

    fn edit(&self, parent: Option<RowKey>, f: impl FnOnce(&mut Vec<RowKey>)) {
        f(self.children.borrow_mut().entry(parent).or_default());
    }

    fn ask(&self) {
        self.asked.set(self.asked.get() + 1);
    }
}

impl TreeHierarchy for Lists {
    fn children(&self, parent: Option<RowKey>) -> usize {
        self.ask();
        self.children.borrow().get(&parent).map_or(0, Vec::len)
    }
    fn child(&self, parent: Option<RowKey>, index: usize) -> RowKey {
        self.ask();
        let children = self.children.borrow();
        children
            .get(&parent)
            .and_then(|listed| listed.get(index).copied())
            .unwrap_or(RowKey::MAX)
    }
    fn has_children(&self, node: RowKey) -> bool {
        self.ask();
        self.children
            .borrow()
            .get(&Some(node))
            .is_some_and(|listed| !listed.is_empty())
    }
}

/// Each shown row: its key, depth, place among its siblings and their number, and whether
/// it shows children.
type Row = (RowKey, usize, Option<(usize, usize)>, Option<bool>);

fn rows(state: &TreeState) -> Vec<Row> {
    (0..state.shown())
        .filter_map(|i| {
            let (key, depth) = state.row(i)?;
            let shown = state.accessibility(i);
            Some((key, depth, shown.position, shown.expanded))
        })
        .collect()
}

/// The rows a tree built afresh over `lists`, with the same nodes unfolded, shows.
fn fresh(lists: &Lists, unfolded: &[RowKey]) -> Vec<Row> {
    let state = TreeState::new(20.0);
    state.mark_expanded(unfolded.iter().copied());
    state.build(lists);
    lists.taken();
    rows(&state)
}

/// The questions of each change over `roots` roots of 100 children, all but the first
/// unfolded.
fn changes(roots: u64) -> Vec<usize> {
    let lists = Lists::new(roots, 100);
    let unfolded: Vec<RowKey> = (2..=roots).collect();
    let state = TreeState::new(20.0);
    state.mark_expanded(unfolded.iter().copied());
    state.build(&lists);
    lists.taken();
    let mut asked = Vec::new();
    let mut check = |state: &TreeState, lists: &Lists, what: &str| {
        asked.push(lists.taken());
        assert_eq!(rows(state), fresh(lists, &unfolded), "{what}");
    };
    // A line first under root 2, then under the last root, at the bottom.
    for root in [2, roots] {
        lists.edit(Some(root), |listed| listed.insert(0, LINE + root));
        assert!(state.insert_child(Some(root), 0, &lists));
        check(&state, &lists, "a line first under an open root");
    }
    // A child in the middle of root 3's, and a root at the top level, second.
    lists.edit(Some(3), |listed| listed.insert(50, LINE + 3));
    assert!(state.insert_child(Some(3), 50, &lists));
    check(&state, &lists, "a child in the middle");
    lists.edit(None, |listed| listed.insert(1, LINE));
    assert!(state.insert_child(None, 1, &lists));
    check(&state, &lists, "a root, second");
    // The folded root 1: whether it has children, nothing else.
    lists.edit(Some(1), |listed| listed.insert(0, LINE + 1));
    assert!(!state.insert_child(Some(1), 0, &lists));
    check(&state, &lists, "under a folded root");
    // Taken away: nothing asked. The cursor on the last root's line goes to that root.
    let at = state.index_of(LINE + roots).expect("the line is shown");
    state.list().select(at, LINE + roots);
    for (parent, key) in [
        (Some(roots), LINE + roots),
        (Some(2), LINE + 2),
        (None, LINE),
    ] {
        lists.edit(parent, |listed| listed.retain(|k| *k != key));
        assert!(state.remove_child(parent, key, &lists));
        check(&state, &lists, "a child taken away");
        if key == LINE + roots {
            let root = state.index_of(roots);
            assert_eq!(
                state.list().cursor(),
                root.map(|index| (roots, index)),
                "the cursor went to the parent"
            );
        }
    }
    // Taken away under the folded root 1: whether it has children, nothing else.
    lists.edit(Some(1), |listed| listed.retain(|k| *k != LINE + 1));
    assert!(!state.remove_child(Some(1), LINE + 1, &lists));
    check(&state, &lists, "under a folded root");
    // A key that is not that parent's child, or not shown: nothing changes, nothing asked.
    assert!(!state.remove_child(Some(2), 3 * 1_000_000, &lists));
    assert!(!state.remove_child(Some(2), LINE + 2, &lists));
    assert_eq!(lists.taken(), 0);
    asked
}

#[test]
fn adding_or_taking_away_one_child_asks_about_it_alone() {
    // 100,901 rows.
    let large = changes(1000);
    // A child added: its key and whether it has children; a folded parent: whether it has
    // children; one taken away: nothing.
    assert_eq!(large, vec![2, 2, 2, 2, 1, 0, 0, 0, 1]);
    // 911 rows.
    assert_eq!(large, changes(10), "the same at 911 rows as at 100,901");
}

#[test]
fn the_last_child_taken_away_leaves_its_parent_without_children() {
    let lists = Lists::new(2, 0);
    let state = TreeState::new(20.0);
    state.mark_expanded([1]);
    state.build(&lists);
    lists.edit(Some(1), |listed| listed.push(LINE));
    // Root 1 had no children: it is recorded unfolded, so the line shows under it.
    assert!(state.insert_child(Some(1), 0, &lists));
    assert_eq!(rows(&state), fresh(&lists, &[1]));
    lists.edit(Some(1), Vec::clear);
    assert!(state.remove_child(Some(1), LINE, &lists));
    assert_eq!(rows(&state), fresh(&lists, &[1]));
    // Folded, root 2 loses its only child: its triangle goes, read once.
    lists.edit(Some(2), |listed| listed.push(LINE + 2));
    assert!(state.replace_children(Some(2), &lists));
    lists.taken();
    lists.edit(Some(2), Vec::clear);
    assert!(state.remove_child(Some(2), LINE + 2, &lists));
    assert_eq!(lists.taken(), 1);
    assert_eq!(rows(&state), fresh(&lists, &[1]));
}

#[test]
fn a_child_whose_key_a_sibling_has_changes_nothing() {
    let lists = Lists::new(3, 10);
    let state = TreeState::new(20.0);
    state.mark_expanded([2]);
    state.build(&lists);
    let before = rows(&state);
    // The host lists root 2's eighth child twice, the new one sixth: the pass has moved the
    // places of the children it met before it finds the key, and takes that back.
    lists.edit(Some(2), |listed| listed.insert(5, 2_000_007));
    assert!(!state.insert_child(Some(2), 5, &lists));
    assert_eq!(rows(&state), before, "every place as it was");
    // A root's key at the top level again.
    lists.edit(None, |listed| listed.push(1));
    assert!(!state.insert_child(None, 3, &lists));
    assert_eq!(rows(&state), before);
}

#[test]
fn a_parent_recorded_unfolded_whose_rows_were_never_built_is_read_whole() {
    let lists = Lists::new(3, 10);
    let state = TreeState::new(20.0);
    state.build(&lists);
    // Root 2 is recorded unfolded, its rows not inserted; then the host adds a child.
    state.mark_expanded([2]);
    lists.edit(Some(2), |listed| listed.insert(0, LINE));
    lists.taken();
    assert!(state.insert_child(Some(2), 0, &lists));
    // Whether it has children, their number, then each child and whether it has children.
    assert_eq!(lists.taken(), 2 + 2 * 11);
    assert_eq!(rows(&state), fresh(&lists, &[2]), "all its children show");
}
