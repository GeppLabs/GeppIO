//! The project reports, the pure parts: the strict reader of `.geppio/tools.json`
//! (`kind` `geppio-project-reports`, `version` 1, `docs/architecture/data.md`), its limits,
//! the memory-only session of one authorized root and the window's texts. The host reads the
//! file under the project grant and hands the bytes here.
//!
//! - **Reader**: at most 64 KiB of strict UTF-8 (one leading byte-order mark is skipped), one
//!   JSON object with unique keys in every object, exactly the fields of version 1, eight
//!   reports of eight blocks, safe unique ids of up to 64 characters, titles of 80 UTF-16
//!   units, text blocks of 4,096, list items, headers and cells of 256, lists of 50 items,
//!   tables of six columns and 50 rows as wide as the header, and 1,000 list items, headers
//!   and cells in the file. Any breach invalidates the whole read; values stay literal text.
//! - **Session**: one read when a root is selected or restored, then only on "Atualizar";
//!   a changed or closed root clears the snapshot and makes older replies stale; a confirmed
//!   missing file clears the list; a read error on the same root keeps the last snapshot as
//!   stale.
use geppio_i18n::{Msg, Text};
use serde::{Deserialize, Serialize};

use crate::search::utf16_len;
use crate::stored::{self, Format};

/// `WORKSPACE_TOOLS_LIMITS`.
pub mod limits {
    /// Bytes of the whole file.
    pub const BYTES: usize = geppio_fs::limits::PROJECT_REPORTS;
    pub const REPORTS: usize = 8;
    pub const BLOCKS: usize = 8;
    /// UTF-16 units of a title.
    pub const TITLE: usize = 80;
    /// UTF-16 units of a text block.
    pub const TEXT: usize = 4096;
    /// UTF-16 units of a list item, a header or a cell.
    pub const ITEM: usize = 256;
    /// Items of a list.
    pub const ITEMS: usize = 50;
    pub const COLUMNS: usize = 6;
    pub const ROWS: usize = 50;
    /// List items, headers and cells across the file.
    pub const CELLS: usize = 1000;
}

/// The fixed path below the project root, as the window names it.
pub const FILE: &str = ".geppio/tools.json";
/// The fixed folder and file names the host joins under the authorized root.
pub const FOLDER_NAME: &str = ".geppio";
pub const FILE_NAME: &str = "tools.json";
/// The format of the file.
pub const FORMAT: Format = Format {
    kind: "geppio-project-reports",
    version: 1,
    max_bytes: limits::BYTES,
};

/// One block of a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text(String),
    List(Vec<String>),
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

/// One report (`WorkspaceToolReport`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub id: String,
    pub title: String,
    pub blocks: Vec<Block>,
}

/// The reader's only refusal: the file is invalid or above the limits (the window shows
/// [`texts::READ_ERROR`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;

/// Version 1 of the file, as written.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileV1 {
    kind: String,
    version: u32,
    reports: Vec<ReportV1>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReportV1 {
    id: String,
    title: String,
    blocks: Vec<BlockV1>,
}

/// A block names its `type`.
#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum BlockV1 {
    Text {
        text: String,
    },
    List {
        items: Vec<String>,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

/// A safe id: `[a-z][a-z0-9]*` in parts joined by single `.` or `-`, at most 64 characters,
/// and no device name (`con`, `prn`, `aux`, `nul`, `com1`…`lpt9`) before the first dot.
pub fn safe_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    let shape = !bytes.is_empty() && bytes[0].is_ascii_lowercase() && {
        let mut previous_separator = false;
        let mut ok = true;
        for &b in &bytes[1..] {
            if b == b'.' || b == b'-' {
                if previous_separator {
                    ok = false;
                    break;
                }
                previous_separator = true;
            } else if b.is_ascii_lowercase() || b.is_ascii_digit() {
                previous_separator = false;
            } else {
                ok = false;
                break;
            }
        }
        ok && !previous_separator
    };
    let reserved = {
        let head = value.split('.').next().unwrap_or("");
        matches!(head, "con" | "prn" | "aux" | "nul")
            || (head.len() == 4
                && (head.starts_with("com") || head.starts_with("lpt"))
                && matches!(head.as_bytes()[3], b'1'..=b'9'))
    };
    shape && value.len() <= 64 && !reserved
}

