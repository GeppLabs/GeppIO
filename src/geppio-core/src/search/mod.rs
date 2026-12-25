//! Project search and Quick Open, the pure parts:
//!
//! - this module: the budgets, the excluded folders, query and filter validation, the
//!   statuses and the visible texts;
//! - [`text`]: literal single-line matching with optional Unicode simple case folding, line
//!   ends, character columns and the snippet with its highlight;
//! - [`scan`]: the read-only project traversal over an injected file system ([`scan::ScanFs`]),
//!   its budgets and reasons, the content search job with its readers ([`scan::ReadFs`]), the
//!   Quick Open inventory and the result pages;
//! - `inventory`: the files of a project as Quick Open holds them;
//! - [`quick_open`]: the Quick Open ranking and its status line;
//! - [`replace`]: the filtered replacement's limits, span arithmetic, grouping, preview,
//!   receipts, review state and texts.
//!
//! The host implements both with the Explorer's identity chains and runs the traversal off the UI
//! thread; nothing here touches the disk.

mod inventory;
pub mod quick_open;
pub mod replace;
pub mod scan;
pub mod text;

use geppio_i18n::{Msg, Text, TextArg};

use crate::explorer::limits as explorer;

/// `SEARCH_LIMITS`: the search budgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchLimits {
    /// Query length in characters.
    pub query: usize,
    /// Folder levels below the root, as deep as the Explorer lists.
    pub depth: usize,
    /// Entries visited per scan, as many as the Explorer holds.
    pub entries: usize,
    /// Bytes of the names of those entries, which the Explorer never holds more of.
    pub names: usize,
    /// Folders that Git ignores and that wait for the end of the walk ([`scan::Job::ignored_last`]);
    /// one more is walked in its place. A status names some 10,000 whose paths take a hundred bytes
    /// each, and up to 200,000 with short ones ([`crate::git::limits::ANSWERS`]). So this many has
    /// room for all of an ordinary project, and keeps what waits to some ten megabytes.
    pub kept: usize,
    /// Bytes per file.
    pub file_bytes: u64,
    /// Matches per scan.
    pub matches: usize,
    /// Snippet length in characters.
    pub snippet: usize,
    /// Matches the scan pushes to the window at once, and the most the window applies in
    /// one turn of its thread.
    pub batch: usize,
    /// Work per scan.
    pub deadline_ms: u64,
}

pub const SEARCH_LIMITS: SearchLimits = SearchLimits {
    query: 256,
    depth: explorer::DEPTH,
    entries: explorer::TOTAL,
    names: explorer::HELD_BYTES,
    kept: 16 * 1024,
    file_bytes: 1024 * 1024,
    matches: 1000,
    snippet: 240,
    batch: 100,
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
            && ok(self.entries, d.entries)
            && ok(self.names, d.names)
            && ok(self.kept, d.kept)
            && ok64(self.file_bytes, d.file_bytes)
            && ok(self.matches, d.matches)
            && ok(self.snippet, d.snippet)
            && ok(self.batch, d.batch)
            && ok64(self.deadline_ms, d.deadline_ms))
        .then_some(self)
    }
}

/// The search filter limits in characters.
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

