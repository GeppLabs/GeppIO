//! The filtered replacement, the pure parts:
//! the limits, the replacement text's rule, the span arithmetic over the saved text, the
//! grouping of the selected matches into files, the preview and its metadata budget, the
//! receipts, the review state and the visible texts.
//!
//! The host binds every reviewed file to its scanned witness and to the open tab's revision,
//! re-reads and writes each file through the document writer; nothing here touches the disk.
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use geppio_i18n::{Msg, Text};

use super::scan::{FileTarget, Hit, ID_CHARS};
use super::{Filters, Status, charged, utf16_len};
use crate::explorer::limits::quoted;

/// `REPLACE_LIMITS`, plus the output cap of a reviewed file.
pub mod limits {
    /// Files in one preview.
    pub const FILES: usize = 100;
    /// Selected matches in one preview.
    pub const MATCHES: usize = 1000;
    /// UTF-16 units of the replacement text.
    pub const REPLACEMENT: usize = 1024;
    /// Bytes of one file's new content, its byte-order mark included.
    pub const OUTPUT: usize = crate::document::DOCUMENT_LIMIT;
    /// Serialized preview metadata (one response chunk).
    pub const METADATA: usize = 128 * 1024;
}

/// At most 1,024 UTF-16 units on one line, without control characters
/// or line and paragraph separators (an empty text deletes the matches).
pub fn valid_replacement(text: &str) -> bool {
    utf16_len(text) <= limits::REPLACEMENT
        && !text
            .chars()
            .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
}

/// One selected match in its file's saved text: line and column from 1, the column and the
/// length in UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
    pub length: usize,
}

/// The byte offset `units` UTF-16 units after byte `from`, or `None` past the end or inside a
/// surrogate pair.
fn advance(text: &str, from: usize, units: usize) -> Option<usize> {
    let mut at = from;
    let mut count = 0;
    let mut chars = text.get(from..)?.chars();
    while count < units {
        let c = chars.next()?;
        count += c.len_utf16();
        at += c.len_utf8();
    }
    (count == units).then_some(at)
}

/// The saved text with each span replaced,
/// the spans in source order. CR, LF and CRLF each end a line. A span that does not lie in
/// its line, comes before or overlaps the previous one or splits a character is refused
/// (`RangeError`). Linear in the text: each line's end is found once and a cursor (byte,
/// UTF-16 column) moves forward through the spans of a line.
pub fn replace_positions(text: &str, spans: &[Span], replacement: &str) -> Option<String> {
    let bytes = text.as_bytes();
    // The first break at or after `from` (`/\r\n|\r|\n/g`), or the text's end.
    let line_end = |from: usize| {
        from + bytes[from..]
            .iter()
            .position(|&b| b == b'\r' || b == b'\n')
            .unwrap_or(bytes.len() - from)
    };
    let mut out = String::with_capacity(text.len());
    let mut line = 1usize;
    let mut end = line_end(0);
    // The cursor: a byte offset and its UTF-16 column (from 0) on the current line.
    let mut cursor = (0usize, 0usize);
    let mut consumed = 0usize;
    for span in spans {
        if span.line == 0 || span.column == 0 || span.line < line {
            return None;
        }
        while line < span.line {
            if end >= bytes.len() {
                return None;
            }
            let start = if bytes[end] == b'\r' && bytes.get(end + 1) == Some(&b'\n') {
                end + 2
            } else {
                end + 1
            };
            end = line_end(start);
            line += 1;
            cursor = (start, 0);
        }
        let column = span.column - 1;
        if column < cursor.1 {
            return None;
        }
        let offset = advance(text, cursor.0, column - cursor.1)?;
        let stop = advance(text, offset, span.length)?;
        // A span lies on its own line: it ends before the line's break.
        if offset > end || stop > end || offset < consumed {
            return None;
        }
        out.push_str(&text[consumed..offset]);
        out.push_str(replacement);
        consumed = stop;
        cursor = (stop, column + span.length);
    }
    out.push_str(&text[consumed..]);
    Some(out)
}

/// Whether a file's new text fits the output cap with its mark.
pub fn output_fits(text: &str, bom: bool) -> bool {
    crate::document::codec::encoded_len(text, bom) <= limits::OUTPUT
}

/// The visible texts.
pub mod texts {
    use geppio_i18n::Msg;

