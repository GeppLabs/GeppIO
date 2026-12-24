//! Explorer writes: the three operations, the
//! receipts and fixed messages, and the name form and rename rules.
//!
//! Only the pure parts live here. The write target and its revalidation are in
//! [`DirectoryStore`](super::DirectoryStore) ([`DirectoryStore::mutation_target`](super::DirectoryStore::mutation_target)),
//! the session's half of the flow in [`ExplorerSession::mutate`](super::ExplorerSession::mutate),
//! and the operating-system calls in the host.

use std::sync::Arc;

use geppio_i18n::{Msg, Text};

use super::{Listed, NodeId, NodeKind, Registered};
use geppio_fs::name as names;

/// One write intent (`ExplorerMutation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mutation {
    /// An empty file, created exclusively in the selected folder.
    CreateFile,
    /// A folder, created non-recursively in the selected folder.
    CreateDirectory,
    /// The selected file, renamed within its folder without replacing anything.
    RenameFile,
}

impl Mutation {
    /// Every operation, in order.
    pub const ALL: [Mutation; 3] = [
        Mutation::CreateFile,
        Mutation::CreateDirectory,
        Mutation::RenameFile,
    ];
    /// The stable spelling (`'create-file' | 'create-directory' | 'rename-file'`).
    pub fn as_str(self) -> &'static str {
        match self {
            Mutation::CreateFile => "create-file",
            Mutation::CreateDirectory => "create-directory",
            Mutation::RenameFile => "rename-file",
        }
    }
    /// The operation spelled `text`, if any.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.as_str() == text)
    }
    /// Whether the operation renames a file (its node is a file and the folder is its parent).
    pub fn renames(self) -> bool {
        self == Mutation::RenameFile
    }
    /// The kind of node the operation starts from: a folder for creation, a file to rename.
    pub fn source_kind(self) -> NodeKind {
        if self.renames() {
            NodeKind::File
        } else {
            NodeKind::Directory
        }
    }
    /// The kind of node the operation leaves in the folder: the folder it created, else a file.
    pub fn made_kind(self) -> NodeKind {
        if self == Mutation::CreateDirectory {
            NodeKind::Directory
        } else {
            NodeKind::File
        }
    }
    /// The name form's title.
    pub fn title(self) -> Msg {
        match self {
            Mutation::CreateFile => Msg::ExplorerCreateFile,
            Mutation::CreateDirectory => Msg::ExplorerCreateFolder,
            Mutation::RenameFile => Msg::ExplorerRenameFile,
        }
    }
    /// The form's location line; `{0}` is the root-relative path.
    pub fn location(self) -> Msg {
        if self.renames() {
            Msg::ExplorerLocationFile
        } else {
            Msg::ExplorerLocationFolder
        }
    }
    /// The name field's label.
    pub fn field(self) -> Msg {
        match self {
            Mutation::CreateFile => Msg::ExplorerFileName,
            Mutation::CreateDirectory => Msg::ExplorerFolderName,
            Mutation::RenameFile => Msg::ExplorerNewName,
        }
    }
    /// The submit button.
    pub fn submit(self) -> Msg {
        if self.renames() {
            Msg::ExplorerRename
        } else {
            Msg::ExplorerCreate
        }
    }
}

/// How a write ended (`ExplorerMutationResult['outcome']`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Done and verified; a created file may carry its new node.
    Confirmed { created: Option<NodeId> },
    /// A write may have happened but could not be verified: the folder must be inspected
    /// before another explicit action. Nothing is rolled back.
    Unconfirmed,
    /// Nothing was written.
    Refused,
}

/// A write's receipt: its outcome, the message the Explorer shows and the folder's listing that
/// goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub outcome: Outcome,
    pub message: Text,
    /// The receiving folder's listing, as the grant holds it: with what a confirmed write made
    /// or renamed, with what already has the refused name, or as the checks found it
    /// ([`Self::after_checks`]).
    pub listing: Option<Arc<Listed>>,
    /// Whether that listing is known to be all that the folder holds. Otherwise the folder is
    /// listed again after a write that was not refused.
    pub proven: bool,
}

