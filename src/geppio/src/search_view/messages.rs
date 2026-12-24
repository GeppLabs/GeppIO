//! What the search panel tells of its search: its line, why the text of a field is not taken, and
//! why a result did not open.
use geppio_core::search::{self, Status, texts, valid_query};

use super::{Field, SearchUi};
use crate::i18n::{Msg, Text};
use crate::said::Notice;
use crate::workbench::Workbench;

impl SearchUi {
    /// Whether a search runs, or is ending because the person canceled it.
    pub(super) fn searching(&self) -> bool {
        matches!(
            self.status,
            Status::Starting | Status::Running | Status::Canceling
        )
    }

    /// The status line: the search as it was submitted, its state and what it found.
    pub(super) fn line(&self) -> Option<Text> {
        let page = self.page.as_ref();
        let found = page.map(|p| (p.found, p.files, p.skipped, p.reason));
        let line = || search::status_line(self.status, &self.submitted, found);
        (!self.submitted.is_empty()).then(line)
    }

    /// Why the text of a field is not taken, which shows beside the field.
    pub(super) fn invalid(&self, which: Field) -> Option<Msg> {
        let query = &self.query;
        match which {
            Field::Query if query.is_empty() || valid_query(query) => None,
            Field::Query => Some(texts::QUERY_INVALID),
            Field::Path | Field::Extensions if self.filters.valid() => None,
            Field::Path | Field::Extensions => Some(texts::FILTERS_INVALID),
            Field::Replacement => None,
        }
    }
}

impl Workbench {
    /// A result did not open for the reason `message`: the editor's line says it, and the search,
    /// while its results are `current`, shows it too.
    pub(super) fn search_open_refused(&mut self, message: Msg, current: bool) {
        self.documents.notice = Some(Notice::refused(message));
        if current {
            self.search.feedback = Some(Notice::shown(message));
        }
    }
}
