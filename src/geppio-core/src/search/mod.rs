//! Project search and Quick Open, the pure parts:
//!
//! - this module: the budgets, the excluded folders, query and filter validation, the
//!   statuses and the visible texts;
//! - [`text`]: literal single-line matching with optional Unicode simple case folding, line
//!   ends, UTF-16 columns and the snippet with its highlight;
//! - [`scan`]: the read-only project traversal over an injected file system ([`scan::ScanFs`]),
//!   its budgets and reasons, the content search job, the Quick Open inventory and the
//!   result pages;
//! - [`quick_open`]: the Quick Open ranking and its status line;
//! - [`replace`]: the filtered replacement's limits, span arithmetic, grouping, preview,
//!   receipts, review state and texts.
//!
//! The host implements [`scan::ScanFs`] with the Explorer's identity chains and runs the
//! traversal off the UI thread; nothing here touches the disk.

pub mod quick_open;
pub mod replace;
pub mod scan;
pub mod text;

/// `SEARCH_LIMITS`: the search budgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchLimits {
    /// Query length in UTF-16 units.
    pub query: usize,
    /// Folder levels below the root.
    pub depth: usize,
    /// Non-excluded children read per folder.
    pub children: usize,
    /// Entries visited per scan.
    pub entries: usize,
    /// Bytes per file.
    pub file_bytes: u64,
    /// Bytes read per scan.
    pub source_bytes: u64,
    /// Matches per scan.
    pub matches: usize,
    /// Serialized match data per scan.
    pub result_bytes: usize,
    /// Snippet length in UTF-16 units.
    pub snippet: usize,
    /// Matches per page.
    pub chunk_matches: usize,
    /// Serialized bytes per page.
    pub chunk_bytes: usize,
    /// Work per scan.
    pub deadline_ms: u64,
}

pub const SEARCH_LIMITS: SearchLimits = SearchLimits {
    query: 256,
    depth: 32,
    children: 512,
    entries: 4096,
    file_bytes: 1024 * 1024,
    source_bytes: 32 * 1024 * 1024,
    matches: 1000,
    result_bytes: 1024 * 1024,
    snippet: 240,
    chunk_matches: 100,
    chunk_bytes: 128 * 1024,
    deadline_ms: 30_000,
};

impl SearchLimits {
    /// Each budget lowered, never raised or zeroed.
    pub fn bounded(self) -> Option<Self> {
        let d = SEARCH_LIMITS;
        let ok = |v: usize, max: usize| (1..=max).contains(&v);
        let ok64 = |v: u64, max: u64| (1..=max).contains(&v);
        (ok(self.query, d.query)
            && ok(self.depth, d.depth)
            && ok(self.children, d.children)
            && ok(self.entries, d.entries)
            && ok64(self.file_bytes, d.file_bytes)
            && ok64(self.source_bytes, d.source_bytes)
            && ok(self.matches, d.matches)
            && ok(self.result_bytes, d.result_bytes)
            && ok(self.snippet, d.snippet)
            && ok(self.chunk_matches, d.chunk_matches)
            && ok(self.chunk_bytes, d.chunk_bytes)
            && ok64(self.deadline_ms, d.deadline_ms))
        .then_some(self)
    }
}

/// The search filter limits in UTF-16 units.
pub const PATH_LIMIT: usize = 512;
pub const EXTENSIONS_LIMIT: usize = 128;

/// Folders the traversal never enters, besides `.git` (`SEARCH_EXCLUDED_DIRECTORIES`).
pub const EXCLUDED_DIRECTORIES: &[&str] = &[
    "node_modules",
    "vendor",
    ".venv",
    "venv",
    "dist",
    "build",
    "out",
    "coverage",
];

