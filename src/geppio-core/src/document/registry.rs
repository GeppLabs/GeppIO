//! The window's open documents: the `DocumentStore` registry without its file
//! authority (paths and disk witnesses stay with the host) joined with the drafts
//! `EditorSession` keeps. Pure state: the host performs every disk operation and reports
//! the outcome here.
//!
//! - At most [`SESSION_COUNT`] documents; files open while their bytes and the other files'
//!   fit [`SESSION_BYTES`] ([`admits_document`]).
//! - Tabs follow the opening order; a new or opened document becomes active. Closing the
//!   active one selects the previous tab, else the next.
//! - Untitled documents are named by [`untitled_name`] with a counter that never repeats
//!   (the host renders the name once, at creation); a recovered copy reopens untitled under
//!   its own name without advancing it.
//! - Every confirmed disk state (open, save, reload, rename) gets a new revision, which the
//!   draft recovery binds copies to (`DocumentSnapshot.revision`).
//! - A draft edit is accepted only within the draft limits ([`accepts_draft`]); an exact
//!   proposal whose LF model equals the disk text becomes the disk text, so returning to it
//!   is clean ([`restore_disk_text`]).
use geppio_i18n::{Msg, Text, TextArg};

use super::codec::DocumentError;
use super::language::{DocumentLanguage, document_language};
use super::session::{
    DRAFT_REFUSED, accepts_draft, admits_document, admits_untitled, draft_bytes, untitled_name,
};

pub use super::{SESSION_BYTES, SESSION_COUNT};

/// A document's opaque identity in this window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(pub u64);

/// Where a document's file lies, as the editor's title shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// No destination yet.
    Untitled,
    /// Inside the open project.
    Project,
    /// Anywhere else (a loose file, or a file of a project that is no longer open).
    Standalone,
}

impl Scope {
    pub fn label(self) -> Msg {
        match self {
            Self::Untitled => Msg::DocumentsScopeUntitled,
            Self::Project => Msg::DocumentsScopeProject,
            Self::Standalone => Msg::DocumentsScopeStandalone,
        }
    }
    /// The trace's key.
    pub fn key(self) -> &'static str {
        match self {
            Self::Untitled => "untitled",
            Self::Project => "project",
            Self::Standalone => "standalone",
        }
    }
}

/// A file's place below a project root: the host's opaque root id and the names from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub root: u64,
    pub names: Vec<String>,
}

/// One open document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub id: DocumentId,
    /// The tab name (the file name, or the untitled name rendered at creation).
    pub name: String,
    /// `parent/name` (the tab's tooltip without a project location).
    pub label: String,
    /// Changes with every confirmed disk state (`DocumentSnapshot.revision`).
    pub revision: u64,
    pub untitled: bool,
    pub location: Option<Location>,
    /// The confirmed exact text on disk (empty for an untitled document).
    pub disk: String,
    pub bom: bool,
    /// The exact draft.
    pub draft: String,
    /// The session-only language choice; `None` follows the name.
    pub language: Option<DocumentLanguage>,
    /// The document's last error and its code.
    pub error: Option<Text>,
    pub code: Option<DocumentError>,
    /// An outcome could not be confirmed (an unconfirmed save, rename or replacement): the
    /// file may now hold other bytes or lie at another path. Sticky: set by every
    /// `Unconfirmed` error, kept by later errors and confirmed saves or renames, cleared only
    /// by a confirmed reload or by closing the tab. While it is set the document's file may
    /// not be saved over and no project replacement binds any file.
    pub uncertain: bool,
}

impl Document {
    /// The draft differs from the confirmed disk text.
    pub fn dirty(&self) -> bool {
        self.draft != self.disk
    }
    /// The language shown: the choice, else the name's.
    pub fn language(&self) -> DocumentLanguage {
        self.language
            .unwrap_or_else(|| document_language(&self.name))
    }
    /// Bytes the draft takes on disk.
    pub fn draft_bytes(&self) -> usize {
        draft_bytes(&self.draft, self.bom)
    }
    /// The tab's tooltip: the project-relative path, else the label, then the error in the words
    /// that `say` gives it.
    pub fn title(&self, say: impl FnOnce(Text) -> Text) -> TextArg {
        let base = self
            .location
            .as_ref()
            .map(|l| l.names.join("/"))
            .unwrap_or_else(|| self.label.clone());
        match &self.error {
            Some(error) => named_error(&base, say(error.clone())).into(),
            None => TextArg::Plain(base),
        }
    }
}