impl Receipt {
    /// A refusal with `message` (a fixed message, or one that names a number, such as the
    /// ceiling's).
    pub fn refused(message: impl Into<Text>) -> Self {
        Self {
            outcome: Outcome::Refused,
            message: message.into(),
            listing: None,
            proven: false,
        }
    }
    /// The receipt of a write whose checks may have listed the receiving folder, which the grant
    /// held as `before` and holds as `now`: with the new listing, whatever became of the write.
    /// The Explorer shows what the grant holds, and a look at the folder compares the disk with
    /// that alone ([`DirectoryStore::look`](super::DirectoryStore::look)).
    pub fn after_checks(self, before: Option<&Arc<Listed>>, now: Option<Arc<Listed>>) -> Self {
        let other = now.filter(|now| !before.is_some_and(|before| Arc::ptr_eq(before, now)));
        Self {
            listing: self.listing.or(other),
            ..self
        }
    }
    /// The unconfirmed outcome ([`UNCONFIRMED`]).
    pub fn unconfirmed() -> Self {
        Self {
            outcome: Outcome::Unconfirmed,
            message: UNCONFIRMED.into(),
            listing: None,
            proven: false,
        }
    }
    /// The collision refusal ([`COLLISION`]), with the listing that shows what has the name.
    pub fn collision(listing: Option<Arc<Listed>>) -> Self {
        Self {
            listing,
            ..Self::refused(COLLISION)
        }
    }
    /// A confirmed write of `operation`, with the file it created.
    pub fn confirmed(operation: Mutation, created: Option<NodeId>) -> Self {
        Self {
            outcome: Outcome::Confirmed { created },
            message: match operation {
                Mutation::CreateFile => Msg::ExplorerFileCreated,
                Mutation::CreateDirectory => Msg::ExplorerFolderCreated,
                Mutation::RenameFile => Msg::ExplorerFileRenamed,
            }
            .into(),
            listing: None,
            proven: false,
        }
    }
    /// A confirmed write of `operation`, which the grant holds as `made`: with the file it
    /// created and the folder's listing. Nothing of it is known when the grant could not take it.
    pub fn registered(operation: Mutation, made: Option<Registered>) -> Self {
        let Some(Registered {
            id,
            listing,
            proven,
        }) = made
        else {
            return Self::confirmed(operation, None);
        };
        let created = (operation == Mutation::CreateFile).then_some(id);
        Self {
            listing: Some(listing),
            proven,
            ..Self::confirmed(operation, created)
        }
    }
}

/// `refused(…)` for an invalid name or operation.
pub const INVALID: Msg = Msg::ExplorerInvalidNameOrOperation;
/// `collision()`.
pub const COLLISION: Msg = Msg::ExplorerNameExists;
/// `unconfirmed()` without an open-file binding.
pub const UNCONFIRMED: Msg = Msg::ExplorerWriteUnconfirmed;
/// `unconfirmed()` with a rename binding: the open document's new file could not be
/// confirmed as the same file.
pub const RENAME_UNCONFIRMED: Msg = Msg::ExplorerRenameUnconfirmed;
/// The rename was refused, by the last check before it or by the system.
pub const RENAME_DENIED: Msg = Msg::ExplorerRenameDenied;
/// An operating-system refusal before any write.
pub const REFUSED: Msg = Msg::ExplorerWriteRefused;
/// `unavailable()`: the target is bound or the grant changed before the write.
pub const BOUND: Msg = Msg::ExplorerWriteBound;
/// The session refuses a request whose node or name no longer matches.
pub const CHECK_NAME: Msg = Msg::ExplorerCheckName;
/// The notice `{0}` (the write's message) when the folder could not be listed again after
/// a write.
pub const TREE_NOT_UPDATED: Msg = Msg::ExplorerNoticeTreeNotUpdated;
/// The notice `{0}` (the write's message) when a created file is not the one the tree
/// lists.
pub const NOT_OPENED: Msg = Msg::ExplorerNoticeNotOpened;
/// The notice `{0}` (the write's message) when a created file did not open in the editor,
/// and why (`{1}`, the editor's message).
pub const NOT_OPENED_BECAUSE: Msg = Msg::ExplorerNoticeNotOpenedBecause;

/// The form's status line for an invalid name.
pub const NAME_REFUSED: Msg = Msg::ExplorerNameRefused;
/// The form's status line for a rename that only changes case.
pub const CASE_ONLY: Msg = Msg::ExplorerNameCaseOnly;

/// Whether `name` differs from `original` only in case (equal once lowercased).
pub fn same_folded(original: &str, name: &str) -> bool {
    original.to_lowercase() == name.to_lowercase()
}

