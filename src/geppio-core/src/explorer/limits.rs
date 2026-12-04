//! The pilot budgets (`EXPLORER_LIMITS` and the inspection bound) and the refusal kinds with
//! their fixed, path-free Portuguese messages.

use super::NodeKind;
use crate::json;

/// Visible immediate entries per folder; `.git` is skipped before counting and the next
/// entry refuses the whole listing.
pub const ENTRIES: usize = 512;
/// Listing depth: a folder at this depth (the root is 0) is not listed.
pub const DEPTH: usize = 32;
/// Retained metadata nodes in one grant, root and blocked entries included.
pub const NODES: usize = 4096;
/// UTF-16 code units per name.
pub const NAME: usize = 255;
/// UTF-8 bytes of the serialized children (`JSON.stringify` of `{id, name, kind}` objects).
pub const BYTES: usize = 256 * 1024;
/// UTF-16 code units per inspected native path.
pub const PATH: usize = 8192;
/// Characters of a node id (a UUID string), counted by the byte budget.
pub const ID_LENGTH: usize = 36;

/// Why an Explorer operation was refused (`ExplorerError`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExplorerError {
    /// A malformed request.
    Invalid,
    /// The grant, node or its identity changed.
    Stale,
    /// Another file operation is in progress.
    Busy,
    /// A link, special path or unsupported name.
    Unsupported,
    /// A budget was exceeded.
    Limit,
    /// The operating system could not read the folder or item.
    Unavailable,
}

impl ExplorerError {
    /// Every kind, in declaration order.
    pub const ALL: [ExplorerError; 6] = [
        ExplorerError::Invalid,
        ExplorerError::Stale,
        ExplorerError::Busy,
        ExplorerError::Unsupported,
        ExplorerError::Limit,
        ExplorerError::Unavailable,
    ];
    /// The stable code (`'invalid' | 'stale' | ...`).
    pub fn code(self) -> &'static str {
        match self {
            ExplorerError::Invalid => "invalid",
            ExplorerError::Stale => "stale",
            ExplorerError::Busy => "busy",
            ExplorerError::Unsupported => "unsupported",
            ExplorerError::Limit => "limit",
            ExplorerError::Unavailable => "unavailable",
        }
    }
    /// The kind whose code is `code`, if any.
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }
    /// The fixed user-facing message (pt-BR).
    pub fn message(self) -> &'static str {
        match self {
            ExplorerError::Invalid => "Solicitação do Explorador inválida.",
            ExplorerError::Stale => {
                "A pasta ou o item mudou. Atualize a árvore ou abra a pasta novamente."
            }
            ExplorerError::Busy => "Aguarde a operação de arquivo em andamento.",
            ExplorerError::Unsupported => {
                "Pasta ou item não suportado: links e caminhos especiais não são permitidos."
            }
            ExplorerError::Limit => {
                "Limite do Explorador excedido (512 entradas, 32 níveis ou 4.096 nós). Escolha uma pasta menor."
            }
            ExplorerError::Unavailable => {
                "Não foi possível ler a pasta ou o item. Verifique as permissões e tente novamente."
            }
        }
    }
}

impl std::fmt::Display for ExplorerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ExplorerError {}

/// The UTF-8 byte length of the JSON serialization of the children, for `{ id, name, kind }` objects whose ids
/// are [`ID_LENGTH`] ASCII characters.
pub fn serialized_bytes<'a>(children: impl IntoIterator<Item = (&'a str, NodeKind)>) -> usize {
    // `{"id":"` + id + `","name":` + quoted name + `,"kind":"` + kind + `"}`.
    const FIXED: usize = r#"{"id":""#.len() + r#"","name":"#.len() + r#","kind":""#.len() + 2;
    let (mut total, mut count) = (2, 0_usize);
    for (name, kind) in children {
        total += FIXED + ID_LENGTH + json::quote(name).len() + kind.as_str().len();
        count += 1;
    }
    total + count.saturating_sub(1)
}

/// The serialized-children budget: `Err(Limit)` beyond [`BYTES`].
pub fn within_bytes<'a>(
    children: impl IntoIterator<Item = (&'a str, NodeKind)>,
) -> Result<(), ExplorerError> {
    if serialized_bytes(children) > BYTES {
        Err(ExplorerError::Limit)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_accounting_matches_json_stringify() {
        assert_eq!(serialized_bytes([]), 2);
        // [{"id":"<36>","name":"a","kind":"file"}]
        let one = 2 + r#"{"id":"","name":"a","kind":"file"}"#.len() + 36;
        assert_eq!(serialized_bytes([("a", NodeKind::File)]), one);
        let two = serialized_bytes([("a", NodeKind::File), ("é", NodeKind::Directory)]);
        assert_eq!(two, one + 1 + one - 2 + 1 + 5);
        assert_eq!(ExplorerError::parse("limit"), Some(ExplorerError::Limit));
        assert_eq!(ExplorerError::parse("other"), None);
    }
}
