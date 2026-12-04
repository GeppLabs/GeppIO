//! The refusal kinds of the Git pilot and their fixed, path-free Portuguese messages
//! A message never carries a file name,
//! a configuration value, a native path or Git's own output.

use crate::explorer::ExplorerError;

/// `GitError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitError {
    Invalid,
    Stale,
    Busy,
    Unsupported,
    Limit,
    Unavailable,
    Missing,
    NotRepository,
    Version,
    Timeout,
    Uncertain,
}

impl GitError {
    /// The stable code (`'not-repository'`, ...), for traces.
    pub fn code(self) -> &'static str {
        match self {
            GitError::Invalid => "invalid",
            GitError::Stale => "stale",
            GitError::Busy => "busy",
            GitError::Unsupported => "unsupported",
            GitError::Limit => "limit",
            GitError::Unavailable => "unavailable",
            GitError::Missing => "missing",
            GitError::NotRepository => "not-repository",
            GitError::Version => "version",
            GitError::Timeout => "timeout",
            GitError::Uncertain => "uncertain",
        }
    }

    /// `messages[kind]`.
    pub fn message(self) -> &'static str {
        match self {
            GitError::NotRepository => {
                "A pasta selecionada não contém .git. Selecione a raiz exata do repositório; pastas internas não são descobertas automaticamente."
            }
            GitError::Version => {
                "Versão do Git não suportada. Este piloto requer Git para Windows 2.40 ou superior na instalação padrão."
            }
            GitError::Uncertain => {
                "O Git pode ter alterado o índice antes da interrupção. Atualize para conferir; a operação não será repetida nem desfeita automaticamente."
            }
            GitError::Invalid => "Solicitação Git inválida.",
            GitError::Stale => {
                "A pasta ou a consulta Git mudou. Atualize ou selecione a pasta novamente."
            }
            GitError::Busy => "Aguarde a consulta Git em andamento.",
            GitError::Unsupported => {
                "Operação Git não suportada para este formato ou arquivo. O status pode continuar disponível quando uma ação individual é recusada."
            }
            GitError::Limit => {
                "Limite Git excedido: 512 alterações, 256 KiB por texto, 64 MiB de metadados ou 20.000 entradas. Escolha um repositório menor."
            }
            GitError::Unavailable => {
                "Não foi possível consultar o Git. Atualize e tente novamente."
            }
            GitError::Missing => {
                "Git para Windows não encontrado na instalação padrão em Arquivos de Programas."
            }
            GitError::Timeout => "A consulta Git excedeu 15 segundos. Tente um repositório menor.",
        }
    }
}

impl From<ExplorerError> for GitError {
    /// An Explorer failure keeps its kind and shows the Git message of that kind.
    fn from(error: ExplorerError) -> Self {
        match error {
            ExplorerError::Invalid => GitError::Invalid,
            ExplorerError::Stale => GitError::Stale,
            ExplorerError::Busy => GitError::Busy,
            ExplorerError::Unsupported => GitError::Unsupported,
            ExplorerError::Limit => GitError::Limit,
            ExplorerError::Unavailable => GitError::Unavailable,
        }
    }
}

/// `GitFailureReason`: host-only categories; some have their own public message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitReason {
    Layout,
    Metadata,
    Configuration,
    Index,
    WorktreeRedirect,
    WorktreeSpecial,
    WorktreeRules,
    WorktreeBudget,
    HistoryMode,
    HistoryBinary,
    HistoryBlobSize,
}

impl GitReason {
    /// `reasons[reason]`; `None` falls back to the kind's message.
    pub fn message(self) -> Option<&'static str> {
        Some(match self {
            GitReason::HistoryMode => {
                "Comparação histórica indisponível para links simbólicos e submódulos."
            }
            GitReason::HistoryBinary => {
                "Comparação histórica indisponível para conteúdo binário ou texto fora de UTF-8."
            }
            GitReason::HistoryBlobSize => {
                "Comparação histórica indisponível: um dos textos excede 256 KiB."
            }
            GitReason::Layout => {
                "Formato de repositório não suportado: selecione uma raiz local com diretório .git próprio, sem worktree vinculado, repositório aninhado ou histórico raso."
            }
            GitReason::Metadata => {
                "Metadados Git recusados: link, redirecionamento de objetos, arquivo especial ou estrutura incompatível. Nenhum reparo automático foi feito."
            }
            GitReason::Configuration => {
                "Configuração Git não suportada: filtros, extensões ou redirecionamentos nativos exigem outro escopo seguro. Nenhum programa do projeto foi executado."
            }
            GitReason::Index => {
                "Formato ou caminho do índice Git não suportado para esta consulta."
            }
            GitReason::WorktreeRedirect => {
                "Um caminho visível redireciona a árvore de trabalho ou tem tipo de link que não pode ser confirmado com segurança. Dependências não rastreadas e ignoradas não são percorridas."
            }
            GitReason::WorktreeSpecial => {
                "A árvore de trabalho visível contém um arquivo ou nome não suportado. Entradas ignoradas não são abertas."
            }
            GitReason::WorktreeRules => {
                "As regras locais de ignore/atributos não puderam ser confirmadas com segurança. Confira links, tamanho ou alterações simultâneas nesses arquivos."
            }
            GitReason::WorktreeBudget => return None,
        })
    }
}

/// `GitFailure`: a kind and an optional host-only reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GitFailure {
    pub kind: GitError,
    pub reason: Option<GitReason>,
}

impl GitFailure {
    pub const fn new(kind: GitError) -> Self {
        Self { kind, reason: None }
    }
    pub const fn with(kind: GitError, reason: GitReason) -> Self {
        Self {
            kind,
            reason: Some(reason),
        }
    }
    pub const fn unsupported() -> Self {
        Self::new(GitError::Unsupported)
    }
    pub const fn limit() -> Self {
        Self::new(GitError::Limit)
    }
    pub const fn stale() -> Self {
        Self::new(GitError::Stale)
    }

    /// The public message: the reason's own message, else the kind's.
    pub fn message(self) -> &'static str {
        self.reason
            .and_then(GitReason::message)
            .unwrap_or_else(|| self.kind.message())
    }
}

impl From<GitError> for GitFailure {
    fn from(kind: GitError) -> Self {
        Self::new(kind)
    }
}

impl From<ExplorerError> for GitFailure {
    fn from(error: ExplorerError) -> Self {
        Self::new(error.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_override_only_where_a_message_is_defined() {
        let failure = GitFailure::with(GitError::Unsupported, GitReason::Configuration);
        assert!(
            failure
                .message()
                .starts_with("Configuração Git não suportada")
        );
        let budget = GitFailure::with(GitError::Limit, GitReason::WorktreeBudget);
        assert_eq!(budget.message(), GitError::Limit.message());
        assert_eq!(
            GitFailure::from(ExplorerError::Stale).message(),
            GitError::Stale.message()
        );
        for kind in [
            GitError::Invalid,
            GitError::Stale,
            GitError::Busy,
            GitError::Unsupported,
            GitError::Limit,
            GitError::Unavailable,
            GitError::Missing,
            GitError::NotRepository,
            GitError::Version,
            GitError::Timeout,
            GitError::Uncertain,
        ] {
            // Path-free: no drive letter, separator or placeholder.
            let message = kind.message();
            assert!(
                !message.contains(":\\") && !message.contains("{0}"),
                "{message}"
            );
        }
    }
}