/// Whether the form's name is valid: an allowed basename and, for a rename, not the same name in
/// another case (nor the same name).
pub fn form_valid(operation: Mutation, original: &str, name: &str) -> bool {
    names::created(name).is_ok() && !(operation.renames() && same_folded(original, name))
}

/// The form's status line: nothing for an empty or valid name, else why it is refused.
pub fn form_message(operation: Mutation, original: &str, name: &str) -> Option<Msg> {
    if name.is_empty() || form_valid(operation, original, name) {
        None
    } else if operation.renames() && same_folded(original, name) {
        Some(CASE_ONLY)
    } else {
        Some(NAME_REFUSED)
    }
}

/// Why the selected node cannot be renamed (`None` when it can). `disabled`
/// is the Explorer's busy or Edit state.
pub fn rename_reason(disabled: bool, kind: Option<NodeKind>) -> Option<Msg> {
    if disabled {
        Some(Msg::ExplorerRenameBusy)
    } else if kind != Some(NodeKind::File) {
        Some(Msg::ExplorerRenameSelectFile)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use geppio_i18n::{Locale, text};

    use super::*;

    fn pt(msg: Option<Msg>) -> Option<&'static str> {
        msg.map(|msg| text(Locale::PtBr, msg))
    }

    #[test]
    fn the_form_refuses_invalid_and_case_only_names() {
        assert!(form_valid(Mutation::CreateFile, "", "novo.txt"));
        assert!(!form_valid(Mutation::CreateFile, "", "a/b"));
        assert!(!form_valid(Mutation::CreateDirectory, "", ".git"));
        assert_eq!(form_message(Mutation::CreateFile, "", ""), None);
        assert_eq!(
            form_message(Mutation::CreateFile, "", "con .txt"),
            Some(NAME_REFUSED)
        );
        assert_eq!(
            form_message(Mutation::RenameFile, "LEIA-ME.md", "leia-me.MD"),
            Some(CASE_ONLY)
        );
        assert_eq!(
            form_message(Mutation::RenameFile, "LEIA-ME.md", "LEIA-ME.md"),
            Some(CASE_ONLY)
        );
        assert_eq!(form_message(Mutation::RenameFile, "a.md", "b.md"), None);
        // A creation may reuse the original's spelling: it has none.
        assert!(form_valid(Mutation::CreateFile, "x", "X"));
    }

    #[test]
    fn rename_needs_an_idle_explorer_and_a_file() {
        assert_eq!(rename_reason(false, Some(NodeKind::File)), None);
        assert_eq!(
            pt(rename_reason(false, Some(NodeKind::Directory))),
            Some("Selecione um arquivo para renomear.")
        );
        assert_eq!(
            pt(rename_reason(false, None)),
            Some("Selecione um arquivo para renomear.")
        );
        assert_eq!(
            pt(rename_reason(true, Some(NodeKind::File))),
            Some("Aguarde a operação em andamento ou conclua a edição do layout.")
        );
        assert_eq!(Mutation::parse("rename-file"), Some(Mutation::RenameFile));
        assert_eq!(Mutation::parse("delete"), None);
        assert_eq!(
            pt(Some(
                Receipt::confirmed(Mutation::CreateDirectory, None)
                    .message
                    .msg()
            )),
            Some("Pasta criada.")
        );
    }

    #[test]
    fn the_form_texts_keep_their_pt_br() {
        let pt_br = |msg: Msg| text(Locale::PtBr, msg);
        let form = |op: Mutation| [op.title(), op.field(), op.submit()].map(pt_br);
        assert_eq!(
            form(Mutation::CreateFile),
            ["Criar arquivo", "Nome do arquivo", "Criar"]
        );
        assert_eq!(
            form(Mutation::CreateDirectory),
            ["Criar pasta", "Nome da pasta", "Criar"]
        );
        assert_eq!(
            form(Mutation::RenameFile),
            ["Renomear arquivo", "Novo nome", "Renomear"]
        );
        let location = |op: Mutation| {
            geppio_i18n::Text::new(op.location())
                .arg("src/a.txt")
                .render(Locale::PtBr)
        };
        assert_eq!(location(Mutation::RenameFile), "Arquivo: src/a.txt");
        assert_eq!(
            location(Mutation::CreateFile),
            "Pasta de destino: src/a.txt"
        );
    }
}