/// How one document ended in "Salvar todos" (`SaveEntry.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SaveStatus {
    Saved,
    Clean,
    Canceled,
    Failed,
    Unconfirmed,
    Pending,
}

impl SaveStatus {
    pub fn label(self) -> Msg {
        match self {
            Self::Saved => Msg::DocumentsSaveStatusSaved,
            Self::Clean => Msg::DocumentsSaveStatusClean,
            Self::Canceled => Msg::DocumentsSaveStatusCanceled,
            Self::Failed => Msg::DocumentsSaveStatusFailed,
            Self::Unconfirmed => Msg::DocumentsSaveStatusUnconfirmed,
            Self::Pending => Msg::DocumentsSaveStatusPending,
        }
    }
}

/// `{name} — {message}`: a message about one document (a tab's error, a notice about a
/// document other than the session's).
pub fn named_error(name: &str, message: impl Into<Text>) -> Text {
    Text::new(Msg::DocumentsNamedError)
        .arg(name)
        .arg(message.into())
}

/// The feedback of "Salvar todos": `nome — estado` for every document, joined by ` · `;
/// `None` without documents.
pub fn save_summary(entries: &[(String, SaveStatus)]) -> Option<Text> {
    entries
        .iter()
        .map(|(name, status)| named_error(name, status.label()))
        .reduce(|summary, next| {
            Text::new(Msg::DocumentsSaveSummaryNext)
                .arg(summary)
                .arg(next)
        })
}