/// A valid search or Quick Open query: 1..=256 characters on one line,
/// without control characters or line and paragraph separators.
pub fn valid_query(query: &str) -> bool {
    let len = query.chars().count();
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
    /// Whether a file right in `folder`, its path below the root with a `/` at its end, or empty at
    /// the root, can be one that [`Self::includes`]: the filter by path refuses a whole folder.
    pub fn reaches(&self, folder: &str) -> bool {
        match self.path.rfind('/') {
            _ if self.path.is_empty() => true,
            Some(end) if end + 1 == self.path.len() => folder.starts_with(&self.path),
            Some(end) => folder == &self.path[..=end],
            None => folder.is_empty(),
        }
    }
    /// Whether the filter by path names `folder`, a path like that and not the root's: it asks for
    /// the folder or for something in it.
    pub fn names(&self, folder: &str) -> bool {
        self.path.starts_with(folder)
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
    if path.chars().count() > PATH_LIMIT || extensions.chars().count() > EXTENSIONS_LIMIT {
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
    /// The status labels of the search panel; idle has none.
    pub fn label(self) -> Option<Msg> {
        match self {
            Status::Idle => None,
            Status::Starting => Some(Msg::SearchStatusStarting),
            Status::Running => Some(Msg::SearchStatusRunning),
            Status::Complete => Some(Msg::SearchStatusComplete),
            Status::Partial => Some(Msg::SearchStatusPartial),
            Status::Canceled => Some(Msg::SearchStatusCanceled),
            Status::Canceling => Some(Msg::SearchStatusCanceling),
            Status::Failed => Some(Msg::SearchStatusFailed),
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
    use geppio_i18n::Msg;

    pub const SKIPPED: Msg = Msg::SearchReasonSkipped;
    pub const TIME: Msg = Msg::SearchReasonTime;
    pub const ROOT: Msg = Msg::SearchReasonRoot;
    pub const ENTRIES: Msg = Msg::SearchReasonEntries;
    pub const RESULTS: Msg = Msg::SearchReasonResults;
    pub const CANCELED: Msg = Msg::SearchReasonCanceled;
}

/// The panel's fixed texts.
pub mod texts {
    use geppio_i18n::Msg;

    pub const TITLE: Msg = Msg::SearchTitle;
    pub const QUERY: Msg = Msg::SearchQuery;
    pub const QUERY_INVALID: Msg = Msg::SearchQueryInvalid;
    pub const MATCH_CASE: Msg = Msg::SearchMatchCase;
    pub const FILTERS: Msg = Msg::SearchFilters;
    pub const PATH: Msg = Msg::SearchPath;
    pub const PATH_PLACEHOLDER: Msg = Msg::SearchPathPlaceholder;
    pub const EXTENSIONS: Msg = Msg::SearchExtensions;
    /// File extensions as an example of the field's format, the same in every language.
    pub const EXTENSIONS_PLACEHOLDER: &str = "ts, txt";
    pub const FILTERS_INVALID: Msg = Msg::SearchFiltersInvalid;
    pub const START: Msg = Msg::SearchStart;
    pub const CANCEL: Msg = Msg::SearchCancel;
    pub const OPEN_WINDOW: Msg = Msg::SearchOpenWindow;
    pub const NO_PROJECT: Msg = Msg::SearchNoProject;
    pub const POLICY: Msg = Msg::SearchPolicy;
    pub const EXCLUDED: Msg = Msg::SearchExcluded;
    pub const RESULTS: Msg = Msg::SearchResults;
    pub const TREE_CHANGED: Msg = Msg::SearchTreeChanged;
    pub const UNAVAILABLE: Msg = Msg::SearchUnavailable;
    pub const STALE_RESULT: Msg = Msg::SearchStaleResult;
    pub const PRESERVED: Msg = Msg::SearchPreserved;
}

/// The status line (`role="status"`): `{label} para “{query}”.`, then, once a page arrived,
/// its counts (found, files searched, skipped) and its reason.
pub fn status_line(
    status: Status,
    submitted: &str,
    page: Option<(usize, usize, usize, Option<Msg>)>,
) -> Text {
    // Idle has no label; its line keeps an empty one.
    let label = status
        .label()
        .map_or_else(|| TextArg::Plain(String::new()), TextArg::from);
    let Some((found, files, skipped, reason)) = page else {
        return Text::new(Msg::SearchStatusLine).arg(label).arg(submitted);
    };
    let msg = match reason {
        Some(_) => Msg::SearchStatusLineCountsReason,
        None => Msg::SearchStatusLineCounts,
    };
    let line = Text::new(msg)
        .arg(label)
        .arg(submitted)
        .arg(found)
        .arg(files)
        .arg(skipped);
    match reason {
        Some(reason) => line.arg(reason),
        None => line,
    }
}

/// `Abrir {file}, linha L, coluna C`: a result's accessible name.
pub fn result_label(file: &str, line: usize, column: usize) -> Text {
    Text::new(Msg::SearchOpenResultNamed)
        .arg(file)
        .arg(line)
        .arg(column)
}

/// Whether a root path lies at or beneath a `.git` component (`scope` refuses it).
pub fn inside_git(path: &str) -> bool {
    path.split('\\').any(|c| c.to_lowercase() == ".git")
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::Locale;

    #[test]
    fn query_validation_matches_the_recorded_rules() {
        assert!(!valid_query(""));
        assert!(valid_query("fn main"));
        assert!(valid_query(&"é".repeat(256)));
        // Characters are counted, whatever their UTF-16 length.
        assert!(valid_query(&"😀".repeat(256)));
        assert!(!valid_query(&"😀".repeat(257)));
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
        assert!(valid_filters(&"😀".repeat(512), ""));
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
        let pt = |text: Text| text.render(Locale::PtBr);
        assert_eq!(
            pt(status_line(
                Status::Complete,
                "valor",
                Some((12, 8, 0, None))
            )),
            "Busca concluída para “valor”. Ocorrências: 12. Arquivos pesquisados: 8. Itens ignorados: 0."
        );
        assert_eq!(
            pt(status_line(Status::Starting, "x", None)),
            "Iniciando busca para “x”."
        );
        assert_eq!(pt(status_line(Status::Idle, "x", None)), " para “x”.");
        assert_eq!(
            pt(status_line(
                Status::Canceled,
                "x",
                Some((1, 2, 3, Some(reason::CANCELED)))
            )),
            "Busca cancelada para “x”. Ocorrências: 1. Arquivos pesquisados: 2. Itens ignorados: 3. Busca cancelada. Os resultados já encontrados continuam disponíveis."
        );
        let en = |text: Text| text.render(Locale::En);
        assert_eq!(
            en(status_line(
                Status::Complete,
                "valor",
                Some((1, 1, 0, None))
            )),
            "Search complete for “valor”. Matches: 1. Files searched: 1. Items skipped: 0."
        );
        assert_eq!(
            pt(result_label("src/main.ts", 4, 10)),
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