    pub const DISCLOSURE: Msg = Msg::SearchReplace;
    pub const FIELD: Msg = Msg::SearchReplaceWith;
    pub const SELECT_ALL: Msg = Msg::SearchReplaceSelectAll;
    pub const INCLUDE: Msg = Msg::SearchReplaceInclude;
    pub const PREVIEW: Msg = Msg::SearchReplacePreview;
    pub const PREPARING: Msg = Msg::SearchReplacePreparing;
    pub const REGION: Msg = Msg::SearchReplaceRegion;
    pub const CONFIRM: Msg = Msg::SearchReplaceConfirm;
    pub const CANCEL: Msg = Msg::SearchReplaceCancel;
    pub const INTERRUPT: Msg = Msg::SearchReplaceInterrupt;
    /// The header: `{0}` is the query and `{1}` the replacement, both shown as code
    /// ([`super::header_pieces`]).
    pub const HEADER: Msg = Msg::SearchReplaceHeader;
    /// The header's `{1}` for an empty replacement, shown as plain text.
    pub const EMPTY_TEXT: Msg = Msg::SearchReplaceEmptyText;
    pub const PARTIAL: Msg = Msg::SearchReplacePartial;
    pub const OPEN_TAB: Msg = Msg::SearchReplaceOpenTab;
    pub const READY: Msg = Msg::SearchReplaceReady;
    /// Every exclusion but an oversized output.
    pub const EXCLUDED_REASON: Msg = Msg::SearchReplaceExcludedReason;
    pub const NOT_RUN: Msg = Msg::SearchReplaceNotRun;
    pub const CONFIRMED: Msg = Msg::SearchReplaceConfirmed;
    pub const WAIT: Msg = Msg::CommonWaitOperation;
    pub const FINISH_SEARCH: Msg = Msg::SearchReplaceFinishSearch;
    pub const RERUN: Msg = Msg::SearchReplaceRerun;
    pub const SELECT: Msg = Msg::SearchReplaceNeedsSelection;
    pub const INVALID_TEXT: Msg = Msg::SearchReplaceInvalidText;
    // The session's feedback.
    pub const INTERRUPTING: Msg = Msg::SearchReplaceInterrupting;
    pub const CANCELED: Msg = Msg::SearchReplaceCanceled;
    pub const DONE: Msg = Msg::SearchReplaceDone;
    // The preview's refusals.
    pub const LIMIT: Msg = Msg::SearchReplaceLimit;
    pub const EXPIRED: Msg = Msg::SearchReplaceExpired;
    pub const INVALID_REQUEST: Msg = Msg::SearchReplaceInvalidRequest;
    // A file's refusals.
    pub const BUSY: Msg = Msg::SearchReplaceBusy;
    pub const FILE_REFUSED: Msg = Msg::SearchReplaceFileRefused;
    pub const TAB_CHANGED: Msg = Msg::SearchReplaceTabChanged;
    /// An uncertain write (the editor's `lost()`); also the bound tab's error.
    pub const LOST: Msg = Msg::SearchReplaceLost;
}

/// Why a reviewed file was left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exclusion {
    /// Its new content would exceed 1 MiB with its mark.
    Oversized,
    /// Changed, unavailable, protected (the app profile), a pending draft or an uncertain
    /// binding.
    Other,
}

impl Exclusion {
    pub fn reason(self) -> Msg {
        match self {
            Exclusion::Oversized => crate::document::DocumentError::Oversized.message(),
            Exclusion::Other => texts::EXCLUDED_REASON,
        }
    }
}

/// An open tab a reviewed file is bound to: its document id and revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub document: u64,
    pub revision: u64,
}

/// One reviewed file (`ReplacementFile`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewFile {
    /// Opaque within the preview.
    pub id: u64,
    pub file: String,
    pub matches: usize,
    pub open: Option<Binding>,
    pub excluded: Option<Exclusion>,
}

/// A preview (`ReplacementPreview`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub id: u64,
    pub files: Vec<PreviewFile>,
    pub partial: bool,
}

impl Preview {
    /// Whether any file may be written ("Confirmar substituição" is available).
    pub fn writable(&self) -> bool {
        self.files.iter().any(|f| f.excluded.is_none())
    }
}