/// At most `max` UTF-16 units.
fn bounded(text: String, max: usize) -> Result<String, Invalid> {
    if utf16_len(&text) > max {
        return Err(Invalid);
    }
    Ok(text)
}

/// The file-wide cell budget.
struct Cells(usize);

impl Cells {
    /// At most `max` strings of [`limits::ITEM`] units, charged to the budget.
    fn strings(&mut self, items: Vec<String>, max: usize) -> Result<Vec<String>, Invalid> {
        if items.len() > max {
            return Err(Invalid);
        }
        self.0 += items.len();
        if self.0 > limits::CELLS {
            return Err(Invalid);
        }
        items
            .into_iter()
            .map(|item| bounded(item, limits::ITEM))
            .collect()
    }

    fn block(&mut self, block: BlockV1) -> Result<Block, Invalid> {
        Ok(match block {
            BlockV1::Text { text } => Block::Text(bounded(text, limits::TEXT)?),
            BlockV1::List { items } => Block::List(self.strings(items, limits::ITEMS)?),
            BlockV1::Table { columns, rows } => {
                let columns = self.strings(columns, limits::COLUMNS)?;
                if rows.len() > limits::ROWS {
                    return Err(Invalid);
                }
                let rows = rows
                    .into_iter()
                    .map(|row| {
                        let cells = self.strings(row, columns.len())?;
                        if cells.len() != columns.len() {
                            return Err(Invalid);
                        }
                        Ok(cells)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Block::Table { columns, rows }
            }
        })
    }
}

/// The reports, or [`Invalid`] for any breach.
pub fn parse(bytes: &[u8]) -> Result<Vec<Report>, Invalid> {
    if bytes.len() > limits::BYTES {
        return Err(Invalid);
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| Invalid)?;
    let file: FileV1 = stored::read(text, &FORMAT).map_err(|_| Invalid)?;
    if file.reports.len() > limits::REPORTS {
        return Err(Invalid);
    }
    let mut cells = Cells(0);
    let mut ids: Vec<String> = Vec::new();
    let mut reports = Vec::new();
    for report in file.reports {
        if !safe_id(&report.id) || ids.contains(&report.id) {
            return Err(Invalid);
        }
        ids.push(report.id.clone());
        let title = bounded(report.title, limits::TITLE)?;
        if report.blocks.len() > limits::BLOCKS {
            return Err(Invalid);
        }
        let blocks = report
            .blocks
            .into_iter()
            .map(|block| cells.block(block))
            .collect::<Result<Vec<_>, _>>()?;
        reports.push(Report {
            id: report.id,
            title,
            blocks,
        });
    }
    Ok(reports)
}

/// The window's texts.
pub mod texts {
    use geppio_i18n::Msg;

    pub const TITLE: Msg = Msg::ReportsTitle;
    pub const OPEN_WINDOW: Msg = Msg::ReportsOpenWindow;
    pub const REPORT: Msg = Msg::ReportsReport;
    pub const REFRESH: Msg = Msg::CommonRefresh;
    pub const TABLE: Msg = Msg::ReportsTable;
    pub const READING: Msg = Msg::ReportsReading;
    pub const NO_ROOT: Msg = Msg::ReportsNoRoot;
    /// "Desatualizado. {error}".
    pub const STALE: Msg = Msg::ReportsStale;
    pub const MISSING: Msg = Msg::ReportsMissing;
    pub const EMPTY: Msg = Msg::ReportsEmpty;
    /// "Última leitura: {date and time}", the date written by the view in its language.
    pub const LAST_READ: Msg = Msg::ReportsLastRead;
    /// A read that failed on a root that still validates.
    pub const READ_ERROR: Msg = Msg::ReportsReadError;
    /// The root's authorization went (`expired`).
    pub const EXPIRED: Msg = Msg::ReportsExpired;
}

/// `state.status`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Ready,
    Missing,
    Error,
    Stale,
}

impl Status {
    /// The trace's name.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Idle => "idle",
            Status::Ready => "ready",
            Status::Missing => "missing",
            Status::Error => "error",
            Status::Stale => "stale",
        }
    }
}

