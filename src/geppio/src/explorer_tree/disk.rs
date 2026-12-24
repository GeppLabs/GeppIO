//! The tree follows what another program changed in the folders that show. Nobody asked for it,
//! so nothing scrolls, nothing folds but what went, and the host hears nothing.
//!
//! The list keeps the first row in view in its place while rows come and go above it. The cursor
//! is what this module is about: when its row goes, the component takes it to the folder's row
//! and scrolls there, as it should after a person's own operation. Here the cursor moves
//! **before** the rows do, to a row that stays, and after them to the row that stands for the one
//! that went, when there is one ([`Relisted::now`]).

use std::collections::HashMap;

use geppio_core::explorer::shown::Rows;
use geppio_core::explorer::{ExplorerSession, NodeId, Relisted};
use geppui::RowKey;

use super::ExplorerTree;
use super::source::{What, key, node_of, owner};
use crate::explorer_took::Part;

impl ExplorerTree {
    /// Follows `session`, where the folders in `relisted` have other entries than they had.
    pub(crate) fn follow_disk(&mut self, session: &ExplorerSession, relisted: &[Relisted]) {
        let source = self.source.clone();
        source.took.time(Part::Change, || {
            let heir = self.step_aside(session, relisted);
            // The looks compared the listings already, off this thread. One of them may have gone
            // with a folder above it.
            let held = |one: &&Relisted| session.children(one.folder).is_some();
            let known = relisted.iter().filter(held);
            let known: HashMap<NodeId, Rows> = known.map(|one| (one.folder, one.rows)).collect();
            self.follow(session, None, None, &known);
            if let Some(id) = heir {
                self.put_cursor(id);
            }
        });
    }

    /// Puts the cursor on `id`'s row, if it has one, with no scroll.
    fn put_cursor(&self, id: NodeId) {
        if let Some(index) = self.state.index_of(key(id)) {
            self.state.list().set_cursor(index, key(id));
        }
    }

    /// When the cursor's row is about to go, takes the cursor to the one that comes to its place:
    /// the next row that stays, else the one before. Returns the entry that stands for the one
    /// it was on, if one does: its row comes with the change.
    fn step_aside(&self, session: &ExplorerSession, relisted: &[Relisted]) -> Option<NodeId> {
        let (row, _) = self.state.list().cursor()?;
        let id = owner(row);
        if session.node(id).is_some() {
            // The line that said why a folder was refused goes when it is refused no more.
            if node_of(row).is_none() && session.error_of(id).is_none() {
                self.put_cursor(id);
            }
            return None;
        }
        let at = self.state.index_of(row)?;
        let (_, level) = self.state.row(at)?;
        let (gone, folder, above) = self.went(id, session)?;
        // A folder's line is a level below the folder.
        let top = level.checked_sub(above + usize::from(node_of(row).is_none()))?;
        let next = self.next_that_stays(at, top, session)?;
        let (row, _) = self.state.row(next)?;
        self.state.list().set_cursor(next, row);
        let relisted = relisted.iter().find(|one| one.folder == folder)?;
        relisted.now(gone).map(|(id, _)| id)
    }

    /// The entry that `id` went with, which is `id` itself or a folder above it, the folder that
    /// had it, which stays, and how many levels above `id` it was.
    fn went(&self, id: NodeId, session: &ExplorerSession) -> Option<(NodeId, NodeId, usize)> {
        let before = self.source.session.borrow();
        let (mut gone, mut above) = (id, 0);
        let mut folder = before.parent(gone)?;
        while session.node(folder).is_none() {
            (gone, above) = (folder, above + 1);
            folder = before.parent(gone)?;
        }
        Some((gone, folder, above))
    }

    /// The row next to the one at `at`, which goes with an entry at level `top`, that stays: one
    /// after it, else one before it. What is below an entry that goes is not asked about.
    fn next_that_stays(&self, at: usize, top: usize, session: &ExplorerSession) -> Option<usize> {
        let stays = |row: RowKey| {
            self.source.count(What::Aside, 1);
            node_of(row).is_some_and(|id| session.node(id).is_some())
        };
        let mut going = top;
        let after = (at + 1..self.state.shown()).find(|&next| match self.state.row(next) {
            Some((row, level)) if level <= going => {
                going = level;
                stays(row)
            }
            _ => false,
        });
        after.or_else(|| {
            let is_top = |&row: &usize| self.state.row(row).is_some_and(|(_, it)| it <= top);
            let first = (0..=at).rev().find(is_top)?;
            let stays = |&row: &usize| self.state.row(row).is_some_and(|(row, _)| stays(row));
            (0..first).rev().find(stays)
        })
    }
}
