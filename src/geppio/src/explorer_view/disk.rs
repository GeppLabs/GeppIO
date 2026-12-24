//! The Explorer shows what looks found on the disk, which the grant holds by then
//! ([`ExplorerUi::adopt`]).

use geppio_core::explorer::{ExplorerError, NodeId, Relisted, SameAs};

use super::ExplorerUi;
use crate::explorer_took::Part;

/// What looks found that the Explorer shows.
#[derive(Default)]
pub(crate) struct Findings {
    pub relisted: Vec<Relisted>,
    /// The folders that hold what they did, and could be read.
    pub readable: Vec<NodeId>,
    /// The folders that cannot be listed, and why.
    pub refused: Vec<(NodeId, ExplorerError)>,
}

impl ExplorerUi {
    /// The Explorer shows what looks `found`. Nobody asked for it, so nothing of it is said: a
    /// folder that is refused says why in its own rows. The name form goes on with the entry that
    /// has the name it was opened for; when there is none, its submission says so. Returns whether
    /// anything shows otherwise.
    pub(crate) fn follow_disk(&mut self, found: Findings) -> bool {
        let mut changed = !found.relisted.is_empty();
        self.tree.took().time(Part::Found, || {
            for relisted in &found.relisted {
                self.session.relisted(relisted);
                if let Some(form) = self.form.as_mut()
                    && let Some((now, SameAs::Name)) = relisted.now(form.node)
                {
                    form.node = now;
                }
            }
        });
        for id in found.readable {
            changed |= self.session.readable(id);
        }
        for (id, error) in found.refused {
            changed |= self.session.refused(id, error);
        }
        if changed {
            self.tree.follow_disk(&self.session, &found.relisted);
            self.tree.drop_later(found.relisted);
        }
        changed
    }
}