/// The "Pastas excluídas" list: `.git` and the excluded folders.
pub fn excluded_directories() -> String {
    std::iter::once(".git")
        .chain(EXCLUDED_DIRECTORIES.iter().copied())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether a lowercased folder name is excluded (`.git` is excluded for every kind).
pub fn excluded_folder(lowercase: &str) -> bool {
    EXCLUDED_DIRECTORIES.contains(&lowercase)
}

/// UTF-16 length (`String.prototype.length`).
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A valid search or Quick Open query: 1..=256 UTF-16 units on one line,
/// without control characters or line and paragraph separators.
pub fn valid_query(query: &str) -> bool {
    let len = utf16_len(query);
    len > 0
        && len <= SEARCH_LIMITS.query
        && !query
            .chars()
            .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
}

/// The two "Filtrar arquivos" fields (`SearchFilters`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    pub path: String,
    pub extensions: String,
}

impl Filters {
    pub fn new(path: &str, extensions: &str) -> Self {
        Self {
            path: path.to_owned(),
            extensions: extensions.to_owned(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.path.is_empty() && self.extensions.is_empty()
    }
    pub fn valid(&self) -> bool {
        valid_filters(&self.path, &self.extensions)
    }
    /// The path filter is a literal relative file or a folder prefix
    /// ending in `/`; the extensions compare ASCII-case-insensitively after the last dot of
    /// a name that does not start with it.
    pub fn includes(&self, file: &str) -> bool {
        if !self.path.is_empty() {
            let inside = if self.path.ends_with('/') {
                file.starts_with(&self.path)
            } else {
                file == self.path
            };
            if !inside {
                return false;
            }
        }
        if self.extensions.is_empty() {
            return true;
        }
        let name = file.rsplit('/').next().unwrap_or(file);
        match name.rfind('.') {
            Some(dot) if dot > 0 => {
                let ext = name[dot + 1..].to_lowercase();
                self.extensions
                    .split(',')
                    .any(|e| e.trim().to_lowercase() == ext)
            }
            _ => false,
        }
    }
}

/// A literal relative path (a trailing `/` for folders, at most 32
/// segments, no `.`/`..` or Windows-reserved characters) and up to 12 comma-separated
/// extensions without dots.
pub fn valid_filters(path: &str, extensions: &str) -> bool {
    if utf16_len(path) > PATH_LIMIT || utf16_len(extensions) > EXTENSIONS_LIMIT {
        return false;
    }
    let path_ok = path.is_empty() || {
        let trimmed = path.strip_suffix('/').unwrap_or(path);
        let parts: Vec<&str> = trimmed.split('/').collect();
        parts.len() <= 32
            && parts.iter().all(|part| {
                !part.is_empty()
                    && *part != "."
                    && *part != ".."
                    && !part.chars().any(|c| {
                        matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                            || c.is_control()
                    })
            })
    };
    let extensions_ok = extensions.is_empty() || {
        let list: Vec<&str> = extensions.split(',').collect();
        list.len() <= 12
            && list.iter().all(|ext| {
                let ext = ext.trim();
                (1..=16).contains(&ext.len())
                    && ext
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            })
    };
    path_ok && extensions_ok
}

/// A job's status (`SearchPage['status']`), plus the session's own states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Starting,
    Running,
    Complete,
    Partial,
    Canceled,
    Canceling,
    Failed,
}

impl Status {
    /// The status labels of the search panel.
    pub fn label(self) -> &'static str {
        match self {
            Status::Idle => "",
            Status::Starting => "Iniciando busca",
            Status::Running => "Buscando",
            Status::Complete => "Busca concluída",
            Status::Partial => "Busca parcial",
            Status::Canceled => "Busca cancelada",
            Status::Canceling => "Cancelando busca",
            Status::Failed => "Falha na busca",
        }
    }
    /// The trace's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Starting => "starting",
            Status::Running => "running",
            Status::Complete => "complete",
            Status::Partial => "partial",
            Status::Canceled => "canceled",
            Status::Canceling => "canceling",
            Status::Failed => "failed",
        }
    }
}

