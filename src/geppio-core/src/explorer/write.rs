//! Explorer writes: the three operations, the
//! receipts and fixed messages, and the name form and rename rules.
//!
//! Only the pure parts live here. The write target and its revalidation are in
//! [`DirectoryStore`](super::DirectoryStore) ([`DirectoryStore::mutation_target`](super::DirectoryStore::mutation_target)),
//! the session's half of the flow in [`ExplorerSession::mutate`](super::ExplorerSession::mutate),
//! and the operating-system calls in the host.

use super::names::valid_basename;
use super::{NodeId, NodeKind};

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
    /// The name form's title.
    pub fn title(self) -> &'static str {
        match self {
            Mutation::CreateFile => "Criar arquivo",
            Mutation::CreateDirectory => "Criar pasta",
            Mutation::RenameFile => "Renomear arquivo",
        }
    }
    /// The form's location line before the root-relative path.
    pub fn location(self) -> &'static str {
        if self.renames() {
            "Arquivo: "
        } else {
            "Pasta de destino: "
        }
    }
    /// The name field's label.
    pub fn field(self) -> &'static str {
        match self {
            Mutation::CreateFile => "Nome do arquivo",
            Mutation::CreateDirectory => "Nome da pasta",
            Mutation::RenameFile => "Novo nome",
        }
    }
    /// The submit button.
    pub fn submit(self) -> &'static str {
        if self.renames() { "Renomear" } else { "Criar" }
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

/// A write's receipt: its outcome and the message the Explorer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub outcome: Outcome,
    pub message: String,
}

impl Receipt {
    /// A refusal with `message`.
    pub fn refused(message: &str) -> Self {
        Self {
            outcome: Outcome::Refused,
            message: message.to_owned(),
        }
    }
    /// The unconfirmed outcome ([`UNCONFIRMED`]).
    pub fn unconfirmed() -> Self {
        Self {
            outcome: Outcome::Unconfirmed,
            message: UNCONFIRMED.to_owned(),
        }
    }
    /// The collision refusal ([`COLLISION`]).
    pub fn collision() -> Self {
        Self::refused(COLLISION)
    }
    /// A confirmed write of `operation`, with the file it created.
    pub fn confirmed(operation: Mutation, created: Option<NodeId>) -> Self {
        Self {
            outcome: Outcome::Confirmed { created },
            message: match operation {
                Mutation::CreateFile => "Arquivo criado.",
                Mutation::CreateDirectory => "Pasta criada.",
                Mutation::RenameFile => "Arquivo renomeado.",
            }
            .to_owned(),
        }
    }
}

/// `refused('Nome ou operação inválida.')`.
pub const INVALID: &str = "Nome ou operação inválida.";
/// `collision()`.
pub const COLLISION: &str = "Já existe um item com esse nome. Escolha outro nome.";
/// `unconfirmed()` without an open-file binding.
pub const UNCONFIRMED: &str =
    "Não foi possível confirmar a alteração. Confira a pasta antes de tentar novamente.";
/// `unconfirmed()` with a rename binding: the open document's new file could not be
/// confirmed as the same file.
pub const RENAME_UNCONFIRMED: &str = "Renomeação não confirmada. O rascunho foi mantido. Use Recarregar do disco para conferir o vínculo antes de salvar.";
/// The rename helper reported a refusal (`denied`).
pub const RENAME_DENIED: &str = "A renomeação foi recusada. Confira o vínculo, as permissões e a disponibilidade do PowerShell.";
/// An operating-system refusal before any write.
pub const REFUSED: &str =
    "A alteração foi recusada antes da confirmação. Confira a pasta e as permissões.";
/// `unavailable()`: the target is bound or the grant changed before the write.
pub const BOUND: &str =
    "A pasta mudou ou o item tem um vínculo ativo. Confira os arquivos abertos e o projeto.";
/// The session refuses a request whose node or name no longer matches.
pub const CHECK_NAME: &str = "Confira o nome e o vínculo atual do arquivo antes de renomear.";
/// Appended when the folder could not be listed again after a write.
pub const TREE_NOT_UPDATED: &str = " Não foi possível atualizar a árvore.";
/// Appended when a created file is not the one the tree lists.
pub const NOT_OPENED: &str = " O arquivo não foi aberto. Confira a entrada na árvore.";

/// The form's status line for an invalid name.
pub const NAME_REFUSED: &str = "Informe um único nome de arquivo ou pasta permitido.";
/// The form's status line for a rename that only changes case.
pub const CASE_ONLY: &str =
    "Escolha outro nome. Alterar apenas maiúsculas e minúsculas não é permitido.";

/// Whether `name` differs from `original` only in case (equal once lowercased).
pub fn same_folded(original: &str, name: &str) -> bool {
    original.to_lowercase() == name.to_lowercase()
}

/// Whether the form's name is valid: an allowed basename and, for a rename, not the same name in
/// another case (nor the same name).
pub fn form_valid(operation: Mutation, original: &str, name: &str) -> bool {
    valid_basename(name) && !(operation.renames() && same_folded(original, name))
}

/// The form's status line: nothing for an empty or valid name, else why it is refused.
pub fn form_message(operation: Mutation, original: &str, name: &str) -> Option<&'static str> {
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
pub fn rename_reason(disabled: bool, kind: Option<NodeKind>) -> Option<&'static str> {
    if disabled {
        Some("Aguarde a operação em andamento ou conclua a edição do layout.")
    } else if kind != Some(NodeKind::File) {
        Some("Selecione um arquivo para renomear.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            rename_reason(false, Some(NodeKind::Directory)),
            Some("Selecione um arquivo para renomear.")
        );
        assert_eq!(
            rename_reason(false, None),
            Some("Selecione um arquivo para renomear.")
        );
        assert_eq!(
            rename_reason(true, Some(NodeKind::File)),
            Some("Aguarde a operação em andamento ou conclua a edição do layout.")
        );
        assert_eq!(Mutation::parse("rename-file"), Some(Mutation::RenameFile));
        assert_eq!(Mutation::parse("delete"), None);
        assert_eq!(
            Receipt::confirmed(Mutation::CreateDirectory, None).message,
            "Pasta criada."
        );
    }
}
