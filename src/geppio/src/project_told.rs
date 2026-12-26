//! What the window's project says ([`Told`]), told to the parts of the window: always from here,
//! and in one order.
use geppio_app_core::project::{Project, Told};
use gpui::Context;

use crate::document_fs::Evidence;
use crate::workbench::Workbench;

/// For who waits for its grant ([`geppio_app_core::project::wait`]).
impl AsMut<Project> for Workbench {
    fn as_mut(&mut self) -> &mut Project {
        &mut self.project
    }
}

impl Workbench {
    pub(crate) fn project_told(&mut self, told: Told, cx: &mut Context<Self>) {
        let (mutation, disk) = match told {
            Told::Settled { mutation, disk } => (mutation, disk),
            Told::DiskChanged(disk) => return self.git_sync(disk, cx),
        };
        // A finished write unlocks the editors.
        self.document_sync_editing(cx);
        // A new root, a refresh or a write: the Git status follows.
        self.git_sync(disk, cx);
        // A new root or a write revokes the search results and closes Quick Open.
        self.search_sync(mutation, cx);
        self.quick_open_sync(mutation, cx);
        // A new or restored root reads its reports once; a read that waited goes ahead.
        self.tools_sync(cx);
        cx.notify();
    }

    /// A confirmed write left the file `now` on the disk, in the place of the one whose
    /// identity chain was `before` (`None`: there was none, or none the write knew): the
    /// Explorer's grant hears of it, and Git is asked about it.
    pub(crate) fn file_written(
        &mut self,
        before: Option<&str>,
        now: &Evidence,
        cx: &mut Context<Self>,
    ) {
        let told = self.project.file_written(&now.path, before, &now.chain);
        self.project_told(told, cx);
    }
}