/// The reasons a job reports (the traversal's, the search's and Quick Open's).
pub mod reason {
    pub const SKIPPED: &str =
        "Parte do conteúdo foi ignorada por limite, indisponibilidade ou formato não suportado.";
    pub const TIME: &str = "A busca atingiu o limite de tempo.";
    pub const ROOT: &str = "Não foi possível validar a pasta selecionada.";
    pub const ENTRIES: &str = "A busca atingiu o limite de entradas do projeto.";
    pub const READ_BUDGET: &str = "A busca atingiu o orçamento de leitura de arquivos.";
    pub const RESULTS: &str = "A busca atingiu o limite de resultados.";
    pub const CANCELED: &str =
        "Busca cancelada. Os resultados já encontrados continuam disponíveis.";
    pub const METADATA: &str = "Limite de metadados atingido.";
}

/// The panel's fixed texts.
pub mod texts {
    pub const TITLE: &str = "Busca no projeto";
    pub const QUERY: &str = "Texto a buscar";
    pub const QUERY_INVALID: &str =
        "Use até 256 caracteres UTF-16 em uma linha, sem caracteres de controle.";
    pub const MATCH_CASE: &str = "Diferenciar maiúsculas e minúsculas";
    pub const FILTERS: &str = "Filtrar arquivos";
    pub const PATH: &str = "Caminho relativo";
    pub const PATH_PLACEHOLDER: &str = "src/ ou src/editor.ts";
    pub const EXTENSIONS: &str = "Extensões";
    pub const EXTENSIONS_PLACEHOLDER: &str = "ts, txt";
    pub const FILTERS_INVALID: &str = "Use um caminho relativo literal, com / no fim para pastas. Separe as extensões por vírgula, sem ponto.";
    pub const START: &str = "Buscar";
    pub const CANCEL: &str = "Cancelar busca";
    pub const OPEN_WINDOW: &str = "Abrir busca em janela";
    pub const NO_PROJECT: &str = "Abra uma pasta no Explorador para buscar no projeto.";
    pub const POLICY: &str =
        "A busca lê os arquivos salvos no disco. Rascunhos do editor ficam de fora.";
    pub const EXCLUDED: &str = "Pastas excluídas";
    pub const REPLACE: &str = "Substituir ocorrências";
    pub const RESULTS: &str = "Resultados da busca";
    pub const ROOT_CHANGED: &str =
        "A pasta do projeto mudou. Abra a pasta novamente no Explorador.";
    pub const TREE_CHANGED: &str = "A árvore do projeto mudou. Busque novamente.";
    pub const UNAVAILABLE: &str =
        "Busca indisponível ou expirada. Confira o projeto e inicie outra busca.";
    pub const STALE_RESULT: &str =
        "Resultado de busca desatualizado. Confira o projeto e busque novamente.";
    pub const PRESERVED: &str =
        "A ocorrência se refere ao arquivo salvo no disco. O conteúdo da aba foi preservado.";
    pub const OPEN_FAILED: &str = "Não foi possível abrir o resultado da busca.";
}

/// The status line (`role="status"`): `{label} para “{query}”.`, the counts once a page
/// arrived, and the job's reason.
pub fn status_line(
    status: Status,
    submitted: &str,
    counts: Option<(usize, usize, usize)>,
    reason: Option<&str>,
) -> String {
    let mut line = format!("{} para “{submitted}”.", status.label());
    if let Some((found, files, skipped)) = counts {
        line.push_str(&format!(
            " Ocorrências: {found}. Arquivos pesquisados: {files}. Itens ignorados: {skipped}."
        ));
    }
    if let Some(reason) = reason {
        line.push(' ');
        line.push_str(reason);
    }
    line
}

/// `Abrir {file}, linha L, coluna C`: a result's accessible name.
pub fn result_label(file: &str, line: usize, column: usize) -> String {
    format!("Abrir {file}, linha {line}, coluna {column}")
}