/// `Buffer.byteLength(JSON.stringify({ ok: true, preview }))`, every opaque id charged as a
/// UUID and every exclusion as its pt-BR reason ([`charged`]).
pub fn preview_bytes(preview: &Preview) -> usize {
    let uuid = format!("\"{}\"", "0".repeat(ID_CHARS));
    let files: Vec<String> = preview
        .files
        .iter()
        .map(|f| {
            let open = match f.open {
                Some(_) => format!(r#"{{"id":{uuid},"revision":{uuid}}}"#),
                None => "null".to_owned(),
            };
            let excluded = f
                .excluded
                .map(|e| format!(r#","excluded":{}"#, quoted(charged(e.reason()))))
                .unwrap_or_default();
            format!(
                r#"{{"id":{uuid},"file":{},"matches":{},"open":{open}{excluded}}}"#,
                quoted(&f.file),
                f.matches
            )
        })
        .collect();
    format!(
        r#"{{"ok":true,"preview":{{"id":{uuid},"files":[{}],"partial":{}}}}}"#,
        files.join(","),
        preview.partial
    )
    .len()
}

/// The selected matches of one file, in source order, with the file the scan froze.
pub struct Group<W> {
    pub file: String,
    pub target: FileTarget<W>,
    pub spans: Vec<Span>,
}

/// Why the selection cannot be reviewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// No match, or more than 1,000 ([`texts::INVALID_REQUEST`]).
    Invalid,
    /// More than 100 files ([`texts::LIMIT`]).
    Limit,
    /// A selected match is gone, or nothing was selected ([`texts::EXPIRED`]).
    Stale,
}

impl PlanError {
    pub fn message(self) -> Msg {
        match self {
            PlanError::Invalid => texts::INVALID_REQUEST,
            PlanError::Limit => texts::LIMIT,
            PlanError::Stale => texts::EXPIRED,
        }
    }
}

/// `preview`'s grouping: the selected matches by the file each was scanned in (by object,
/// not by name), at most 100 files, ordered by name in UTF-16 order.
pub fn group<W>(hits: &[Hit<W>], selected: &BTreeSet<u64>) -> Result<Vec<Group<W>>, PlanError> {
    if selected.is_empty() || selected.len() > limits::MATCHES {
        return Err(PlanError::Invalid);
    }
    let mut left: HashSet<u64> = selected.iter().copied().collect();
    let mut groups: Vec<Group<W>> = Vec::new();
    for hit in hits {
        if !left.remove(&hit.found.id) {
            continue;
        }
        let span = Span {
            line: hit.found.line,
            column: hit.found.column,
            length: hit.found.length,
        };
        match groups
            .iter_mut()
            .find(|g| Arc::ptr_eq(&g.target, &hit.target))
        {
            Some(g) => g.spans.push(span),
            None => {
                if groups.len() == limits::FILES {
                    return Err(PlanError::Limit);
                }
                groups.push(Group {
                    file: hit.found.file.clone(),
                    target: hit.target.clone(),
                    spans: vec![span],
                });
            }
        }
    }
    if !left.is_empty() || groups.is_empty() {
        return Err(PlanError::Stale);
    }
    groups.sort_by(|a, b| a.file.encode_utf16().cmp(b.file.encode_utf16()));
    Ok(groups)
}

/// One file's receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    NotRun,
    /// Written; an optional notice follows.
    Confirmed(Option<Msg>),
    Uncertain(Msg),
    Refused(Msg),
}

impl Outcome {
    pub fn label(&self) -> Text {
        match *self {
            Outcome::NotRun => Text::new(texts::NOT_RUN),
            Outcome::Confirmed(None) => Text::new(texts::CONFIRMED),
            Outcome::Confirmed(Some(notice)) => {
                Text::new(Msg::SearchReplaceConfirmedNotice).arg(notice)
            }
            Outcome::Uncertain(error) => Text::new(Msg::SearchReplaceUncertain).arg(error),
            Outcome::Refused(error) => Text::new(Msg::SearchReplaceRefused).arg(error),
        }
    }
    /// Whether the file may have changed on disk (the tree and Git status follow).
    pub fn wrote(&self) -> bool {
        matches!(self, Outcome::Confirmed(_) | Outcome::Uncertain(_))
    }
}

/// A preview row: `{file} · {n} · {Excluído. motivo | receipt | Aba aberta | Pronto}`.
pub fn row_text(file: &PreviewFile, outcome: Option<&Outcome>) -> Text {
    let state = match (file.excluded, outcome) {
        (Some(excluded), _) => Text::new(Msg::SearchReplaceExcluded).arg(excluded.reason()),
        (None, Some(outcome)) => outcome.label(),
        (None, None) if file.open.is_some() => Text::new(texts::OPEN_TAB),
        (None, None) => Text::new(texts::READY),
    };
    Text::new(Msg::SearchReplaceRow)
        .arg(file.file.as_str())
        .arg(file.matches)
        .arg(state)
}

/// The preview's header in pieces for styling, each with whether it shows as code:
/// `template` is [`texts::HEADER`] in the interface language, its `{0}` becomes the query
/// and its `{1}` the replacement, both code, or `empty` ([`texts::EMPTY_TEXT`]) as plain text
/// when the replacement is empty.
pub fn header_pieces(
    template: &str,
    query: &str,
    replacement: &str,
    empty: &str,
) -> Vec<(String, bool)> {
    let args = [
        ("{0}", query, true),
        if replacement.is_empty() {
            ("{1}", empty, false)
        } else {
            ("{1}", replacement, true)
        },
    ];
    let mut pieces = Vec::new();
    let mut rest = template;
    loop {
        let next = args
            .iter()
            .filter_map(|&(mark, text, code)| rest.find(mark).map(|at| (at, mark, text, code)))
            .min_by_key(|&(at, ..)| at);
        let Some((at, mark, text, code)) = next else {
            break;
        };
        pieces.push((rest[..at].to_owned(), false));
        pieces.push((text.to_owned(), code));
        rest = &rest[at + mark.len()..];
    }
    pieces.push((rest.to_owned(), false));
    pieces
}

/// `Selecionar {file}, linha L, coluna C`: a result's checkbox name.
pub fn include_label(file: &str, line: usize, column: usize) -> Text {
    Text::new(Msg::SearchReplaceSelectNamed)
        .arg(file)
        .arg(line)
        .arg(column)
}

/// What the search session provides to decide whether a preview is available.
#[derive(Clone, Debug)]
pub struct SearchState<'a> {
    /// Edit mode, a document operation or the window close.
    pub locked: bool,
    pub status: Status,
    /// The job's total matches (`page.found`), once a page arrived.
    pub found: Option<usize>,
    /// Matches shown.
    pub shown: usize,
    pub query: &'a str,
    pub submitted: &'a str,
    pub match_case: bool,
    pub submitted_case: bool,
    pub filters: &'a Filters,
    pub submitted_filters: &'a Filters,
}

