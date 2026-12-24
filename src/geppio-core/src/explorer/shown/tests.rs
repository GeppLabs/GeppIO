use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::{Changes, Inline, Rows, below, rows, same_view};
use crate::explorer::{
    ExplorerBridge, ExplorerError, ExplorerNode, ExplorerSession, Listed, NodeId, NodeKind,
};

/// A root (1) and the listings of its folders, or their refusals, from memory.
#[derive(Clone)]
struct Disk(BTreeMap<u64, Result<Vec<ExplorerNode>, ExplorerError>>);

fn folder(id: u64, name: &str) -> ExplorerNode {
    ExplorerNode {
        id: NodeId(id),
        name: name.into(),
        kind: NodeKind::Directory,
    }
}

fn file(id: u64, name: &str) -> ExplorerNode {
    ExplorerNode {
        id: NodeId(id),
        name: name.into(),
        kind: NodeKind::File,
    }
}

impl ExplorerBridge for Disk {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        Ok(Some(folder(1, "project")))
    }
    fn list(&mut self, _: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        let listed = self.0.get(&id.0).cloned().unwrap_or(Ok(Vec::new()));
        listed.map(Listed::shared)
    }
    fn release(&mut self, _: NodeId) -> Result<(), ExplorerError> {
        Ok(())
    }
}

fn changes(old: &ExplorerSession, new: &ExplorerSession) -> Changes {
    super::changes(old, new, &HashMap::new())
}

/// The root lists `a` (2), `b` (3) and `empty` (4) and a file; `a` lists two files, `b` is
/// refused.
fn disk() -> Disk {
    Disk(BTreeMap::from([
        (
            1,
            Ok(vec![
                folder(2, "a"),
                folder(3, "b"),
                folder(4, "empty"),
                file(5, "x.txt"),
            ]),
        ),
        (2, Ok(vec![file(6, "one"), file(7, "two")])),
        (3, Err(ExplorerError::Unavailable)),
    ]))
}

fn opened(disk: &mut Disk) -> ExplorerSession {
    let mut session = ExplorerSession::new();
    session.select(disk);
    session
}

#[test]
fn a_folder_shows_its_refusal_or_its_emptiness_first() {
    let mut disk = disk();
    let mut s = opened(&mut disk);
    for id in [2, 3, 4] {
        s.toggle(NodeId(id), NodeKind::Directory, &mut disk);
    }
    let (inline, listed) = below(&s, NodeId(2));
    assert_eq!((inline, listed.len()), (None, 2));
    assert_eq!(
        below(&s, NodeId(3)),
        (Some(Inline::Refused(ExplorerError::Unavailable)), &[][..])
    );
    assert_eq!(below(&s, NodeId(4)), (Some(Inline::Empty), &[][..]));
    // A refusal after a listing keeps the listing below the line.
    disk.0.insert(2, Err(ExplorerError::Stale));
    s.refresh(&mut disk);
    let (inline, listed) = below(&s, NodeId(2));
    assert_eq!(
        (inline, listed.len()),
        (Some(Inline::Refused(ExplorerError::Stale)), 2)
    );
    // A folder never listed shows nothing.
    assert_eq!(below(&s, NodeId(5)), (None, &[][..]));
}

#[test]
fn changes_name_the_folders_folded_and_listed_again() {
    let mut disk = disk();
    let old = opened(&mut disk);
    let mut new = old.clone();
    assert!(same_view(&old, &new) && changes(&old, &new).is_empty());
    // Unfolding `a` lists it: it is a fold, not a listing to read again.
    new.toggle(NodeId(2), NodeKind::Directory, &mut disk);
    assert_eq!(
        changes(&old, &new),
        Changes {
            folds: vec![(NodeId(2), true)],
            relisted: vec![],
        }
    );
    assert!(!same_view(&old, &new));
    // `b` refused, and `a` listed again with another file; then `a` folded.
    let old = new.clone();
    new.toggle(NodeId(3), NodeKind::Directory, &mut disk);
    disk.0.insert(
        2,
        Ok(vec![file(6, "one"), file(7, "two"), file(8, "three")]),
    );
    new.load(NodeId(2), &mut disk);
    let found = changes(&old, &new);
    assert_eq!(found.folds, vec![(NodeId(3), true)]);
    let third = Rows::One {
        gone: None,
        come: Some(2),
    };
    assert_eq!(found.relisted, vec![(NodeId(2), third)]);
    let old = new.clone();
    new.toggle(NodeId(2), NodeKind::Directory, &mut disk);
    assert_eq!(changes(&old, &new).folds, vec![(NodeId(2), false)]);
    // A refusal that goes is a change of its folder: its line goes with it.
    let old = new.clone();
    disk.0.insert(3, Ok(vec![file(9, "nine")]));
    new.load(NodeId(3), &mut disk);
    assert_eq!(changes(&old, &new).relisted, vec![(NodeId(3), Rows::Many)]);
    // So is the first file of a folder that said it was empty.
    new.toggle(NodeId(4), NodeKind::Directory, &mut disk);
    let old = new.clone();
    disk.0.insert(4, Ok(vec![file(10, "ten")]));
    new.load(NodeId(4), &mut disk);
    assert_eq!(changes(&old, &new).relisted, vec![(NodeId(4), Rows::Many)]);
}