/// Whether a root path lies at or beneath a `.git` component (`scope` refuses it).
pub fn inside_git(path: &str) -> bool {
    path.split('\\').any(|c| c.to_lowercase() == ".git")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_validation_matches_the_recorded_rules() {
        assert!(!valid_query(""));
        assert!(valid_query("fn main"));
        assert!(valid_query(&"é".repeat(256)));
        // An astral character takes two UTF-16 units.
        assert!(valid_query(&"😀".repeat(128)));
        assert!(!valid_query(&"😀".repeat(129)));
        assert!(!valid_query(&"a".repeat(257)));
        for bad in [
            "a\u{7}",
            "a\nb",
            "a\rb",
            "a\tb",
            "a\u{2028}b",
            "a\u{2029}b",
            "\u{85}",
        ] {
            assert!(!valid_query(bad), "{bad:?}");
        }
    }

    #[test]
    fn filters_validate_and_include_by_the_recorded_rules() {
        assert!(valid_filters("", ""));
        assert!(valid_filters("src/", "ts, txt"));
        assert!(valid_filters("src/editor.ts", "TS"));
        for path in [
            "/src", "src//a", "./src", "src/..", "a:b", "a*b", "a\\b", "a\u{1}",
        ] {
            assert!(!valid_filters(path, ""), "{path}");
        }
        assert!(valid_filters(&"a/".repeat(32), ""));
        assert!(!valid_filters(&"a/".repeat(33), ""));
        assert!(!valid_filters(&"a".repeat(513), ""));
        for extensions in [".ts", "ts,", "t s", &"a".repeat(17), "ç"] {
            assert!(!valid_filters("", extensions), "{extensions}");
        }
        assert!(valid_filters("", &["a"; 12].join(",")));
        assert!(!valid_filters("", &["a"; 13].join(",")));

        let f = Filters::new("src/", "ts, TXT");
        assert!(f.includes("src/main.ts"));
        assert!(f.includes("src/util/MANUAL.TxT"));
        assert!(!f.includes("srcx/main.ts"));
        assert!(!f.includes("docs/guia.ts"));
        assert!(!f.includes("src/.ts"));
        assert!(!f.includes("src/Makefile"));
        let exact = Filters::new("src/main.ts", "");
        assert!(exact.includes("src/main.ts"));
        assert!(!exact.includes("src/main.tsx"));
        // The path filter is case-sensitive.
        assert!(!Filters::new("SRC/", "").includes("src/main.ts"));
        assert!(Filters::default().includes(".env"));
        assert!(Filters::default().is_empty());
    }

    #[test]
    fn labels_and_status_line() {
        assert_eq!(
            excluded_directories(),
            ".git, node_modules, vendor, .venv, venv, dist, build, out, coverage"
        );
        assert!(excluded_folder("node_modules"));
        assert!(!excluded_folder(".git"));
        assert_eq!(
            status_line(Status::Complete, "valor", Some((12, 8, 0)), None),
            "Busca concluída para “valor”. Ocorrências: 12. Arquivos pesquisados: 8. Itens ignorados: 0."
        );
        assert_eq!(
            status_line(Status::Starting, "x", None, None),
            "Iniciando busca para “x”."
        );
        assert_eq!(
            status_line(
                Status::Canceled,
                "x",
                Some((1, 2, 3)),
                Some(reason::CANCELED)
            ),
            "Busca cancelada para “x”. Ocorrências: 1. Arquivos pesquisados: 2. Itens ignorados: 3. Busca cancelada. Os resultados já encontrados continuam disponíveis."
        );
        assert_eq!(
            result_label("src/main.ts", 4, 10),
            "Abrir src/main.ts, linha 4, coluna 10"
        );
        assert!(inside_git(r"C:\p\.GIT\objects"));
        assert!(!inside_git(r"C:\p\.github"));
        assert!(SEARCH_LIMITS.bounded().is_some());
        let zero = SearchLimits {
            matches: 0,
            ..SEARCH_LIMITS
        };
        assert!(zero.bounded().is_none());
        let raised = SearchLimits {
            depth: 33,
            ..SEARCH_LIMITS
        };
        assert!(raised.bounded().is_none());
    }
}
