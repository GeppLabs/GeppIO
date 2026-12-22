//! A file the application itself replaced on disk (a save, a replacement in the project): the
//! grant holds the new one in the place of the old, under the same id.
//!
//! A held identity changes here and for a file the application renamed (`super::mutation`), and
//! nowhere else. This change asks nothing of the disk and accepts nothing for its path alone:
//! the caller tells what a write of the application's own confirmed, the chain of the file it
//! replaced and the chain of the file it left there, and the grant must hold exactly the first.
//! A file that anything else put at the path is unknown here and stays refused until its folder
//! is listed again.

use geppio_fs::path::native as paths;

use super::DirectoryStore;
use crate::explorer::identity::{FileId, below};

impl DirectoryStore {
    /// The application replaced the file at `path`, whose identity chain was `before`, and the
    /// chain of the file there is now `after`. The file held at that path (in any case) with
    /// that whole chain takes the new file's identity; its id, its name and its folder's
    /// listing stay, so nothing is listed or drawn again. Whether a held file did.
    ///
    /// Nothing changes when no file is held as `before` was (a folder or a blocked entry
    /// included), or when `after` is not one identity in the same folder. It looks at every
    /// held node once, in memory. What is known of the folder's change time stays too: the write
    /// moved the time on the disk, so the grant lists the folder before it writes there next.
    pub fn file_replaced(&mut self, path: &str, before: &str, after: &str) -> bool {
        let Some((old, new)) = in_one_folder(before, after) else {
            return false;
        };
        let held = self.held.files(old).find(|&id| {
            let node = self.held.node(id);
            node.is_some_and(|n| n.chain() == before && paths::same_canonical(n.path(), path))
        });
        held.is_some_and(|id| self.held.identify(id, new))
    }
}

/// The identities of the first objects of `before` and `after`, when what follows each is the
/// same chain, their folder's.
fn in_one_folder(before: &str, after: &str) -> Option<(FileId, FileId)> {
    let (_, folder) = before.split_once('/')?;
    Some((below(before, folder)?, below(after, folder)?))
}