/// The notice after a reload.
pub const RELOADED: Msg = Msg::DocumentsReloaded;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    documents: Vec<Document>,
    active: Option<DocumentId>,
    issued: u64,
    untitled: usize,
    revisions: u64,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
    /// The documents in tab order.
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }
    pub fn len(&self) -> usize {
        self.documents.len()
    }
    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }
    pub fn get(&self, id: DocumentId) -> Option<&Document> {
        self.documents.iter().find(|d| d.id == id)
    }
    pub fn get_mut(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.documents.iter_mut().find(|d| d.id == id)
    }
    pub fn active_id(&self) -> Option<DocumentId> {
        self.active
    }
    pub fn active(&self) -> Option<&Document> {
        self.active.and_then(|id| self.get(id))
    }
    pub fn index_of(&self, id: DocumentId) -> Option<usize> {
        self.documents.iter().position(|d| d.id == id)
    }
    pub fn any_dirty(&self) -> bool {
        self.documents.iter().any(Document::dirty)
    }

    fn issue(&mut self) -> DocumentId {
        self.issued += 1;
        DocumentId(self.issued)
    }

    fn revise(&mut self) -> u64 {
        self.revisions += 1;
        self.revisions
    }

    /// The open documents in opening order (the `ids` the editor groups synchronise with).
    pub fn ids(&self) -> Vec<DocumentId> {
        self.documents.iter().map(|d| d.id).collect()
    }

    /// "Novo documento": an empty untitled document, active, named by `render` from its
    /// [`untitled_name`] (the host renders it in the current language).
    pub fn create(
        &mut self,
        render: impl FnOnce(&Text) -> String,
    ) -> Result<DocumentId, DocumentError> {
        admits_untitled(self.documents.len())?;
        self.untitled += 1;
        let name = render(&untitled_name(self.untitled));
        Ok(self.push_untitled(name, false))
    }

    /// A recovered copy reopened as an untitled document with its own name and mark
    /// (`DocumentStore.create({ name, bom })`), active; the untitled counter stays.
    pub fn create_recovered(&mut self, name: &str, bom: bool) -> Result<DocumentId, DocumentError> {
        admits_untitled(self.documents.len())?;
        Ok(self.push_untitled(name.to_owned(), bom))
    }

    fn push_untitled(&mut self, name: String, bom: bool) -> DocumentId {
        let id = self.issue();
        let revision = self.revise();
        self.documents.push(Document {
            id,
            label: name.clone(),
            name,
            revision,
            untitled: true,
            location: None,
            disk: String::new(),
            bom,
            draft: String::new(),
            language: None,
            error: None,
            code: None,
            uncertain: false,
        });
        self.active = Some(id);
        id
    }

    /// An untitled document at `revision` whose
    /// draft is empty or already `text` takes the recovered text (within the draft limits).
    pub fn adopt_recovered(&mut self, id: DocumentId, revision: u64, text: &str) -> bool {
        let Some(document) = self.get(id) else {
            return false;
        };
        if !document.untitled
            || document.revision != revision
            || !document.draft.is_empty() && document.draft != text
        {
            return false;
        }
        self.propose(id, text)
    }

    /// Whether a file of `bytes` (with its mark) may open: eight documents and 8 MiB of the
    /// open files' confirmed bytes (untitled documents hold none).
    pub fn admit(&self, bytes: usize) -> Result<(), DocumentError> {
        let held = self
            .documents
            .iter()
            .filter(|d| !d.untitled)
            .map(|d| draft_bytes(&d.disk, d.bom))
            .sum();
        admits_document(self.documents.len(), held, bytes)
    }

    /// Adds an opened file (already admitted), active.
    pub fn open(
        &mut self,
        name: String,
        label: String,
        location: Option<Location>,
        text: String,
        bom: bool,
    ) -> DocumentId {
        let id = self.issue();
        let revision = self.revise();
        self.documents.push(Document {
            id,
            name,
            label,
            revision,
            untitled: false,
            location,
            draft: text.clone(),
            disk: text,
            bom,
            language: None,
            error: None,
            code: None,
            uncertain: false,
        });
        self.active = Some(id);
        id
    }

    pub fn activate(&mut self, id: DocumentId) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        self.active = Some(id);
        true
    }

    /// Removes a document; when it was active, the previous tab (else the next) becomes
    /// active. Returns the new active document.
    pub fn close(&mut self, id: DocumentId) -> Option<DocumentId> {
        let Some(index) = self.index_of(id) else {
            return self.active;
        };
        self.documents.remove(index);
        if self.active == Some(id) {
            let next = index
                .checked_sub(1)
                .or((index < self.documents.len()).then_some(index));
            self.active = next.map(|i| self.documents[i].id);
        }
        self.active
    }

    /// Moves a tab to `index` (`reorder`).
    pub fn reorder(&mut self, id: DocumentId, index: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        if index >= self.documents.len() || from == index {
            return false;
        }
        let document = self.documents.remove(from);
        self.documents.insert(index, document);
        true
    }

    /// An exact draft proposal for `id` (an exact edit, then accepted): the disk text when the
    /// LF models agree, then the draft limits with every other tab's draft. A refusal keeps
    /// the previous draft and records [`DRAFT_REFUSED`] with the `oversized` code.
    pub fn propose(&mut self, id: DocumentId, value: &str) -> bool {
        let others: usize = self
            .documents
            .iter()
            .filter(|d| d.id != id)
            .map(Document::draft_bytes)
            .sum();
        let Some(document) = self.get_mut(id) else {
            return false;
        };
        let text = super::session::restore_disk_text(value, &document.disk).to_owned();
        if !accepts_draft(&text, document.bom, others) {
            // An uncertain outcome keeps its own error.
            if !document.uncertain {
                document.error = Some(DRAFT_REFUSED.into());
                document.code = Some(DocumentError::Oversized);
            }
            return false;
        }
        document.draft = text;
        true
    }

    /// A confirmed save of `text`; a Save As also gives the new name, label and location.
    pub fn saved(
        &mut self,
        id: DocumentId,
        text: String,
        destination: Option<(String, String, Option<Location>)>,
    ) {
        let revision = self.revise();
        if let Some(document) = self.get_mut(id) {
            document.disk = text;
            document.revision = revision;
            document.untitled = false;
            if !document.uncertain {
                document.error = None;
                document.code = None;
            }
            if let Some((name, label, location)) = destination {
                document.name = name;
                document.label = label;
                document.location = location;
            }
        }
    }

    /// The document's file was renamed (the Explorer's rename binding): the new name, label
    /// and location; the draft and the disk text stay.
    pub fn relocate(
        &mut self,
        id: DocumentId,
        name: String,
        label: String,
        location: Option<Location>,
    ) {
        let revision = self.revise();
        if let Some(document) = self.get_mut(id) {
            document.name = name;
            document.label = label;
            document.location = location;
            document.revision = revision;
            if !document.uncertain {
                document.error = None;
                document.code = None;
            }
        }
    }

    /// The person keeps the draft over `text`, the disk's one that the tab asked about: that is
    /// what the next save replaces. The draft stays to the last character, and so does its byte
    /// order mark: both are what a save writes.
    pub fn rebased(&mut self, id: DocumentId, text: String) {
        let revision = self.revise();
        if let Some(document) = self.get_mut(id) {
            document.disk = text;
            document.revision = revision;
            if !document.uncertain {
                document.error = None;
                document.code = None;
            }
        }
    }

    /// A confirmed reload: the disk text and mark replace both texts.
    pub fn reloaded(&mut self, id: DocumentId, text: String, bom: bool) {
        let revision = self.revise();
        if let Some(document) = self.get_mut(id) {
            document.revision = revision;
            document.draft = text.clone();
            document.disk = text;
            document.bom = bom;
            document.error = None;
            document.code = None;
            // A confirmed reload resolves an uncertain outcome.
            document.uncertain = false;
        }
    }

    /// Records an error. An `Unconfirmed` one makes the document uncertain; while it is
    /// uncertain, later errors keep the uncertain error and code.
    pub fn set_error(&mut self, id: DocumentId, code: DocumentError, message: impl Into<Text>) {
        if let Some(document) = self.get_mut(id) {
            if document.uncertain && code != DocumentError::Unconfirmed {
                return;
            }
            document.error = Some(message.into());
            document.code = Some(code);
            if code == DocumentError::Unconfirmed {
                document.uncertain = true;
            }
        }
    }

    /// Whether `id` may be saved: an uncertain document refuses with `unconfirmed` (`save` and
    /// `save as` refuse while an outcome is unresolved).
    pub fn may_save(&self, id: DocumentId) -> Result<(), DocumentError> {
        match self.get(id) {
            Some(document) if document.uncertain => Err(DocumentError::Unconfirmed),
            Some(_) => Ok(()),
            None => Err(DocumentError::Stale),
        }
    }

    /// Whether any open document is uncertain.
    pub fn any_uncertain(&self) -> bool {
        self.documents.iter().any(|d| d.uncertain)
    }

    /// Clears the error, unless the document is uncertain.
    pub fn clear_error(&mut self, id: DocumentId) {
        if let Some(document) = self.get_mut(id)
            && !document.uncertain
        {
            document.error = None;
            document.code = None;
        }
    }

    pub fn set_language(&mut self, id: DocumentId, language: DocumentLanguage) {
        if let Some(document) = self.get_mut(id) {
            document.language = Some(language);
        }
    }

    /// The scope of `id` with the project `root` open (or none).
    pub fn scope(&self, id: DocumentId, root: Option<u64>) -> Option<Scope> {
        let document = self.get(id)?;
        Some(if document.untitled {
            Scope::Untitled
        } else if root.is_some() && document.location.as_ref().map(|l| l.root) == root {
            Scope::Project
        } else {
            Scope::Standalone
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::Locale;

    /// "Novo documento" with the pt-BR name.
    fn create(registry: &mut Registry) -> Result<DocumentId, DocumentError> {
        registry.create(|name| name.render(Locale::PtBr))
    }

    fn opened(registry: &mut Registry, name: &str, text: &str) -> DocumentId {
        registry.open(name.into(), name.into(), None, text.into(), false)
    }

    #[test]
    fn untitled_names_limits_and_tab_selection() {
        let mut r = Registry::new();
        let a = create(&mut r).unwrap();
        assert_eq!(r.get(a).unwrap().name, "Sem título 1");
        let b = opened(&mut r, "b.md", "x");
        let c = opened(&mut r, "c.md", "y");
        assert_eq!(r.active_id(), Some(c));
        assert_eq!(r.close(c), Some(b), "the previous tab");
        r.activate(a);
        assert_eq!(r.close(a), Some(b), "the first closes to the next");
        assert_eq!(r.close(b), None);
        let d = create(&mut r).unwrap();
        assert_eq!(
            r.get(d).unwrap().name,
            "Sem título 2",
            "the counter never repeats"
        );
        for i in 0..7 {
            opened(&mut r, &format!("{i}"), "");
        }
        assert_eq!(create(&mut r), Err(DocumentError::Limit));
        assert_eq!(r.admit(0), Err(DocumentError::Limit));
        assert!(r.reorder(d, 3));
        assert_eq!(r.index_of(d), Some(3));
    }

    #[test]
    fn revisions_and_recovered_documents() {
        let mut r = Registry::new();
        let a = opened(&mut r, "a.txt", "x");
        let first = r.get(a).unwrap().revision;
        r.saved(a, "y".into(), None);
        assert_ne!(
            r.get(a).unwrap().revision,
            first,
            "a save is a new disk state"
        );
        let b = r.create_recovered("notes.md", true).unwrap();
        let doc = r.get(b).unwrap().clone();
        assert_eq!(
            (doc.name.as_str(), doc.untitled, doc.bom),
            ("notes.md", true, true)
        );
        assert_eq!(r.active_id(), Some(b));
        assert!(
            !r.adopt_recovered(b, doc.revision + 1, "t"),
            "another revision"
        );
        assert!(r.adopt_recovered(b, doc.revision, "texto"));
        assert!(
            r.adopt_recovered(b, doc.revision, "texto"),
            "the same text again"
        );
        assert!(!r.adopt_recovered(b, doc.revision, "outro"));
        assert!(
            !r.adopt_recovered(a, r.get(a).unwrap().revision, "z"),
            "not untitled"
        );
        let c = create(&mut r).unwrap();
        assert_eq!(
            r.get(c).unwrap().name,
            "Sem título 1",
            "recoveries keep the counter"
        );
        assert_eq!(r.ids(), vec![a, b, c]);
    }

    #[test]
    fn proposals_restore_disk_text_and_respect_limits() {
        let mut r = Registry::new();
        let a = opened(&mut r, "a.txt", "a\r\nb");
        assert!(r.propose(a, "a\nb!"));
        assert!(r.get(a).unwrap().dirty());
        assert!(r.propose(a, "a\nb"));
        assert_eq!(r.get(a).unwrap().draft, "a\r\nb");
        assert!(!r.get(a).unwrap().dirty());
        assert!(!r.propose(a, &"x".repeat(super::super::DOCUMENT_LIMIT + 1)));
        assert_eq!(r.get(a).unwrap().code, Some(DocumentError::Oversized));
        r.saved(a, "new".into(), None);
        assert_eq!(r.get(a).unwrap().error, None);
        assert_eq!(r.scope(a, Some(1)), Some(Scope::Standalone));
        r.get_mut(a).unwrap().location = Some(Location {
            root: 1,
            names: vec!["src".into(), "a.txt".into()],
        });
        assert_eq!(r.scope(a, Some(1)), Some(Scope::Project));
        assert_eq!(
            r.get(a).unwrap().title(|own| own),
            TextArg::Plain("src/a.txt".into())
        );
        r.set_error(
            a,
            DocumentError::Conflict,
            DocumentError::Conflict.message(),
        );
        assert!(
            r.get(a)
                .unwrap()
                .title(|own| own)
                .render(Locale::PtBr)
                .starts_with("src/a.txt — O arquivo ou seu destino mudou no disco.")
        );
        let summary = save_summary(&[
            ("a".into(), SaveStatus::Saved),
            ("b".into(), SaveStatus::Clean),
            ("c".into(), SaveStatus::Canceled),
        ]);
        assert_eq!(
            summary.map(|s| s.render(Locale::PtBr)).as_deref(),
            Some("a — salvo · b — sem alterações · c — cancelado")
        );
        assert_eq!(save_summary(&[]), None);
    }

    /// Keeping the draft over another disk text changes neither the draft, its line endings nor
    /// its mark. The document is changed exactly when the two texts differ.
    #[test]
    fn a_rebased_document_keeps_its_draft_as_it_is() {
        let mut r = Registry::new();
        let a = r.open("a.txt".into(), "a.txt".into(), None, "a\r\nb".into(), true);
        assert!(r.propose(a, "a\r\nb!"));
        let refused = DocumentError::Conflict;
        r.set_error(a, refused, refused.message());
        let before = r.get(a).unwrap().revision;
        r.rebased(a, "outside\n".into());
        let document = r.get(a).unwrap();
        assert_eq!(document.draft, "a\r\nb!");
        assert!(document.bom && document.dirty() && document.revision != before);
        assert_eq!((&document.error, document.code), (&None, None));
        assert!(r.propose(a, "outside\n"));
        assert!(!r.get(a).unwrap().dirty());
        // An uncertain outcome is not settled by it.
        let lost = DocumentError::Unconfirmed;
        r.set_error(a, lost, lost.message());
        r.rebased(a, "again\n".into());
        let document = r.get(a).unwrap();
        assert!(document.uncertain && document.code == Some(lost));
    }

    #[test]
    fn an_uncertain_outcome_is_sticky_until_a_confirmed_reload() {
        let mut r = Registry::new();
        let a = opened(&mut r, "a.md", "x");
        let b = opened(&mut r, "b.md", "y");
        assert!(!r.any_uncertain());
        assert_eq!(r.may_save(a), Ok(()));
        r.set_error(
            a,
            DocumentError::Unconfirmed,
            Msg::DocumentsErrorUnconfirmed,
        );
        assert!(r.get(a).unwrap().uncertain && r.any_uncertain());
        assert_eq!(
            r.may_save(a),
            Err(DocumentError::Unconfirmed),
            "save refused"
        );
        // A later error, a refused draft, a confirmed save or rename and a cleared error keep
        // the uncertain error and code.
        r.set_error(a, DocumentError::Conflict, Msg::DocumentsErrorConflict);
        r.set_error(
            a,
            DocumentError::Unavailable,
            Msg::DocumentsErrorUnavailable,
        );
        assert_eq!(r.get(a).unwrap().code, Some(DocumentError::Unconfirmed));
        assert_eq!(
            r.get(a).unwrap().error,
            Some(Text::new(Msg::DocumentsErrorUnconfirmed))
        );
        assert!(!r.propose(a, &"z".repeat(super::super::DOCUMENT_LIMIT + 1)));
        assert_eq!(r.get(a).unwrap().code, Some(DocumentError::Unconfirmed));
        r.saved(a, "x".into(), None);
        r.relocate(a, "c.md".into(), "c.md".into(), None);
        r.clear_error(a);
        let doc = r.get(a).unwrap();
        assert!(doc.uncertain && doc.code == Some(DocumentError::Unconfirmed));
        assert_eq!(r.may_save(a), Err(DocumentError::Unconfirmed));
        // Another document is unaffected.
        r.set_error(b, DocumentError::Conflict, Msg::DocumentsErrorConflict);
        r.clear_error(b);
        assert!(!r.get(b).unwrap().uncertain && r.get(b).unwrap().code.is_none());
        // A confirmed reload resolves it; closing the tab does too.
        r.reloaded(a, "novo".into(), false);
        assert!(!r.get(a).unwrap().uncertain && r.get(a).unwrap().code.is_none());
        assert_eq!(r.may_save(a), Ok(()));
        r.set_error(
            b,
            DocumentError::Unconfirmed,
            Msg::DocumentsErrorUnconfirmed,
        );
        assert!(r.any_uncertain());
        r.close(b);
        assert!(!r.any_uncertain());
    }
}