/// Changed one by one, a folder moves the rows below it once for each row of its own that comes or
/// goes, and once when it folds or unfolds; one that goes open moves them for its row and its
/// fold, not for the listing that goes with it.
#[test]
fn moves_count_how_often_the_rows_below_move() {
    let mut disk = disk();
    let mut s = opened(&mut disk);
    // Lists folder `id` again as `listed`, or folds or unfolds it.
    let mut moves = |id: u64, listed: Option<Vec<ExplorerNode>>| {
        let old = s.clone();
        if let Some(listed) = listed {
            disk.0.insert(id, Ok(listed));
            s.load(NodeId(id), &mut disk);
        } else {
            s.toggle(NodeId(id), NodeKind::Directory, &mut disk);
        }
        changes(&old, &s).moves()
    };
    let (one, two, three) = (file(6, "one"), file(7, "two"), file(8, "three"));
    assert_eq!(moves(2, None), 1, "unfolded");
    let grown = vec![one.clone(), two, three.clone()];
    assert_eq!(moves(2, Some(grown)), 1, "a file more");
    let renamed = vec![one.clone(), three.clone(), file(7, "zz")];
    assert_eq!(moves(2, Some(renamed)), 2, "a file renamed");
    assert_eq!(moves(2, Some(vec![three, one])), 1, "read again whole");
    let without = vec![folder(3, "b"), folder(4, "empty"), file(5, "x.txt")];
    assert_eq!(moves(1, Some(without)), 2, "gone, while unfolded");
}

/// `before` with the row `gone` out and then the row `after` has at `come` put there; nothing
/// when one of them cannot be done.
fn applied(
    before: &[ExplorerNode],
    after: &[ExplorerNode],
    (gone, come): (Option<NodeId>, Option<usize>),
) -> Option<Vec<ExplorerNode>> {
    let mut rows = before.to_vec();
    if let Some(gone) = gone {
        rows.remove(rows.iter().position(|node| node.id == gone)?);
    }
    if let Some(come) = come {
        if come > rows.len() {
            return None;
        }
        rows.insert(come, after[come].clone());
    }
    Some(rows)
}

/// Every pair of listings of up to four entries, one of which may have either of two names: the
/// answer is one row exactly when one row taken out, put in or both makes the second listing of
/// the first, and then it does.
#[test]
fn one_row_in_out_or_moved_is_told_from_any_other_change() {
    let nodes = [
        file(10, "a"),
        file(10, "renamed"),
        file(11, "b"),
        file(12, "c"),
        file(13, "d"),
    ];
    let mut listings: Vec<Vec<ExplorerNode>> = vec![Vec::new()];
    let mut grown = 0;
    while grown < listings.len() {
        let listing = listings[grown].clone();
        for node in &nodes {
            if listing.iter().all(|held| held.id != node.id) {
                let mut longer = listing.clone();
                longer.push(node.clone());
                listings.push(longer);
            }
        }
        grown += 1;
    }
    assert_eq!(listings.len(), 114);
    let mut found = [0; 2];
    for before in &listings {
        for after in listings.iter().filter(|after| *after != before) {
            let out = before.iter().map(|node| Some(node.id)).chain([None]);
            let one = out
                .flat_map(|gone| {
                    (0..after.len())
                        .map(Some)
                        .chain([None])
                        .map(move |c| (gone, c))
                })
                .any(|one| applied(before, after, one).as_ref() == Some(after));
            match rows(before, after) {
                Rows::One { gone, come } => {
                    assert!(gone.is_some() || come.is_some());
                    let made = applied(before, after, (gone, come));
                    assert_eq!(made.as_ref(), Some(after), "{before:?}");
                    found[0] += 1;
                }
                Rows::Many => {
                    assert!(!one, "{before:?} to {after:?} is one row");
                    found[1] += 1;
                }
            }
        }
    }
    assert!(found[0] > 0 && found[1] > 0);
}

#[test]
fn an_equal_listing_keeps_the_one_held() {
    let mut disk = disk();
    let mut s = opened(&mut disk);
    s.toggle(NodeId(2), NodeKind::Directory, &mut disk);
    let before = s.clone();
    // Listed again with the same entries: the copy is shared, nothing changed.
    s.refresh(&mut disk);
    let (_, held) = below(&before, NodeId(2));
    let (_, now) = below(&s, NodeId(2));
    assert!(std::ptr::eq(held, now), "the same listing is kept");
    assert!(changes(&before, &s).is_empty());
    assert!(same_view(&before, &s));
}