/// The review of one search (`SearchSession`'s replacement state): the selected matches, the
/// replacement, the preview, the receipts. `version` changes with every review edit, so a
/// preview that arrives for an older review applies nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    pub selected: BTreeSet<u64>,
    pub replacement: String,
    pub preview: Option<Preview>,
    pub preparing: bool,
    pub applying: bool,
    /// Receipts by preview file id.
    pub outcomes: BTreeMap<u64, Outcome>,
    pub stop_requested: bool,
    pub version: u64,
}

impl Review {
    /// Refused while applying; otherwise the preview, a preview in
    /// preparation and the receipts go. Returns whether the change applies and whether the
    /// job's reviewed plan must be released.
    pub fn change(&mut self) -> Option<bool> {
        if self.applying {
            return None;
        }
        self.version += 1;
        let release = self.preview.is_some() || self.preparing;
        self.preview = None;
        self.preparing = false;
        self.outcomes.clear();
        Some(release)
    }

    pub fn select(&mut self, id: u64, checked: bool) -> Option<bool> {
        let release = self.change()?;
        if checked {
            self.selected.insert(id);
        } else {
            self.selected.remove(&id);
        }
        Some(release)
    }

    /// Selects or deselects all the shown matches.
    pub fn select_all(&mut self, ids: impl Iterator<Item = u64>, checked: bool) -> Option<bool> {
        let release = self.change()?;
        self.selected = if checked {
            ids.collect()
        } else {
            BTreeSet::new()
        };
        Some(release)
    }

    pub fn set_replacement(&mut self, text: &str) -> Option<bool> {
        let release = self.change()?;
        self.replacement = text.to_owned();
        Some(release)
    }

    /// "Selecionar todas as ocorrências" is checked: every shown match is selected.
    pub fn all_selected(&self, shown: usize) -> bool {
        self.selected.len() == shown
    }

    /// Why "Gerar prévia" is unavailable, if it is.
    pub fn unavailable(&self, s: &SearchState<'_>) -> Option<Msg> {
        if s.locked || self.preparing || self.applying {
            return Some(texts::WAIT);
        }
        let settled = matches!(
            s.status,
            Status::Complete | Status::Partial | Status::Canceled
        );
        if !settled || s.found.is_none_or(|found| s.shown < found) {
            return Some(texts::FINISH_SEARCH);
        }
        if s.query != s.submitted
            || s.match_case != s.submitted_case
            || s.filters != s.submitted_filters
        {
            return Some(texts::RERUN);
        }
        if self.selected.is_empty() {
            return Some(texts::SELECT);
        }
        if !valid_replacement(&self.replacement) {
            return Some(texts::INVALID_TEXT);
        }
        None
    }

    /// `prepare()` begins: the review version it belongs to.
    pub fn begin_prepare(&mut self) -> u64 {
        self.version += 1;
        self.preparing = true;
        self.preview = None;
        self.outcomes.clear();
        self.version
    }

    /// The preview (or its refusal) for review `version`; an older one applies nothing.
    pub fn finish_prepare(&mut self, version: u64, preview: Option<Preview>) -> bool {
        if version != self.version {
            return false;
        }
        self.preparing = false;
        self.preview = preview;
        true
    }

    /// Cancels the replacement while not applying (the caller sets the feedback).
    pub fn cancel(&mut self) -> Option<bool> {
        self.change()
    }

    /// `apply()` begins: the files to write, in preview order, each "Não executado".
    pub fn begin_apply(&mut self) -> Option<Vec<u64>> {
        let preview = self.preview.as_ref()?;
        if self.applying || !self.outcomes.is_empty() {
            return None;
        }
        let pending: Vec<u64> = preview
            .files
            .iter()
            .filter(|f| f.excluded.is_none())
            .map(|f| f.id)
            .collect();
        if pending.is_empty() {
            return None;
        }
        self.stop_requested = false;
        self.applying = true;
        self.outcomes = pending.iter().map(|id| (*id, Outcome::NotRun)).collect();
        Some(pending)
    }

    /// One file's receipt; returns whether the batch goes on (a confirmed file without a
    /// pending interruption).
    pub fn record(&mut self, file: u64, outcome: Outcome) -> bool {
        let go_on = matches!(outcome, Outcome::Confirmed(_)) && !self.stop_requested;
        self.outcomes.insert(file, outcome);
        go_on
    }

