//! A file the application itself replaced on disk (a save, a replacement in the project): the
//! grant holds the new one in the place of the old, under the same id.
//!
//! A held identity changes here and for a file the application renamed (`super::mutation`), and
//! nowhere else. This change asks nothing of the disk and accepts nothing for its path alone:
//! the caller tells what a write of the application's own confirmed, the chain of the file it
//! replaced and the chain of the file it left there, and the grant must hold exactly the first.
//! A file that anything else put at the path is unknown here and stays refused until its folder
//! is listed again.

use super::DirectoryStore;
use crate::explorer::identity::{FileId, below};

impl DirectoryStore {
    /// The application replaced the file at `path`, whose identity chain was `before`, and the
    /// chain of the file there is now `after`. The file held at that path (in any case) with
    /// that whole chain takes the new file's identity; its id, its name and its folder's
    /// listing stay, so nothing is listed or drawn again. Whether a held file did.
    ///
    /// Nothing changes when no file is held as `before` was (also when a folder, or an entry that
    /// nothing can be done with, is there), or when `after` is not one identity in the same
    /// folder. It looks, in memory, at the folders on the way to the file. What is known of the
    /// folder's change time stays too:
    /// the write moved the time on the disk, so the grant lists the folder before it writes there
    /// next.
    pub fn file_replaced(&mut self, path: &str, before: &str, after: &str) -> bool {
        let Some(new) = in_one_folder(before, after) else {
            return false;
        };
        let mut looked = 0;
        let held = self.held.file(path, before, &mut looked);
        self.visit(looked);
        held.is_some_and(|id| self.held.identify(id, new))
    }
}

/// The identity of the first object of `after`, when what follows it is the same chain that
/// follows the first of `before`, their folder's.
fn in_one_folder(before: &str, after: &str) -> Option<FileId> {
    let (_, folder) = before.split_once('/')?;
    below(after, folder)
}
