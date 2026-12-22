use std::collections::BTreeMap;
use std::sync::Arc;

use super::{Changes, Inline, below, changes, same_view};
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
    assert_eq!(found.relisted, vec![NodeId(2)]);
    let old = new.clone();
    new.toggle(NodeId(2), NodeKind::Directory, &mut disk);
    assert_eq!(changes(&old, &new).folds, vec![(NodeId(2), false)]);
    // A refusal that goes is a change of its folder.
    let old = new.clone();
    disk.0.insert(3, Ok(vec![file(9, "nine")]));
    new.load(NodeId(3), &mut disk);
    assert_eq!(changes(&old, &new).relisted, vec![NodeId(3)]);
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