    /// The batch ended (completed, refused, interrupted or superseded).
    pub fn finish_apply(&mut self) {
        self.applying = false;
    }

    /// "Confirmar substituição" shows: a preview without receipts.
    pub fn confirm_shown(&self) -> bool {
        self.preview.is_some() && self.outcomes.is_empty()
    }

    /// "Cancelar prévia" (or "Interromper após este arquivo") shows.
    pub fn cancel_shown(&self) -> bool {
        self.preview.is_some() && (self.applying || self.outcomes.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::scan::SearchMatch;

    fn span(line: usize, column: usize, length: usize) -> Span {
        Span {
            line,
            column,
            length,
        }
    }

    #[test]
    fn replacement_text_rule() {
        assert!(valid_replacement(""));
        assert!(valid_replacement("quantia"));
        assert!(valid_replacement(&"é".repeat(1024)));
        assert!(!valid_replacement(&"a".repeat(1025)));
        assert!(valid_replacement(&"😀".repeat(512)));
        assert!(!valid_replacement(&"😀".repeat(513)));
        for bad in [
            "a\nb",
            "a\rb",
            "\t",
            "\u{7f}",
            "\u{85}",
            "a\u{2028}",
            "\u{2029}",
        ] {
            assert!(!valid_replacement(bad), "{bad:?}");
        }
    }

    #[test]
    fn spans_replace_with_utf16_columns_crlf_and_mixed_breaks() {
        // A sample source file.
        let main =
            "import { valor } from './config'\n\nexport function main() {\n  return valor * 2\n}\n";
        assert_eq!(
            replace_positions(main, &[span(1, 10, 5), span(4, 10, 5)], "quantia").unwrap(),
            "import { quantia } from './config'\n\nexport function main() {\n  return quantia * 2\n}\n"
        );
        // CRLF, CR and LF each end one line; their bytes are kept.
        let mixed = "valor\r\nvalor\rvalor\nvalor";
        assert_eq!(
            replace_positions(
                mixed,
                &[span(1, 1, 5), span(2, 1, 5), span(3, 1, 5), span(4, 1, 5)],
                "x"
            )
            .unwrap(),
            "x\r\nx\rx\nx"
        );
        // Columns count UTF-16 units: an astral character takes two, an accent one.
        let wide = "😀é valor 😀valor";
        assert_eq!(
            replace_positions(wide, &[span(1, 5, 5), span(1, 13, 5)], "Ω").unwrap(),
            "😀é Ω 😀Ω"
        );
        // Empty replacement deletes; several spans on one line.
        assert_eq!(
            replace_positions(
                "Acentuação: Valor, valor e VALOR.\n",
                &[span(1, 13, 5), span(1, 20, 5), span(1, 28, 5)],
                ""
            )
            .unwrap(),
            "Acentuação: ,  e .\n"
        );
        // The text the codec decoded after a BOM: column 1 is the first character.
        assert_eq!(
            replace_positions("valor\r\n", &[span(1, 1, 5)], "quantia").unwrap(),
            "quantia\r\n"
        );
        // No spans: unchanged.
        assert_eq!(replace_positions("abc", &[], "x").unwrap(), "abc");
    }

    #[test]
    fn invalid_spans_are_refused() {
        // Past the lines, past the text, overlapping, out of order and inside a pair.
        assert!(replace_positions("a\nb", &[span(3, 1, 1)], "x").is_none());
        assert!(replace_positions("abc", &[span(1, 3, 2)], "x").is_none());
        assert!(replace_positions("abcdef", &[span(1, 2, 3), span(1, 3, 1)], "x").is_none());
        assert!(replace_positions("abcdef", &[span(1, 4, 1), span(1, 2, 1)], "x").is_none());
        assert!(replace_positions("😀a", &[span(1, 2, 1)], "x").is_none());
        assert!(replace_positions("😀a", &[span(1, 1, 1)], "x").is_none());
        assert!(replace_positions("a", &[span(0, 1, 1)], "x").is_none());
        assert!(replace_positions("a", &[span(1, 0, 1)], "x").is_none());
        // Out of line order, past its line's end, or across a break.
        assert!(replace_positions("a\nb", &[span(2, 1, 1), span(1, 1, 1)], "x").is_none());
        assert!(replace_positions("ab\ncd", &[span(1, 4, 1)], "x").is_none());
        assert!(replace_positions("ab\ncd", &[span(1, 2, 2)], "x").is_none());
        assert!(replace_positions("ab\r\ncd", &[span(1, 3, 1)], "x").is_none());
        // A CRLF is one break: line 2 starts after both bytes.
        assert_eq!(
            replace_positions("a\r\nb", &[span(2, 1, 1)], "x").unwrap(),
            "a\r\nx"
        );
    }

    /// 1,000 spans on one line of 1 MiB: linear, not one rescan of the line per span.
    #[test]
    fn many_spans_on_a_long_line_stay_linear() {
        let unit = "valor ".repeat(1024 * 1024 / 6 / 1000);
        let mut text = String::new();
        let mut spans = Vec::new();
        for _ in 0..1000 {
            spans.push(span(1, text.len() + 1, 5));
            text.push_str(&unit);
        }
        assert!(text.len() > 1000 * 1000);
        let started = std::time::Instant::now();
        let out = replace_positions(&text, &spans, "quantia").unwrap();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(out.len(), text.len() + 1000 * 2);
        assert!(out.starts_with("quantia valor"));
    }

    #[test]
    fn the_output_cap_counts_the_mark() {
        let limit = limits::OUTPUT;
        assert!(output_fits(&"a".repeat(limit), false));
        assert!(!output_fits(&"a".repeat(limit), true));
        assert!(output_fits(&"a".repeat(limit - 3), true));
        assert!(!output_fits(&"a".repeat(limit + 1), false));
    }

    fn hit(id: u64, file: &str, line: usize, column: usize, target: &FileTarget<()>) -> Hit<()> {
        Hit {
            found: SearchMatch {
                id,
                file: file.to_owned(),
                line,
                column,
                length: 5,
                snippet: String::new(),
                highlight_start: 0,
                highlight_end: 0,
            },
            bytes: 0,
            target: target.clone(),
        }
    }

    fn target(path: &str) -> FileTarget<()> {
        Arc::new((path.to_owned(), String::new(), ()))
    }

    #[test]
    fn grouping_follows_the_scanned_objects_and_the_limits() {
        let (b, a, z) = (target("b"), target("a"), target("z"));
        let hits = vec![
            hit(1, "src/b.ts", 1, 1, &b),
            hit(2, "src/b.ts", 2, 3, &b),
            hit(3, "LEIA-ME.md", 1, 1, &a),
            hit(4, "notas.txt", 1, 1, &z),
        ];
        let groups = group(&hits, &BTreeSet::from([1, 2, 3])).unwrap();
        assert_eq!(
            groups.iter().map(|g| g.file.as_str()).collect::<Vec<_>>(),
            ["LEIA-ME.md", "src/b.ts"]
        );
        assert_eq!(groups[1].spans, vec![span(1, 1, 5), span(2, 3, 5)]);
        assert!(Arc::ptr_eq(&groups[1].target, &b));
        // A selected match that is gone, or none selected.
        assert_eq!(
            group(&hits, &BTreeSet::from([1, 9])).err(),
            Some(PlanError::Stale)
        );
        assert_eq!(
            group(&hits, &BTreeSet::new()).err(),
            Some(PlanError::Invalid)
        );
        // 100 files fit; the 101st is the limit; more than 1,000 matches is invalid.
        let targets: Vec<FileTarget<()>> = (0..101).map(|i| target(&format!("{i}"))).collect();
        let many: Vec<Hit<()>> = targets
            .iter()
            .enumerate()
            .map(|(i, t)| hit(i as u64, &format!("f{i:03}"), 1, 1, t))
            .collect();
        assert_eq!(group(&many[..100], &(0..100).collect()).unwrap().len(), 100);
        assert_eq!(
            group(&many, &(0..101).collect()).err(),
            Some(PlanError::Limit)
        );
        assert_eq!(
            group(&many, &(0..1001).collect()).err(),
            Some(PlanError::Invalid)
        );
        // Names sort by UTF-16 units (U+FF5E before U+1F600, unlike UTF-8 byte order).
        let (x, y) = (target("x"), target("y"));
        let astral = vec![hit(1, "😀", 1, 1, &x), hit(2, "～", 1, 1, &y)];
        let sorted = group(&astral, &BTreeSet::from([1, 2])).unwrap();
        assert_eq!(sorted[0].file, "😀");
        assert!("😀".encode_utf16().lt("～".encode_utf16()));
    }

    fn file(id: u64, name: &str, open: bool, excluded: Option<Exclusion>) -> PreviewFile {
        PreviewFile {
            id,
            file: name.to_owned(),
            matches: 2,
            open: open.then_some(Binding {
                document: 1,
                revision: 2,
            }),
            excluded,
        }
    }

    fn pt(text: Text) -> String {
        text.render(geppio_i18n::Locale::PtBr)
    }

    #[test]
    fn rows_receipts_and_labels() {
        assert_eq!(
            pt(row_text(&file(1, "src/main.ts", true, None), None)),
            "src/main.ts · 2 · Aba aberta"
        );
        assert_eq!(
            pt(row_text(&file(1, "LEIA-ME.md", false, None), None)),
            "LEIA-ME.md · 2 · Pronto"
        );
        assert_eq!(
            pt(row_text(
                &file(1, "notas.txt", false, Some(Exclusion::Other)),
                Some(&Outcome::NotRun)
            )),
            "notas.txt · 2 · Excluído. Arquivo alterado, indisponível, protegido ou com rascunho pendente. Confira-o e gere outra prévia."
        );
        assert_eq!(
            pt(row_text(
                &file(1, "big.txt", false, Some(Exclusion::Oversized)),
                None
            )),
            "big.txt · 2 · Excluído. O arquivo excede o limite de 1 MiB."
        );
        let row = |o: Outcome| pt(row_text(&file(1, "a", true, None), Some(&o)));
        assert_eq!(row(Outcome::NotRun), "a · 2 · Não executado");
        assert_eq!(row(Outcome::Confirmed(None)), "a · 2 · Confirmado");
        assert_eq!(
            row(Outcome::Confirmed(Some(texts::CANCELED))),
            "a · 2 · Confirmado. Prévia cancelada."
        );
        assert_eq!(
            row(Outcome::Uncertain(texts::LOST)),
            "a · 2 · Incerto. Resultado da substituição incerto. Confira o arquivo no disco antes de gerar outra prévia."
        );
        assert_eq!(
            row(Outcome::Refused(texts::FILE_REFUSED)),
            "a · 2 · Recusado. Arquivo recusado. Confira a aba e o conteúdo do disco antes de gerar outra prévia."
        );
        assert_eq!(
            row_text(&file(1, "a", true, None), Some(&Outcome::NotRun))
                .render(geppio_i18n::Locale::En),
            "a · 2 · Not run"
        );
        assert_eq!(
            pt(include_label("src/main.ts", 4, 10)),
            "Selecionar src/main.ts, linha 4, coluna 10"
        );
        assert!(Outcome::Uncertain(texts::LOST).wrote());
        assert!(!Outcome::Refused(texts::FILE_REFUSED).wrote());
    }

    #[test]
    fn the_header_keeps_the_query_and_the_replacement_as_code() {
        let template = geppio_i18n::text(geppio_i18n::Locale::PtBr, texts::HEADER);
        let empty = geppio_i18n::text(geppio_i18n::Locale::PtBr, texts::EMPTY_TEXT);
        let end = ". Abas limpas recebem o novo conteúdo. Uma alteração no texto reinicia o histórico de desfazer dessa aba.";
        let piece = |text: &str, code: bool| (text.to_owned(), code);
        assert_eq!(
            header_pieces(template, "valor", "quantia", empty),
            [
                piece("Substituir as ocorrências selecionadas de ", false),
                piece("valor", true),
                piece(" por ", false),
                piece("quantia", true),
                piece(end, false),
            ]
        );
        // An empty replacement shows as plain text; an argument holding a placeholder stays.
        assert_eq!(
            header_pieces(template, "{1}", "", empty),
            [
                piece("Substituir as ocorrências selecionadas de ", false),
                piece("{1}", true),
                piece(" por ", false),
                piece("texto vazio", false),
                piece(end, false),
            ]
        );
    }

    #[test]
    fn preview_metadata_matches_the_recorded_serialization() {
        let preview = Preview {
            id: 7,
            files: vec![
                file(1, "a.ts", false, None),
                file(2, "b.ts", true, Some(Exclusion::Other)),
            ],
            partial: false,
        };
        let u = "0".repeat(36);
        let expected = format!(
            r#"{{"ok":true,"preview":{{"id":"{u}","files":[{{"id":"{u}","file":"a.ts","matches":2,"open":null}},{{"id":"{u}","file":"b.ts","matches":2,"open":{{"id":"{u}","revision":"{u}"}},"excluded":"{}"}}],"partial":false}}}}"#,
            "Arquivo alterado, indisponível, protegido ou com rascunho pendente. Confira-o e gere outra prévia."
        );
        assert_eq!(preview_bytes(&preview), expected.len());
        // 100 files of long names stay under 128 KiB; a pathological set crosses it.
        let long = |n: usize| Preview {
            id: 1,
            files: (0..100)
                .map(|i| file(i, &"a".repeat(n), true, Some(Exclusion::Other)))
                .collect(),
            partial: true,
        };
        assert!(preview_bytes(&long(512)) < limits::METADATA);
        assert!(preview_bytes(&long(1200)) > limits::METADATA);
        assert!(preview.writable());
    }

    fn state<'a>(filters: &'a Filters) -> SearchState<'a> {
        SearchState {
            locked: false,
            status: Status::Complete,
            found: Some(12),
            shown: 12,
            query: "valor",
            submitted: "valor",
            match_case: false,
            submitted_case: false,
            filters,
            submitted_filters: filters,
        }
    }