/// What a read of the fixed file returned (`WorkspaceToolsResult`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadResult {
    /// The file parsed.
    Ready(Vec<Report>),
    /// The folder or the file is confirmed absent.
    Missing,
    /// The file could not be read or parsed while the root still validated.
    Failed,
    /// The root's authorization went.
    Expired,
}

/// The session of one window (`WorkspaceToolsSession`): the root it belongs to, the last
/// snapshot and whether a read runs. `generation` changes with the root, so a reply to an
/// older read applies nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub root: Option<u64>,
    pub reports: Vec<Report>,
    pub selected: Option<String>,
    pub status: Status,
    pub reading: bool,
    /// Milliseconds since 1970 UTC of the last successful read.
    pub last_read: Option<f64>,
    pub error: Option<Msg>,
    pub generation: u64,
}

impl Session {
    /// The root changed (`connect`'s sync): the snapshot goes and older replies are stale.
    /// Returns whether a read is due (a root is selected).
    pub fn sync(&mut self, root: Option<u64>) -> bool {
        if root == self.root {
            return false;
        }
        let generation = self.generation + 1;
        *self = Session {
            root,
            generation,
            ..Session::default()
        };
        root.is_some()
    }

    /// `refresh()` may start: a root and no read running. The caller then reads with the
    /// returned generation.
    pub fn begin(&mut self) -> Option<u64> {
        if self.root.is_none() || self.reading {
            return None;
        }
        self.reading = true;
        Some(self.generation)
    }

    /// The reply of the read started under `generation`, received at `now`; an older reply
    /// (another root, or a reset) applies nothing.
    pub fn finish(&mut self, generation: u64, result: ReadResult, now: f64) -> bool {
        if generation != self.generation || self.root.is_none() {
            return false;
        }
        match result {
            ReadResult::Expired => {
                *self = Session {
                    root: self.root,
                    generation: self.generation,
                    status: Status::Error,
                    error: Some(texts::EXPIRED),
                    ..Session::default()
                };
            }
            ReadResult::Failed => self.failed(texts::READ_ERROR),
            ReadResult::Missing => {
                *self = Session {
                    root: self.root,
                    generation: self.generation,
                    status: Status::Missing,
                    ..Session::default()
                };
            }
            ReadResult::Ready(reports) => {
                let selected = self
                    .selected
                    .clone()
                    .filter(|id| reports.iter().any(|r| r.id == *id))
                    .or_else(|| reports.first().map(|r| r.id.clone()));
                self.reports = reports;
                self.selected = selected;
                self.reading = false;
                self.status = Status::Ready;
                self.error = None;
                self.last_read = Some(now);
            }
        }
        true
    }

    /// `failed(error)`: the last snapshot stays, stale once a read succeeded.
    pub fn failed(&mut self, error: Msg) {
        self.error = Some(error);
        self.reading = false;
        self.status = if self.last_read.is_none() {
            Status::Error
        } else {
            Status::Stale
        };
    }

    /// `select(id)`: another listed report.
    pub fn select(&mut self, id: &str) -> bool {
        if self.selected.as_deref() == Some(id) || !self.reports.iter().any(|r| r.id == id) {
            return false;
        }
        self.selected = Some(id.to_owned());
        true
    }

    /// The selected report (`reports.find(id === selected)`).
    pub fn report(&self) -> Option<&Report> {
        let id = self.selected.as_deref()?;
        self.reports.iter().find(|r| r.id == id)
    }

