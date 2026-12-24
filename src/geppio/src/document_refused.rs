//! What a tab says when an operation on its document was refused or failed: in the tab, the status
//! bar and the feedback line. A refusal about the document's own file is also told to the rules
//! that follow that file ([`crate::document_follow`]); one about another path, or about the text
//! of the tab, is not.
use geppio_core::document::codec::DocumentError;
use geppio_core::document::registry::{self, DocumentId};
use gpui::Context;

use crate::said::Notice;
use crate::workbench::Workbench;

impl Workbench {
    /// A refused or failed operation on `id`: its error, and the notice (named when it is not
    /// the session's document).
    pub(crate) fn document_failed(
        &mut self,
        id: DocumentId,
        code: DocumentError,
        cx: &mut Context<Self>,
    ) {
        let message = code.message();
        self.documents.registry.set_error(id, code, message);
        self.disk_unsaid(id);
        if code == DocumentError::Unconfirmed {
            self.documents.disk_version += 1;
        }
        let label = self
            .documents
            .registry
            .get(id)
            .map(|d| d.label.clone())
            .unwrap_or_default();
        let text = if self.documents.current_id() == Some(id) {
            message.into()
        } else {
            registry::named_error(&label, message)
        };
        self.documents.notice = Some(Notice::refused(text));
        self.documents_changed(cx);
        cx.notify();
    }

    /// The same, about the document's own file. A tab that says that its file is gone goes on
    /// saying it, and what to do then, when an operation does not find the file either.
    pub(crate) fn document_file_failed(
        &mut self,
        id: DocumentId,
        code: DocumentError,
        cx: &mut Context<Self>,
    ) {
        use DocumentError::{Missing, Unavailable};
        let gone = self
            .documents
            .registry
            .get(id)
            .is_some_and(|d| d.code == Some(Missing));
        let code = if gone && code == Unavailable {
            Missing
        } else {
            code
        };
        self.document_failed(id, code, cx);
        self.disk_refused(id, code, cx);
    }

    /// The same for "Save as", whose path is the document's `own` one or another.
    pub(crate) fn document_save_failed(
        &mut self,
        id: DocumentId,
        own: bool,
        code: DocumentError,
        cx: &mut Context<Self>,
    ) {
        if own {
            self.document_file_failed(id, code, cx);
        } else {
            self.document_failed(id, code, cx);
        }
    }
}
