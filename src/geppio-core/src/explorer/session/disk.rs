//! The session follows the disk: the folders whose entries show, and what a look at one of them
//! changes here ([`DirectoryStore::look`](crate::explorer::DirectoryStore::look)). The grant took
//! the answer first, so the two hold the same listing. Nothing here touches the messages of what
//! the person asked, the focus, or what is unfolded unless it went.

use std::collections::HashMap;

use geppio_fs::path::native::SEPARATOR;

use super::ExplorerSession;
use crate::explorer::NodeId;
use crate::explorer::limits::ExplorerError;
use crate::explorer::store::{Relisted, SameAs};

impl ExplorerSession {
    /// The folders whose entries are rows, or would be if they had any: each unfolded folder that
    /// is a row, with its path below the root, which is empty for the root itself.
    pub fn followed(&self) -> HashMap<NodeId, String> {
        let mut followed: HashMap<NodeId, String> = HashMap::new();
        // An id is issued for an entry of a folder that has one already, so a folder comes before
        // everything below it.
        for id in self.expanded() {
            let path = if self.root().is_some_and(|root| root.id == id) {
                String::new()
            } else {
                let place = self.placed(id);
                let above = place.and_then(|(folder, node)| Some((followed.get(&folder)?, node)));
                let Some((above, node)) = above else {
                    continue;
                };
                let mut path = String::with_capacity(above.len() + 1 + node.name.len());
                path.push_str(above);
                if !above.is_empty() {
                    path.push(SEPARATOR);
                }
                path.push_str(&node.name);
                path
            };
            followed.insert(id, path);
        }
        followed
    }

    /// A folder holds something else than it did, and the grant took its listing: it takes the
    /// place of the one before, and the folder is refused no more. What was known of an entry that
    /// went goes with it; only the open file's mark goes on, with the file that took its name.
    pub fn relisted(&mut self, relisted: &Relisted) {
        let id = relisted.folder;
        self.errors.remove(&id);
        if self.shows_children_of(id) {
            self.revision += 1;
        }
        let marked = self.active;
        self.relist(id, relisted.listing.clone());
        if self.active.is_none()
            && let Some((now, SameAs::Name)) = marked.and_then(|id| relisted.now(id))
        {
            self.active = Some(now);
        }
    }

    /// Folder `id` holds what it did, and could be read. Whether it was refused until now.
    pub fn readable(&mut self, id: NodeId) -> bool {
        self.errors.remove(&id).is_some()
    }

    /// Folder `id` could not be listed: it says why, above the listing it had. Whether it did not
    /// say that already.
    pub fn refused(&mut self, id: NodeId, error: ExplorerError) -> bool {
        self.errors.insert(id, error) != Some(error)
    }
}