    #[test]
    fn preview_availability_follows_the_recorded_order() {
        let f = Filters::default();
        let mut r = Review::default();
        assert_eq!(r.unavailable(&state(&f)), Some(texts::SELECT));
        r.select_all(0..12, true).unwrap();
        assert!(r.all_selected(12));
        r.set_replacement("quantia").unwrap();
        assert_eq!(r.unavailable(&state(&f)), None);
        assert_eq!(
            r.unavailable(&SearchState {
                locked: true,
                ..state(&f)
            }),
            Some(texts::WAIT)
        );
        for status in [
            Status::Running,
            Status::Starting,
            Status::Failed,
            Status::Idle,
        ] {
            assert_eq!(
                r.unavailable(&SearchState {
                    status,
                    ..state(&f)
                }),
                Some(texts::FINISH_SEARCH)
            );
        }
        assert_eq!(
            r.unavailable(&SearchState {
                shown: 11,
                ..state(&f)
            }),
            Some(texts::FINISH_SEARCH)
        );
        assert_eq!(
            r.unavailable(&SearchState {
                query: "valo",
                ..state(&f)
            }),
            Some(texts::RERUN)
        );
        assert_eq!(
            r.unavailable(&SearchState {
                match_case: true,
                ..state(&f)
            }),
            Some(texts::RERUN)
        );
        let other = Filters::new("src/", "");
        assert_eq!(
            r.unavailable(&SearchState {
                filters: &other,
                ..state(&f)
            }),
            Some(texts::RERUN)
        );
        r.set_replacement("a\nb").unwrap();
        assert_eq!(r.unavailable(&state(&f)), Some(texts::INVALID_TEXT));
        r.set_replacement("").unwrap();
        assert_eq!(r.unavailable(&state(&f)), None, "empty deletes");
        r.preparing = true;
        assert_eq!(r.unavailable(&state(&f)), Some(texts::WAIT));
    }

