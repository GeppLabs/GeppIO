//! "Reload from disk": the person's own act, after a question when the draft would go.
//!
//! The file is read again through the document's own folders ([`document_fs::reload`]). A
//! program may have deleted a folder of the open project and made it again, as Git does when it
//! changes the branch: the document then knows folders that are gone. Its file is resolved again
//! as a first open from the project does, through the project's grant, and only for the same
//! names inside the same open project ([`Inside`]). The person's reload is the only way to that:
//! nothing takes a text from another folder by itself. A file outside the open project keeps its
//! folders.
use geppio_app_core::questions::ask;
use geppio_core::document::codec::{Decoded, DocumentError};
use geppio_core::document::dialogs;
use geppio_core::document::registry::DocumentId;
use geppio_core::explorer::{NodeId, RootGrant};
use geppio_core::search::inside_git;
use gpui::Context;

use crate::document_follow::gone;
use crate::document_fs::{self, Evidence};
use crate::search_fs::root_of;
use crate::workbench::Workbench;

/// The place of a document in the open project: what may resolve its file again.
struct Inside {
    grant: RootGrant,
    root: NodeId,
    /// The file's names below the project's folder.
    names: Vec<String>,
}

impl Inside {
    /// The project's folder with its identity chain, while `path` is the same place in it.
    fn folder(&self, path: &str) -> Option<(String, String)> {
        let (folder, chain) = root_of(&self.grant, self.root)?;
        let names = document_fs::names_below(&folder, path)?;
        (names == self.names && !inside_git(path)).then_some((folder, chain))
    }

    /// Reads the file at `path` as a first open does: no link on the way, plain folders up to
    /// the project's own one, two reads that agree, and the project's folder the same after
    /// them. Blocks.
    fn read(&self, path: &str) -> Result<(Evidence, Decoded), DocumentError> {
        let project = self.folder(path).ok_or(DocumentError::Conflict)?;
        let (now, decoded) = document_fs::read(path)?;
        // The chain has the file first, then each folder above it.
        let depth = self.names.len();
        let above = now.chain.splitn(depth + 1, '/').nth(depth);
        let inside = above == Some(project.1.as_str());
        let (again, _) = document_fs::read(path)?;
        if !inside || again != now || self.folder(path) != Some(project) {
            return Err(DocumentError::Conflict);
        }
        Ok((now, decoded))
    }
}

/// Reads the file of `known` again: through its folders, else through its place in the open
/// project, if it has one. Blocks.
fn read_from_disk(
    known: &Evidence,
    inside: Option<&Inside>,
) -> Result<(Evidence, Decoded), DocumentError> {
    match (document_fs::reload(known), inside) {
        (Err(DocumentError::Conflict), Some(inside)) => inside.read(&known.path),
        // The tab says what to do then, as when it finds the deletion by itself.
        (Err(DocumentError::Unavailable), _) if gone(&known.path) => Err(DocumentError::Missing),
        (read, _) => read,
    }
}

impl Workbench {
    /// "Reload from disk": reads the session's file again. A changed draft goes only after the
    /// native question, whose default is Cancel. The editor's history restarts when the text
    /// changes; every view keeps its selection and scroll where they still fit.
    pub(crate) fn document_reload(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.documents.current_id() else {
            return;
        };
        let Some(known) = self.documents.evidence.get(&id).cloned() else {
            return;
        };
        if self.documents_disabled() {
            return;
        }
        let dirty = self.documents.registry.get(id).is_some_and(|d| d.dirty());
        let owner = geppio_platform::active_window();
        let (captured, resolved) = self.document_resolving(&[id]);
        self.document_begin(cx);
        cx.spawn(async move |this, cx| {
            if dirty && ask(cx, owner, dialogs::reload()).await != 1 {
                let _ = this.update(cx, |this, cx| this.document_end(cx));
                return;
            }
            let Ok(inside) = this.update(cx, |this, _| this.document_inside(id)) else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move { read_from_disk(&known, inside.as_ref()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok((evidence, decoded)) => {
                        this.document_reloaded(id, evidence, decoded, cx);
                        this.recovery_retire(vec![id], captured, resolved, cx);
                        this.documents_changed(cx);
                    }
                    Err(code) => this.document_file_failed(id, code, cx),
                }
                this.document_end(cx);
            });
        })
        .detach();
    }

    /// The place of the document `id` in the open project: none for a file outside it, and
    /// while an operation of the Explorer holds the project's grant.
    fn document_inside(&self, id: DocumentId) -> Option<Inside> {
        let place = self.documents.registry.get(id)?.location.as_ref()?;
        let (root, grant) = self.explorer.terminal_grant()??;
        (place.root == root.0).then(|| Inside {
            grant,
            root,
            names: place.names.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