    /// The status paragraph (`None` for none).
    pub fn message(&self) -> Option<Text> {
        let msg = if self.reading {
            texts::READING
        } else if self.root.is_none() {
            texts::NO_ROOT
        } else if self.status == Status::Stale {
            let error = Text::new(texts::STALE);
            return Some(match self.error {
                Some(reason) => error.arg(reason),
                None => error.arg(""),
            });
        } else if let Some(error) = self.error {
            error
        } else if self.status == Status::Missing {
            texts::MISSING
        } else if self.reports.is_empty() {
            texts::EMPTY
        } else {
            return None;
        };
        Some(Text::new(msg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The capture's document.
    const SAMPLE: &str = r#"{
  "kind": "geppio-project-reports",
  "version": 1,
  "reports": [
    {
      "id": "qualidade",
      "title": "Qualidade",
      "blocks": [
        { "type": "text", "text": "Resumo da validação do projeto." },
        { "type": "list", "items": ["Build concluído", "Testes executados"] },
        { "type": "table", "columns": ["Verificação", "Resultado"], "rows": [["Testes", "12/12"], ["Lint", "sem avisos"]] }
      ]
    },
    { "id": "entrega", "title": "Entrega", "blocks": [{ "type": "text", "text": "Pacote pronto para revisão." }] }
  ]
}
"#;

    fn doc(reports: &str) -> String {
        format!(r#"{{"kind":"geppio-project-reports","version":1,"reports":[{reports}]}}"#)
    }

    fn report(id: &str, blocks: &str) -> String {
        format!(r#"{{"id":"{id}","title":"T","blocks":[{blocks}]}}"#)
    }

    fn strings(n: usize, len: usize) -> String {
        let one = format!("\"{}\"", "a".repeat(len));
        vec![one; n].join(",")
    }

    fn ok(text: &str) -> bool {
        parse(text.as_bytes()).is_ok()
    }

    #[test]
    fn the_sample_parses_with_every_block_kind() {
        let reports = parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].id, "qualidade");
        assert_eq!(reports[0].title, "Qualidade");
        assert_eq!(
            reports[0].blocks,
            vec![
                Block::Text("Resumo da validação do projeto.".into()),
                Block::List(vec!["Build concluído".into(), "Testes executados".into()]),
                Block::Table {
                    columns: vec!["Verificação".into(), "Resultado".into()],
                    rows: vec![
                        vec!["Testes".into(), "12/12".into()],
                        vec!["Lint".into(), "sem avisos".into()]
                    ],
                },
            ]
        );
        // A leading mark is skipped, as `TextDecoder` does.
        let mut marked = vec![0xef, 0xbb, 0xbf];
        marked.extend_from_slice(SAMPLE.as_bytes());
        assert_eq!(parse(&marked).unwrap(), reports);
        // Values stay literal: markup is text.
        let literal = doc(&report("a", r#"{"type":"text","text":"<b>x</b>\n  y"}"#));
        assert_eq!(
            parse(literal.as_bytes()).unwrap()[0].blocks,
            vec![Block::Text("<b>x</b>\n  y".into())]
        );
    }

    #[test]
    fn shape_versions_keys_and_encoding() {
        assert!(ok(&doc("")));
        // Unsupported versions and kinds.
        for version in ["2", "0", "\"1\"", "1.5", "1.0", "true", "null"] {
            assert!(!ok(&format!(
                r#"{{"kind":"geppio-project-reports","version":{version},"reports":[]}}"#
            )));
        }
        assert!(!ok(r#"{"schemaVersion":1,"reports":[]}"#));
        assert!(!ok(
            r#"{"kind":"geppio-workbench","version":1,"reports":[]}"#
        ));
        // Unknown and missing keys at every level.
        assert!(!ok(
            r#"{"kind":"geppio-project-reports","version":1,"reports":[],"extra":0}"#
        ));
        assert!(!ok(r#"{"kind":"geppio-project-reports","version":1}"#));
        assert!(!ok(&doc(r#"{"id":"a","title":"T","blocks":[],"x":1}"#)));
        assert!(!ok(&doc(r#"{"id":"a","title":"T"}"#)));
        assert!(!ok(&doc(&report(
            "a",
            r#"{"type":"text","text":"x","x":1}"#
        ))));
        assert!(!ok(&doc(&report(
            "a",
            r#"{"type":"list","items":[],"x":1}"#
        ))));
        assert!(!ok(&doc(&report(
            "a",
            r#"{"type":"table","columns":[],"rows":[],"x":1}"#
        ))));
        assert!(!ok(&doc(&report("a", r#"{"type":"chart","text":"x"}"#))));
        assert!(!ok(&doc(&report("a", r#"{"text":"x"}"#))));
        assert!(!ok(&doc(&report("a", r#"["text"]"#))));
        assert!(!ok(&doc(&report("a", r#"["text","x"]"#))));
        assert!(!ok(&doc(r#"["a","T",[]]"#)));
        // Duplicate keys, anywhere.
        assert!(!ok(
            r#"{"kind":"geppio-project-reports","version":1,"version":1,"reports":[]}"#
        ));
        assert!(!ok(&doc(r#"{"id":"a","id":"b","title":"T","blocks":[]}"#)));
        assert!(!ok(&doc(&report(
            "a",
            r#"{"type":"text","text":"x","text":"y"}"#
        ))));
        // Malformed UTF-8 and JSON.
        let mut bad = doc("").into_bytes();
        bad.insert(1, 0xff);
        assert!(parse(&bad).is_err());
        assert!(!ok("{"));
        assert!(!ok("[]"));
        assert!(!ok(""));
        // Nested too deeply.
        let deep = doc(&report(
            "a",
            &format!(
                r#"{{"type":"list","items":{}{}}}"#,
                "[".repeat(70),
                "]".repeat(70)
            ),
        ));
        assert!(!ok(&deep));
        // Wrong value types.
        assert!(!ok(
            r#"{"kind":"geppio-project-reports","version":1,"reports":{}}"#
        ));
        assert!(!ok(&doc(r#"{"id":"a","title":1,"blocks":[]}"#)));
        assert!(!ok(&doc(&report("a", r#"{"type":"list","items":[1]}"#))));
    }

    #[test]
    fn ids_are_safe_and_unique() {
        assert!(ok(&doc(&report("a.b-c9", ""))));
        assert!(ok(&doc(&report(&format!("a{}", "b".repeat(63)), ""))));
        assert!(!ok(&doc(&report(&format!("a{}", "b".repeat(64)), ""))));
        for id in ["", "A", "9a", "a..b", "a-", "a_b", "con", "lpt1.x"] {
            assert!(!ok(&doc(&report(id, ""))), "{id}");
        }
        assert!(!ok(&doc(&format!(
            "{},{}",
            report("a", ""),
            report("a", "")
        ))));
        assert!(!ok(&doc(r#"{"id":1,"title":"T","blocks":[]}"#)));
    }

    #[test]
    fn every_count_and_length_limit() {
        let many = |n: usize| {
            (0..n)
                .map(|i| report(&format!("r{i}"), ""))
                .collect::<Vec<_>>()
                .join(",")
        };
        assert!(ok(&doc(&many(8))));
        assert!(!ok(&doc(&many(9))));
        let text = r#"{"type":"text","text":"x"}"#;
        assert!(ok(&doc(&report("a", &[text; 8].join(",")))));
        assert!(!ok(&doc(&report("a", &[text; 9].join(",")))));
        // Titles: 80 UTF-16 units (an astral character takes two).
        let titled = |t: &str| doc(&format!(r#"{{"id":"a","title":"{t}","blocks":[]}}"#));
        assert!(ok(&titled(&"é".repeat(80))));
        assert!(!ok(&titled(&"é".repeat(81))));
        assert!(ok(&titled(&"😀".repeat(40))));
        assert!(!ok(&titled(&"😀".repeat(41))));
        // Text blocks: 4,096 units.
        let text_of = |n: usize| {
            doc(&report(
                "a",
                &format!(r#"{{"type":"text","text":"{}"}}"#, "a".repeat(n)),
            ))
        };
        assert!(ok(&text_of(4096)));
        assert!(!ok(&text_of(4097)));
        // Lists: 50 items of 256 units.
        let list_of = |n: usize, len: usize| {
            doc(&report(
                "a",
                &format!(r#"{{"type":"list","items":[{}]}}"#, strings(n, len)),
            ))
        };
        assert!(ok(&list_of(50, 256)));
        assert!(!ok(&list_of(51, 1)));
        assert!(!ok(&list_of(1, 257)));
        // Tables: six columns, 50 rows, each as wide as the header, cells of 256 units.
        let table = |columns: usize, rows: usize, width: usize, len: usize| {
            let row = format!("[{}]", strings(width, len));
            doc(&report(
                "a",
                &format!(
                    r#"{{"type":"table","columns":[{}],"rows":[{}]}}"#,
                    strings(columns, 1),
                    vec![row; rows].join(",")
                ),
            ))
        };
        assert!(ok(&table(6, 50, 6, 100)));
        assert!(ok(&table(2, 1, 2, 256)));
        assert!(!ok(&table(7, 1, 7, 1)));
        assert!(!ok(&table(2, 51, 2, 1)));
        assert!(!ok(&table(2, 1, 1, 1)));
        assert!(!ok(&table(2, 1, 3, 1)));
        assert!(!ok(&table(2, 1, 2, 257)));
        assert!(!ok(&table(2, 1, 0, 1)));
        assert!(ok(&table(0, 1, 0, 1)));
    }

    #[test]
    fn the_combined_cell_budget_and_the_byte_limit() {
        // 1,000 strings across the file: 3 reports × 6 tables × (6 + 50·… ) would be too big
        // for 64 KiB, so lists carry the budget: 20 lists of 50 items is exactly 1,000.
        let list = format!(r#"{{"type":"list","items":[{}]}}"#, strings(50, 1));
        let report_of = |id: &str, n: usize| report(id, &vec![list.clone(); n].join(","));
        let exact = doc(&[report_of("a", 8), report_of("b", 8), report_of("c", 4)].join(","));
        assert!(ok(&exact));
        let over = doc(&[
            report_of("a", 8),
            report_of("b", 8),
            report_of("c", 4),
            report("d", r#"{"type":"list","items":["x"]}"#),
        ]
        .join(","));
        assert!(!ok(&over));
        // Headers and cells count too.
        let table = format!(
            r#"{{"type":"table","columns":[{}],"rows":[{}]}}"#,
            strings(6, 1),
            vec![format!("[{}]", strings(6, 1)); 50].join(",")
        );
        // 306 per table: three tables fit, a fourth crosses 1,000.
        assert!(ok(&doc(&report("a", &vec![table.clone(); 3].join(",")))));
        assert!(!ok(&doc(&report("a", &vec![table; 4].join(",")))));
        // 64 KiB.
        let padded = |n: usize| {
            let base = doc("");
            let mut text = base.clone();
            text.insert_str(1, &" ".repeat(n - base.len()));
            text
        };
        assert!(ok(&padded(limits::BYTES)));
        assert!(!ok(&padded(limits::BYTES + 1)));
    }

    fn sample() -> Vec<Report> {
        parse(SAMPLE.as_bytes()).unwrap()
    }

    /// The status paragraph as pt-BR shows it ("" for none).
    fn message(s: &Session) -> String {
        s.message()
            .map(|m| m.render(geppio_i18n::Locale::PtBr))
            .unwrap_or_default()
    }

    #[test]
    fn the_session_reads_once_per_root_and_keeps_stale_snapshots() {
        let mut s = Session::default();
        assert_eq!(s.message(), Some(Text::new(texts::NO_ROOT)));
        assert!(!s.sync(None));
        assert_eq!(s.begin(), None);
        // A root: one read is due.
        assert!(s.sync(Some(1)));
        let g = s.begin().unwrap();
        assert_eq!(s.message(), Some(Text::new(texts::READING)));
        assert_eq!(s.begin(), None, "one read at a time");
        assert!(s.finish(g, ReadResult::Ready(sample()), 1000.0));
        assert_eq!(s.status, Status::Ready);
        assert_eq!(s.selected.as_deref(), Some("qualidade"));
        assert_eq!(s.report().unwrap().title, "Qualidade");
        assert_eq!(s.message(), None);
        assert!(s.select("entrega"));
        assert!(!s.select("entrega"));
        assert!(!s.select("outro"));
        // "Atualizar" keeps the selection while it is still listed.
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Ready(sample()), 2000.0));
        assert_eq!(s.selected.as_deref(), Some("entrega"));
        assert_eq!(s.last_read, Some(2000.0));
        // A read error on the same root keeps the snapshot, stale.
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Failed, 3000.0));
        assert_eq!(s.status, Status::Stale);
        assert_eq!(s.reports.len(), 2);
        assert_eq!(s.last_read, Some(2000.0));
        assert_eq!(
            message(&s),
            "Desatualizado. Não foi possível ler um relatório Tools válido. Confira o arquivo e atualize novamente."
        );
        assert_eq!(
            s.message().unwrap().render(geppio_i18n::Locale::En),
            "Out of date. Could not read a valid Tools report. Check the file and refresh again."
        );
        // A confirmed missing file clears the list.
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Missing, 4000.0));
        assert_eq!(
            (s.status, s.reports.len(), s.last_read, s.selected.clone()),
            (Status::Missing, 0, None, None)
        );
        assert_eq!(message(&s), "Arquivo .geppio/tools.json ausente.");
        // An error before any successful read is an error, not stale.
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Failed, 5000.0));
        assert_eq!(s.status, Status::Error);
        assert_eq!(s.message(), Some(Text::new(texts::READ_ERROR)));
        // An empty file of reports.
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Ready(Vec::new()), 6000.0));
        assert_eq!(message(&s), "Nenhum relatório disponível.");
        assert!(s.report().is_none());
    }

    #[test]
    fn a_changed_or_closed_root_clears_and_ignores_older_replies() {
        let mut s = Session::default();
        s.sync(Some(1));
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Ready(sample()), 1.0));
        let older = s.begin().unwrap();
        // The root changes while the read runs: the snapshot goes and the reply is stale.
        assert!(s.sync(Some(2)));
        assert_eq!(
            (s.root, s.reports.len(), s.reading, s.status),
            (Some(2), 0, false, Status::Idle)
        );
        assert!(!s.finish(older, ReadResult::Ready(sample()), 2.0));
        assert!(s.reports.is_empty());
        // The same root again is not a change.
        assert!(!s.sync(Some(2)));
        // Closing the root.
        let g = s.begin().unwrap();
        assert!(!s.sync(Some(2)));
        assert!(!s.sync(None) && s.root.is_none());
        assert!(!s.finish(g, ReadResult::Ready(sample()), 3.0));
        assert_eq!(
            message(&s),
            "Abra uma pasta de projeto para consultar os relatórios."
        );
        // An expired authorization clears the snapshot with its error.
        s.sync(Some(3));
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Ready(sample()), 4.0));
        let g = s.begin().unwrap();
        assert!(s.finish(g, ReadResult::Expired, 5.0));
        assert_eq!(
            (s.status, s.reports.len(), s.last_read),
            (Status::Error, 0, None)
        );
        assert_eq!(message(&s), "A autorização do projeto expirou.");
    }

    /// "Última leitura: …" as the view writes it: the template with the local date and time
    /// in the same language.
    #[test]
    fn the_last_read_line_follows_the_language() {
        use geppio_i18n::{DateTime, Locale, date_time, format};
        let line = |locale: Locale, at: DateTime| {
            format(locale, texts::LAST_READ, &[&date_time(locale, at)])
        };
        let t = DateTime {
            year: 2026,
            month: 11,
            day: 29,
            hour: 21,
            minute: 15,
            second: 21,
        };
        assert_eq!(
            line(Locale::PtBr, t),
            "Última leitura: 29/11/2026, 21:15:21"
        );
        assert_eq!(line(Locale::En, t), "Last read: 2026-11-29 21:15:21");
        let early = DateTime {
            year: 2027,
            month: 1,
            day: 2,
            hour: 3,
            minute: 4,
            second: 5,
        };
        assert_eq!(
            line(Locale::PtBr, early),
            "Última leitura: 02/01/2027, 03:04:05"
        );
        assert_eq!(line(Locale::En, early), "Last read: 2027-01-02 03:04:05");
    }
}