    fn preview() -> Preview {
        Preview {
            id: 1,
            files: vec![
                file(10, "a", false, None),
                file(11, "b", true, None),
                file(12, "c", false, Some(Exclusion::Other)),
                file(13, "d", false, None),
            ],
            partial: false,
        }
    }

    #[test]
    fn a_stale_preview_is_dropped_by_any_review_edit() {
        let mut r = Review::default();
        let v = r.begin_prepare();
        // An edit while the preview is prepared: the reply for the older review is ignored.
        assert_eq!(r.set_replacement("x"), Some(true));
        assert!(!r.finish_prepare(v, Some(preview())));
        assert!(r.preview.is_none() && !r.preparing);
        let v = r.begin_prepare();
        assert!(r.finish_prepare(v, Some(preview())));
        assert!(r.confirm_shown() && r.cancel_shown());
        // Selecting or deselecting a match drops the preview and its plan.
        assert_eq!(r.select(3, true), Some(true));
        assert!(r.preview.is_none());
        assert_eq!(r.select(3, false), Some(false));
        // Cancel drops a preview too.
        let v = r.begin_prepare();
        r.finish_prepare(v, Some(preview()));
        assert_eq!(r.cancel(), Some(true));
        assert!(r.preview.is_none());
    }

    #[test]
    fn apply_records_receipts_stops_at_a_refusal_and_interrupts() {
        let mut r = Review::default();
        let v = r.begin_prepare();
        r.finish_prepare(v, Some(preview()));
        let pending = r.begin_apply().unwrap();
        assert_eq!(pending, [10, 11, 13], "excluded files are skipped");
        assert_eq!(r.outcomes.len(), 3);
        assert!(r.outcomes.values().all(|o| *o == Outcome::NotRun));
        // Edits are refused while applying, and a second batch cannot start.
        assert_eq!(r.set_replacement("y"), None);
        assert_eq!(r.select(1, true), None);
        assert!(r.begin_apply().is_none());
        assert!(r.cancel_shown() && !r.confirm_shown());
        assert!(r.record(10, Outcome::Confirmed(None)));
        // "Interromper após este arquivo": the current file finishes, the rest stay.
        r.stop_requested = true;
        assert!(!r.record(11, Outcome::Confirmed(None)));
        r.finish_apply();
        assert_eq!(r.outcomes[&13], Outcome::NotRun);
        assert_eq!(r.outcomes[&10], Outcome::Confirmed(None));
        // Receipts shown: neither button, and no new batch without a new preview.
        assert!(!r.confirm_shown() && !r.cancel_shown());
        assert!(r.begin_apply().is_none());
        // A refusal stops the batch.
        let mut r = Review::default();
        let v = r.begin_prepare();
        r.finish_prepare(v, Some(preview()));
        r.begin_apply().unwrap();
        assert!(!r.record(10, Outcome::Refused(texts::FILE_REFUSED)));
        let mut r = Review::default();
        let v = r.begin_prepare();
        r.finish_prepare(v, Some(preview()));
        r.begin_apply().unwrap();
        assert!(!r.record(10, Outcome::Uncertain(texts::LOST)));
        // A preview without a writable file has nothing to apply.
        let mut r = Review::default();
        let v = r.begin_prepare();
        r.finish_prepare(
            v,
            Some(Preview {
                id: 2,
                files: vec![file(1, "x", false, Some(Exclusion::Oversized))],
                partial: true,
            }),
        );
        assert!(!r.preview.as_ref().unwrap().writable());
        assert!(r.begin_apply().is_none());
    }
}
