//! The remembered project: the app-owned `workspace-session.json` (`WorkspaceRecord`;
//! `kind` `geppio-workspace-session`, `version` 1, `docs/architecture/data.md`), the status of
//! the project owner and the fixed messages the popover and the restore consent show.
//!
//! No file access happens here: the host reads the bounded bytes, writes the staging file
//! and renames it, and hands the outcomes to [`WorkspaceState`]. The record the host writes
//! is built from the window's documents ([`WorkspaceRecord::of_tabs`], `WorkspaceOwner.record`):
//! up to eight project files by their names below the root, the SHA-256 of their confirmed
//! bytes, the active one, the dirty marks, the languages, the primary selection and scroll
//! and the tab arrangement. Files a restoration could not open stay remembered for a later
//! one within the same eight entries ([`Missing`]); a restoration maps the
//! remembered arrangement to the files it opened ([`restored_layout`]).

use std::collections::BTreeSet;

use geppio_i18n::{Msg, Text, TextArg};
use serde::{Deserialize, Serialize};

use crate::document::dialogs::MessageBox;
use crate::document::groups::{
    Side, StatedArrangement, TabArrangement, map_tab_arrangement, valid_tab_arrangement,
};
use crate::stored::{self, Format};
use geppio_fs::name as names;
use geppio_fs::path::native as paths;

/// Bytes of the session file.
pub const LIMIT: usize = geppio_fs::limits::WORKSPACE_SESSION;
/// The session file's format.
pub const FORMAT: Format = Format {
    kind: "geppio-workspace-session",
    version: 1,
    max_bytes: LIMIT,
};
/// Remembered files.
pub const FILES: usize = 8;
/// The largest selection offset, in characters.
pub const OFFSET_LIMIT: u64 = 1024 * 1024;
/// The largest scroll offset, in pixels.
pub const SCROLL_LIMIT: u32 = 10_000_000;
/// Path components of a remembered file (the Explorer's depth).
pub const NAMES: usize = 32;
/// The stored language ids (`DocumentLanguage::id`): the record holds an id, never a
/// display name.
pub const LANGUAGES: [&str; 7] = [
    "plain-text",
    "json",
    "typescript",
    "javascript",
    "markdown",
    "css",
    "html",
];

/// The file cannot be confirmed (damaged, from a newer version,
/// linked, changed by someone else, or the profile folder failed); it is kept untouched.
pub const METADATA_ERROR: Msg = Msg::ProjectMetadataError;
/// A remembered state could not be written (`persist`).
pub const NOT_REMEMBERED: Msg = Msg::ProjectNotRemembered;
/// After "Fechar projeto" or "Fechar pasta" (`close`).
pub const PROJECT_CLOSED: Msg = Msg::ProjectClosed;
/// After "Esquecer recuperação local" (`forget`).
pub const FORGOTTEN: Msg = Msg::ProjectForgotten;
/// Every refused project operation (the generic message).
pub const REFUSED: Msg = Msg::ProjectRefused;
/// The consent dialog's title.
pub const RESTORE_TITLE: Msg = Msg::ProjectRestoreTitle;
/// The consent dialog's buttons; Cancel is the default and the cancel answer.
pub const RESTORE_CONFIRM: Msg = Msg::CommonRestore;
pub const RESTORE_CANCEL: Msg = Msg::CommonCancel;
/// The open files and the ones a restoration could not open do not fit in
/// the eight remembered files together; the previous record stays on disk.
pub const BUDGET_KEPT: Msg = Msg::ProjectBudgetKept;
/// The changed-file decision of a restoration: "Abrir versão atual",
/// "Ignorar arquivo" or "Cancelar restauração" (the default and the cancel answer).
pub const CHANGED_TITLE: Msg = Msg::ProjectChangedTitle;
pub const CHANGED_DETAIL: Msg = Msg::ProjectChangedDetail;
pub const CHANGED_BUTTONS: [Msg; 3] = [
    Msg::ProjectChangedOpenCurrent,
    Msg::ProjectChangedSkip,
    Msg::ProjectChangedCancel,
];

/// A changed file's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// "Abrir versão atual": the disk version opens, without the remembered view.
    Current,
    /// "Ignorar arquivo": the file stays closed (and is no longer remembered).
    Skip,
    /// "Cancelar restauração": nothing opens; the new grants go and the record stays.
    Cancel,
}

impl Changed {
    /// The pressed button (`['current', 'skip', 'cancel'][response] ?? 'cancel'`).
    pub fn from_button(index: usize) -> Self {
        match index {
            0 => Self::Current,
            1 => Self::Skip,
            _ => Self::Cancel,
        }
    }
}

/// The changed-file question for the file at `name` (its names joined by `/`, display-safe).
pub fn changed_dialog(name: &str) -> MessageBox {
    MessageBox {
        title: CHANGED_TITLE,
        message: Text::new(Msg::ProjectChangedMessage).arg(display_safe(name)),
        detail: CHANGED_DETAIL.into(),
        buttons: &CHANGED_BUTTONS,
        default: 2,
        cancel: 2,
        warning: false,
    }
}

/// Whether `c` is a Unicode format control (general category `Cf`, Unicode 15.1), which
/// includes the bidirectional embeddings, overrides, isolates and marks.
pub fn format_control(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// Text for display only: every format control, C0 or C1 control and line or paragraph
/// separator becomes U+FFFD, so a remembered name or path cannot reorder, hide or break
/// what the consent shows. Stored data is never rewritten.
pub fn display_safe(text: &str) -> String {
    text.chars()
        .map(|c| {
            if format_control(c) || c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                '\u{FFFD}'
            } else {
                c
            }
        })
        .collect()
}

/// The consent dialog's question (display-safe).
pub fn restore_question(name: &str) -> Text {
    Text::new(Msg::ProjectRestoreQuestion).arg(display_safe(name))
}

/// `first` and `then` as two sentences of one text, separated by a space.
fn sentences(first: Text, then: Text) -> Text {
    Text::with(Msg::ProjectSentences, [first, then])
}

/// The consent dialog's detail: the exact folder (display-safe) and what restoring reopens,
/// then the remembered drafts when there were any.
pub fn restore_detail(path: &str, unsaved: usize) -> Text {
    let detail = Text::new(Msg::ProjectRestoreDetail).arg(display_safe(path));
    if unsaved == 0 {
        return detail;
    }
    let drafts = Msg::ProjectRestoreDraftsOne;
    sentences(
        detail,
        Text::count(unsaved, drafts, Msg::ProjectRestoreDraftsOther),
    )
}

/// The notice after a restoration that opened `missing` fewer and `changed` different files,
/// and whether the remembered tabs held drafts: one sentence per part, in that order.
pub fn restored_message(missing: usize, changed: usize, dirty: bool) -> Text {
    let mut message = Text::new(if dirty {
        Msg::ProjectRestoredWithoutDrafts
    } else {
        Msg::ProjectRestored
    });
    if changed > 0 {
        let one = Msg::ProjectRestoredChangedOne;
        let part = Text::count(changed, one, Msg::ProjectRestoredChangedOther);
        message = sentences(part, message);
    }
    if missing > 0 {
        let one = Msg::ProjectRestoredMissingOne;
        let part = Text::count(missing, one, Msg::ProjectRestoredMissingOther);
        message = sentences(part, message);
    }
    message
}

/// The remembered project root: its absolute path and identity chain (the
/// [`Evidence`](crate::explorer::store::Evidence) of its inspection). A witness, never an
/// authorization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub path: String,
    pub chain: String,
}

/// The primary selection and the scroll of a remembered tab: the selection's anchor (`start`)
/// and head (`end`) as offsets in characters (Unicode scalar values) from the start of the
/// text, within [`OFFSET_LIMIT`], and the scroll in whole pixels within [`SCROLL_LIMIT`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub start: u64,
    pub end: u64,
    pub top: u32,
    pub left: u32,
}

/// `RememberedFile`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RememberedFile {
    pub names: Vec<String>,
    pub hash: String,
    pub dirty: bool,
    pub language: Option<String>,
    pub selection: Selection,
}

/// `TabArrangement<number>`: two lists of file indices, their selections, the focused
/// group and the pinned indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrangement {
    pub split: bool,
    pub active: u8,
    pub sides: [Vec<usize>; 2],
    pub selected: [Option<usize>; 2],
    pub pinned: Vec<usize>,
}

/// The remembered project as the model holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRecord {
    pub remember: bool,
    pub project: Option<Project>,
    pub files: Vec<RememberedFile>,
    /// The active file index, `-1` for none.
    pub active: i64,
    pub arrangement: Option<Arrangement>,
}

impl WorkspaceRecord {
    pub fn empty(remember: bool) -> Self {
        Self {
            remember,
            project: None,
            files: Vec::new(),
            active: -1,
            arrangement: None,
        }
    }

    /// `WorkspaceOwner.record` without documents: the project root when remembering is on
    /// and a project is open (`descriptor` is its path and chain), else the empty record.
    pub fn of_root(remember: bool, descriptor: Option<(&str, &str)>) -> Self {
        match descriptor {
            Some((path, chain)) if remember => Self {
                project: Some(Project {
                    path: path.to_owned(),
                    chain: chain.to_owned(),
                }),
                ..Self::empty(true)
            },
            _ => Self::empty(remember),
        }
    }

    /// Remembered files with unsaved edits.
    pub fn unsaved(&self) -> usize {
        self.files.iter().filter(|file| file.dirty).count()
    }

    /// The record as version 1 writes it.
    fn stored(&self) -> RecordV1 {
        RecordV1 {
            kind: FORMAT.kind.to_owned(),
            version: FORMAT.version,
            remember: self.remember,
            project: self.project.as_ref().map(|project| ProjectV1 {
                path: project.path.clone(),
                chain: project.chain.clone(),
            }),
            files: self
                .files
                .iter()
                .map(|file| FileV1 {
                    names: file.names.clone(),
                    hash: file.hash.clone(),
                    dirty: file.dirty,
                    language: file.language.clone(),
                    selection: file.selection,
                })
                .collect(),
            active: u32::try_from(self.active).ok(),
            arrangement: self.arrangement.as_ref().map(|a| StatedArrangement {
                split: a.split,
                active: a.active,
                sides: a
                    .sides
                    .clone()
                    .map(|side| side.iter().map(|&i| i as u32).collect()),
                selected: a.selected.map(|i| i.map(|i| i as u32)),
                pinned: a.pinned.iter().map(|&i| i as u32).collect(),
            }),
        }
    }

    /// The exact bytes the host writes: the record of version 1, fields in their order, no
    /// whitespace.
    pub fn serialize(&self) -> String {
        stored::write(&self.stored()).unwrap_or_default()
    }

    /// The record for `(clean, remember)`: with the preference and a project
    /// (`descriptor`: its path and chain), every open file below the root whose names may be
    /// remembered and whose fingerprint is known, in opening order, with its view (`clean`
    /// clears every dirty mark: the window close resolved the drafts), the active file and
    /// the arrangement mapped to the remembered files (`map_tab_arrangement`). Otherwise the
    /// empty record with the preference.
    pub fn of_tabs(
        remember: bool,
        descriptor: Option<(&str, &str)>,
        open: &OpenTabs,
        clean: bool,
    ) -> Self {
        let Some((path, chain)) = descriptor.filter(|_| remember) else {
            return Self::empty(remember);
        };
        let mut files = Vec::new();
        let mut slots: Vec<Option<usize>> = vec![None; open.tabs.len()];
        let mut active = -1;
        for (index, tab) in open.tabs.iter().enumerate() {
            let Some(tab) = tab else { continue };
            let Some(names) = remembered_names(path, &tab.path) else {
                continue;
            };
            let Some(hash) = tab.hash.as_ref().filter(|h| lowercase_hex(h)) else {
                continue;
            };
            slots[index] = Some(files.len());
            if open.active == Some(index) {
                active = files.len() as i64;
            }
            files.push(RememberedFile {
                names,
                hash: hash.clone(),
                dirty: !clean && tab.dirty,
                language: tab
                    .language
                    .clone()
                    .filter(|l| LANGUAGES.contains(&l.as_str())),
                selection: tab.selection,
            });
        }
        let all: Vec<usize> = (0..files.len()).collect();
        let arrangement = open.arrangement.as_ref().map(|value| {
            Arrangement::of_tabs(&map_tab_arrangement(
                value,
                |index| slots.get(*index).copied().flatten(),
                &all,
            ))
        });
        Self {
            remember: true,
            project: Some(Project {
                path: path.to_owned(),
                chain: chain.to_owned(),
            }),
            files,
            active,
            arrangement,
        }
    }
}

impl Arrangement {
    /// The arrangement as the editor groups hold it.
    pub fn tabs(&self) -> TabArrangement<usize> {
        TabArrangement {
            split: self.split,
            active: if self.active == 1 {
                Side::Right
            } else {
                Side::Left
            },
            sides: self.sides.clone(),
            selected: self.selected,
            pinned: self.pinned.clone(),
        }
    }

    /// The remembered form of a groups arrangement over file indices.
    pub fn of_tabs(value: &TabArrangement<usize>) -> Self {
        Self {
            split: value.split,
            active: value.active.index() as u8,
            sides: value.sides.clone(),
            selected: value.selected,
            pinned: value.pinned.clone(),
        }
    }
}

/// One open document as the remembered project sees it (`WorkspaceView`, plus the
/// file's path and fingerprint). Host side only: the path never
/// reaches the UI or a trace.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenTab {
    /// The file's drive path.
    pub path: String,
    /// The SHA-256 of its confirmed bytes (`fingerprint`), lowercase hex; `None` when it
    /// could not be computed (the file is then not remembered).
    pub hash: Option<String>,
    pub dirty: bool,
    /// The id of the language the user chose (`null` follows the name).
    pub language: Option<String>,
    pub selection: Selection,
}

/// The window's documents (`WorkspaceEditor` as Main resolves it): every open document in
/// opening order (`None` for one without a file), the active one, and the tab arrangement
/// over those positions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenTabs {
    pub tabs: Vec<Option<OpenTab>>,
    pub active: Option<usize>,
    pub arrangement: Option<TabArrangement<usize>>,
}

/// The names of `path` below `root` (`relative(root, path).split(sep)`, case-insensitive
/// like Windows paths) when a remembered file may hold them: 1 to [`NAMES`] safe names, none
/// of them `.git`.
pub fn remembered_names(root: &str, path: &str) -> Option<Vec<String>> {
    let root = root.trim_end_matches(paths::SEPARATOR);
    // Compared on the same byte span (never sliced off a character boundary).
    let head = path.get(..root.len())?;
    if head.to_lowercase() != root.to_lowercase() {
        return None;
    }
    let rest = path.get(root.len()..)?.strip_prefix(paths::SEPARATOR)?;
    let parts: Vec<String> = rest.split(paths::SEPARATOR).map(str::to_owned).collect();
    (!parts.is_empty()
        && parts.len() <= NAMES
        && parts
            .iter()
            .all(|name| names::shown(name).is_ok() && !names::is_git(name)))
    .then_some(parts)
}

/// A view's selection as the record may hold it: character offsets within
/// [`OFFSET_LIMIT`] and whole scroll pixels within [`SCROLL_LIMIT`].
pub fn bounded_selection(start: usize, end: usize, top: f32, left: f32) -> Selection {
    let offset = |n: usize| (n as u64).min(OFFSET_LIMIT);
    let scroll = |n: f32| {
        if n.is_finite() {
            n.round().clamp(0.0, SCROLL_LIMIT as f32) as u32
        } else {
            0
        }
    };
    Selection {
        start: offset(start),
        end: offset(end),
        top: scroll(top),
        left: scroll(left),
    }
}

/// The character offset of `units` UTF-16 code units into `text` (the editor counts its
/// positions in UTF-16; the record counts characters). An offset inside a surrogate pair or
/// past the end counts the characters before it.
pub fn chars_of_utf16(text: &str, units: usize) -> usize {
    let mut counted = 0;
    for (chars, c) in text.chars().enumerate() {
        counted += c.len_utf16();
        if counted > units {
            return chars;
        }
    }
    text.chars().count()
}

/// The UTF-16 offset of the first `chars` characters of `text`, at most its length.
pub fn utf16_of_chars(text: &str, chars: u64) -> usize {
    text.chars()
        .take(usize::try_from(chars).unwrap_or(usize::MAX))
        .map(char::len_utf16)
        .sum()
}

fn lowercase_hex(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'a'..=b'f' | b'0'..=b'9'))
}

/// Keeping the open and the missing remembered files would exceed [`FILES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget;

/// The remembered files a restoration could not open: the record they came
/// from and the indices still missing. They stay remembered until they open again, the
/// preference is turned off or the memory is forgotten.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub source: WorkspaceRecord,
    pub indices: BTreeSet<usize>,
}

impl Missing {
    /// For the same project (path and chain), a missing file that
    /// is open again is no longer missing; every other missing one is appended to the
    /// candidate's files and placed back in its group before the next remembered tab that is
    /// still there (or at the end), pinned again when it was pinned; a group that gains a tab
    /// without a selection selects its first. Without room for every missing file the
    /// candidate is refused ([`BUDGET_KEPT`]); files found open again stay found.
    pub fn retain(&mut self, candidate: &mut WorkspaceRecord) -> Result<(), Budget> {
        let same = match (&candidate.project, &self.source.project) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if !same {
            return Ok(());
        }
        let key = |names: &[String]| names.join("/").to_lowercase();
        let live: std::collections::HashMap<String, usize> = candidate
            .files
            .iter()
            .enumerate()
            .map(|(index, file)| (key(&file.names), index))
            .collect();
        let mut historical = std::collections::HashMap::new();
        let mut missing = BTreeSet::new();
        for (index, file) in self.source.files.iter().enumerate() {
            if let Some(&slot) = live.get(&key(&file.names)) {
                historical.insert(index, slot);
                self.indices.remove(&index);
            } else if self.indices.contains(&index) {
                if candidate.files.len() >= FILES {
                    return Err(Budget);
                }
                missing.insert(index);
                historical.insert(index, candidate.files.len());
                candidate.files.push(file.clone());
            }
        }
        let Some(layout) = candidate.arrangement.as_mut() else {
            return Ok(());
        };
        let saved = self.source.arrangement.as_ref();
        for side in 0..2 {
            let before: Vec<usize> = match saved {
                Some(saved) => saved.sides[side].clone(),
                None if side == 0 => (0..self.source.files.len()).collect(),
                None => Vec::new(),
            };
            let group = if layout.split { side } else { 0 };
            for (position, index) in before.iter().enumerate() {
                if !missing.contains(index) {
                    continue;
                }
                let slot = historical[index];
                let tabs = &mut layout.sides[group];
                if !tabs.contains(&slot) {
                    let following = before[position + 1..]
                        .iter()
                        .filter_map(|i| historical.get(i))
                        .find(|i| tabs.contains(i))
                        .copied();
                    let at = following.map_or(tabs.len(), |i| {
                        tabs.iter().position(|t| *t == i).unwrap_or(tabs.len())
                    });
                    tabs.insert(at, slot);
                }
                if saved.is_some_and(|saved| saved.pinned.contains(index))
                    && !layout.pinned.contains(&slot)
                {
                    layout.pinned.push(slot);
                }
            }
            if layout.selected[group].is_none() {
                layout.selected[group] = layout.sides[group].first().copied();
            }
        }
        Ok(())
    }
}

/// What a restoration that opened the remembered files `restored` (indices, in order)
/// shows: the remembered arrangement mapped to them (an empty focused
/// group hands the focus to the other one when that one has a tab) and the file to activate
/// (the focused group's selection, else the remembered active file, else the first).
pub fn restored_layout(
    record: &WorkspaceRecord,
    restored: &[usize],
) -> (Option<TabArrangement<usize>>, Option<usize>) {
    let arrangement = record.arrangement.as_ref().map(|value| {
        let mut mapped = map_tab_arrangement(
            &value.tabs(),
            |index| restored.contains(index).then_some(*index),
            restored,
        );
        if mapped.selected[mapped.active.index()].is_none() {
            let other = mapped.active.opposite();
            if mapped.selected[other.index()].is_some() {
                mapped.active = other;
            }
        }
        mapped
    });
    let remembered = usize::try_from(record.active)
        .ok()
        .filter(|index| restored.contains(index));
    let active = arrangement
        .as_ref()
        .and_then(|a| a.selected[a.active.index()])
        .or(remembered)
        .or_else(|| restored.first().copied());
    (arrangement, active)
}

/// The record's bytes cannot be confirmed: damaged, of another kind or version, or invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Invalid;

/// Version 1 of the file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordV1 {
    kind: String,
    version: u32,
    remember: bool,
    #[serde(deserialize_with = "stored::nullable")]
    project: Option<ProjectV1>,
    files: Vec<FileV1>,
    #[serde(deserialize_with = "stored::nullable")]
    active: Option<u32>,
    #[serde(
        default,
        deserialize_with = "stored::present",
        skip_serializing_if = "Option::is_none"
    )]
    arrangement: Option<StatedArrangement<u32>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectV1 {
    path: String,
    chain: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV1 {
    names: Vec<String>,
    hash: String,
    dirty: bool,
    #[serde(deserialize_with = "stored::nullable")]
    language: Option<String>,
    selection: Selection,
}

/// Reads the session file's bytes: strict UTF-8 (a leading byte-order mark is dropped),
/// version 1 of the format ([`stored::read`]), then the checks of [`validate`].
pub fn parse(bytes: &[u8]) -> Result<WorkspaceRecord, Invalid> {
    if bytes.len() > LIMIT {
        return Err(Invalid);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Invalid)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    validate(stored::read(text, &FORMAT).map_err(|_| Invalid)?)
}

/// One remembered file: 1 to [`NAMES`] safe names, none `.git`; a lowercase SHA-256; a
/// language id of [`LANGUAGES`] or none; offsets and scroll within their limits.
fn remembered(file: FileV1) -> Option<RememberedFile> {
    if file.names.is_empty()
        || file.names.len() > NAMES
        || !file
            .names
            .iter()
            .all(|name| names::shown(name).is_ok() && !names::is_git(name))
        || !lowercase_hex(&file.hash)
        || file
            .language
            .as_deref()
            .is_some_and(|l| !LANGUAGES.contains(&l))
        || file.selection.start > OFFSET_LIMIT
        || file.selection.end > OFFSET_LIMIT
        || file.selection.top > SCROLL_LIMIT
        || file.selection.left > SCROLL_LIMIT
    {
        return None;
    }
    Some(RememberedFile {
        names: file.names,
        hash: file.hash,
        dirty: file.dirty,
        language: file.language,
        selection: file.selection,
    })
}

/// A valid tab arrangement over file indices `[0, count)`
/// ([`crate::document::groups::valid_tab_arrangement`]).
fn arrangement(stated: StatedArrangement<u32>, count: usize) -> Option<Arrangement> {
    let available: Vec<usize> = (0..count).collect();
    let index = |i: u32| i as usize;
    let stated = StatedArrangement {
        split: stated.split,
        active: stated.active,
        sides: stated
            .sides
            .map(|side| side.into_iter().map(index).collect()),
        selected: stated.selected.map(|i| i.map(index)),
        pinned: stated.pinned.into_iter().map(index).collect(),
    };
    let value = valid_tab_arrangement(stated, &available)?;
    Some(Arrangement {
        split: value.split,
        active: value.active.index() as u8,
        sides: value.sides,
        selected: value.selected,
        pinned: value.pinned,
    })
}

/// Checks a record of version 1: at most [`FILES`] remembered files with a valid active
/// index; an arrangement only with a project; a project path that is an absolute, normalized
/// drive path of at most 8,192 UTF-16 units without control characters, with a chain of
/// digits, `:`, `/` and `-`; nothing remembered without the preference and a project; every
/// file valid; no two files with the same case-folded names.
fn validate(record: RecordV1) -> Result<WorkspaceRecord, Invalid> {
    if record.files.len() > FILES {
        return Err(Invalid);
    }
    let active = match record.active {
        None => -1,
        Some(index) if (index as usize) < record.files.len() => i64::from(index),
        Some(_) => return Err(Invalid),
    };
    let project = match record.project {
        None => None,
        Some(project) => Some(project_of(project).ok_or(Invalid)?),
    };
    let count = record.files.len();
    let arrangement = match record.arrangement {
        None => None,
        Some(value) => {
            if project.is_none() {
                return Err(Invalid);
            }
            Some(arrangement(value, count).ok_or(Invalid)?)
        }
    };
    if (!record.remember || project.is_none()) && (count > 0 || active != -1 || project.is_some()) {
        return Err(Invalid);
    }
    let files = record
        .files
        .into_iter()
        .map(remembered)
        .collect::<Option<Vec<_>>>()
        .ok_or(Invalid)?;
    let mut seen = std::collections::HashSet::new();
    if !files
        .iter()
        .all(|file| seen.insert(file.names.join("/").to_lowercase()))
    {
        return Err(Invalid);
    }
    Ok(WorkspaceRecord {
        remember: record.remember,
        project,
        files,
        active,
        arrangement,
    })
}

/// The `project` object: `{ path, chain }` with its checks.
fn project_of(project: ProjectV1) -> Option<Project> {
    let path_ok = names::units(&project.path) <= geppio_fs::path::MAX_UNITS
        && !project
            .path
            .chars()
            .any(|c| (c as u32) < 32 || c as u32 == 127)
        && paths::lexical(&project.path);
    let chain_ok = (1..=65_536).contains(&project.chain.len())
        && project
            .chain
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b':' | b'/' | b'-'));
    (path_ok && chain_ok).then_some(Project {
        path: project.path,
        chain: project.chain,
    })
}

/// The project's display name (`basename(path).slice(0, 255)`, else the unnamed project's
/// message): never a path.
pub fn recovery_name(path: &str) -> TextArg {
    let base = if paths::lexical(path) {
        paths::basename(path)
    } else {
        path.rsplit(paths::SEPARATOR).next().unwrap_or("")
    };
    let mut name = String::new();
    let mut units = 0;
    for c in base.chars() {
        units += c.len_utf16();
        if units > 255 {
            break;
        }
        name.push(c);
    }
    if name.is_empty() {
        Msg::ProjectUnnamed.into()
    } else {
        TextArg::Plain(name)
    }
}

/// The remembered project as the popover shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    pub name: TextArg,
    pub tabs: usize,
    pub unsaved: usize,
}

/// `WorkspaceStatus` without the root (the Explorer owns it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceStatus {
    /// "Lembrar projeto e abas salvas".
    pub remember: bool,
    pub recovery: Option<Recovery>,
    /// [`METADATA_ERROR`] while the file cannot be confirmed.
    pub error: Option<Msg>,
    /// The last project notice (closed, forgotten, restored, not remembered).
    pub notice: Option<Text>,
}

impl WorkspaceStatus {
    /// What the popover says of the project: the error, else the last notice.
    pub fn message(&self) -> Option<Text> {
        let error = self.error.map(Text::new);
        error.or_else(|| self.notice.clone())
    }
}

/// The owner's state between file operations: the record last read or written, whether the
/// file is in error, and the notice. A failed read leaves the empty record with the
/// preference off (an empty record).
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceState {
    pub record: WorkspaceRecord,
    pub error: bool,
    pub message: Option<Text>,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        Self {
            record: WorkspaceRecord::empty(true),
            error: false,
            message: None,
        }
    }
}

impl WorkspaceState {
    /// The first read: a missing file is the default record, a valid one is adopted, and
    /// anything else is the metadata error.
    pub fn loaded(&mut self, read: Result<Option<WorkspaceRecord>, Invalid>) {
        match read {
            Ok(record) => self.record = record.unwrap_or_else(|| WorkspaceRecord::empty(true)),
            Err(Invalid) => {
                self.error = true;
                self.record = WorkspaceRecord::empty(false);
            }
        }
    }
    /// A confirmed write of `record`.
    pub fn saved(&mut self, record: WorkspaceRecord) {
        self.record = record;
        self.error = false;
    }
    /// A failed write: the file stays as it was and is reported until forgotten.
    pub fn failed(&mut self) {
        self.error = true;
    }
    /// The popover's view (`status`).
    pub fn status(&self) -> WorkspaceStatus {
        WorkspaceStatus {
            remember: self.record.remember,
            recovery: self.record.project.as_ref().map(|project| Recovery {
                name: recovery_name(&project.path),
                tabs: self.record.files.len(),
                unsaved: self.record.unsaved(),
            }),
            error: self.error.then_some(METADATA_ERROR),
            notice: self.message.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geppio_i18n::Locale::{En, PtBr};

    fn record(text: &str) -> Result<WorkspaceRecord, Invalid> {
        parse(text.as_bytes())
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn file(names: &str, dirty: bool) -> String {
        format!(
            r#"{{"names":{names},"hash":"{HASH}","dirty":{dirty},"language":null,"selection":{{"start":0,"end":3,"top":2,"left":0}}}}"#
        )
    }

    #[test]
    fn root_records_round_trip_byte_for_byte() {
        let root = WorkspaceRecord::of_root(true, Some((r"C:\Projetos\app", "1:2:3/4:5:6")));
        let text = root.serialize();
        assert_eq!(
            text,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{"path":"C:\\Projetos\\app","chain":"1:2:3/4:5:6"},"files":[],"active":null}"#
        );
        assert_eq!(record(&text), Ok(root));
        assert_eq!(
            WorkspaceRecord::of_root(false, Some(("C:\\x", "1"))).serialize(),
            r#"{"kind":"geppio-workspace-session","version":1,"remember":false,"project":null,"files":[],"active":null}"#
        );
        assert_eq!(
            WorkspaceRecord::of_root(true, None),
            WorkspaceRecord::empty(true)
        );
        // A byte-order mark is dropped like TextDecoder does.
        let mut bom = vec![0xef, 0xbb, 0xbf];
        bom.extend(text.as_bytes());
        assert!(parse(&bom).is_ok());
    }

    #[test]
    fn the_record_schema_is_enforced() {
        let ok = format!(
            r#"{{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{{"path":"C:\\p","chain":"1:2:3"}},"files":[{},{}],"active":1,"arrangement":{{"split":true,"active":1,"sides":[[0],[1]],"selected":[0,1],"pinned":[1]}}}}"#,
            file(r#"["src","a.ts"]"#, true),
            file(r#"["b.md"]"#, false)
        );
        let parsed = record(&ok).expect("valid full record");
        assert_eq!(parsed.files.len(), 2);
        assert_eq!(parsed.unsaved(), 1);
        assert_eq!(record(&parsed.serialize()), Ok(parsed.clone()));
        for bad in [
            "",
            "[]",
            "null",
            r#"{"kind":"geppio-workspace-session","version":2,"remember":true,"project":null,"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":null,"files":[],"active":null,"extra":1}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":"yes","project":null,"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":null,"files":[],"active":0}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":null,"files":[]}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":false,"project":{"path":"C:\\p","chain":"1"},"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{"path":"C:\\p\\","chain":"1"},"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{"path":"\\\\server\\share","chain":"1"},"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{"path":"C:\\p","chain":"a"},"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{"path":"C:\\p","chain":""},"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{"path":"C:\\p\u0001","chain":"1"},"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{"path":"C:\\p","chain":"1","x":1},"files":[],"active":null}"#,
            r#"{"kind":"geppio-workspace-session","version":1,"remember":true,"project":null,"files":[],"active":null,"arrangement":null}"#,
        ] {
            assert_eq!(record(bad), Err(Invalid), "{bad}");
        }
        let with_files = |files: &str, active: i64| {
            format!(
                r#"{{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{{"path":"C:\\p","chain":"1"}},"files":[{files}],"active":{active}}}"#
            )
        };
        assert!(record(&with_files(&file(r#"["a"]"#, false), 0)).is_ok());
        assert!(record(&with_files(&file(r#"["a"]"#, false), 1)).is_err());
        assert!(record(&with_files(&file(r#"[".git","a"]"#, false), 0)).is_err());
        assert!(record(&with_files(&file(r#"[]"#, false), 0)).is_err());
        let twins = format!(
            "{},{}",
            file(r#"["A.md"]"#, false),
            file(r#"["a.MD"]"#, false)
        );
        assert!(record(&with_files(&twins, 0)).is_err());
        let nine = vec![file(r#"["x"]"#, false); 9].join(",");
        assert!(record(&with_files(&nine, 0)).is_err());
        assert!(parse(&[0xff, 0xfe]).is_err());
        assert!(parse(&vec![b' '; LIMIT + 1]).is_err());
    }

    #[test]
    fn status_and_messages_follow_the_recorded_texts() {
        let mut state = WorkspaceState::default();
        assert_eq!(
            state.status(),
            WorkspaceStatus {
                remember: true,
                recovery: None,
                error: None,
                notice: None
            }
        );
        state.saved(WorkspaceRecord::of_root(
            true,
            Some((r"C:\proj\projeto-teste", "1")),
        ));
        let recovery = state.status().recovery.expect("recovery");
        assert_eq!(
            (recovery.name, recovery.tabs),
            (TextArg::Plain("projeto-teste".into()), 0)
        );
        state.loaded(Err(Invalid));
        assert_eq!(state.status().error, Some(METADATA_ERROR));
        assert!(!state.status().remember && state.status().recovery.is_none());
        assert_eq!(recovery_name("C:\\"), TextArg::from(Msg::ProjectUnnamed));
        assert_eq!(recovery_name("C:\\").render(PtBr), "Projeto");
        assert_eq!(
            recovery_name(&format!("C:\\{}", "é".repeat(300)))
                .render(PtBr)
                .chars()
                .count(),
            255
        );
        assert_eq!(restore_question("app").render(PtBr), "Restaurar app?");
        assert_eq!(restore_question("app").render(En), "Restore app?");
        // Bidirectional and other format controls never reach the consent as such.
        assert_eq!(
            restore_question("a\u{202E}txt.exe").render(PtBr),
            "Restaurar a\u{FFFD}txt.exe?"
        );
        assert!(
            restore_detail("C:\\p\u{2066}x\u{200F}\u{061C}\u{FEFF}", 0)
                .render(PtBr)
                .starts_with("Pasta: C:\\p\u{FFFD}x\u{FFFD}\u{FFFD}\u{FFFD}\n")
        );
        assert_eq!(display_safe("café 😀"), "café 😀");
        // A C1 next-line or a line separator cannot fake a second line.
        assert_eq!(
            display_safe("a\u{85}Pasta: b\u{2028}c\u{7}"),
            "a\u{FFFD}Pasta: b\u{FFFD}c\u{FFFD}"
        );
        assert_eq!(
            restore_detail("C:\\app", 0).render(PtBr),
            "Pasta: C:\\app\n\nSomente arquivos salvos, abas e estado limpo de visualização serão reabertos após validação. As cópias locais são oferecidas separadamente no editor."
        );
        assert!(
            restore_detail("C:\\app", 2)
                .render(PtBr)
                .ends_with("no editor. Havia 2 rascunhos na última lembrança do projeto.")
        );
        assert!(
            restore_detail("C:\\app", 1)
                .render(PtBr)
                .ends_with("no editor. Havia 1 rascunho na última lembrança do projeto.")
        );
        // A path that looks like a placeholder stays as written.
        assert!(
            restore_detail("C:\\{1}", 2)
                .render(En)
                .starts_with("Folder: C:\\{1}\n")
        );
        assert_eq!(
            restored_message(0, 0, false).render(PtBr),
            "Projeto e arquivos salvos restaurados. Desfazer e processos não são restaurados."
        );
        assert_eq!(
            restored_message(3, 2, true).render(PtBr),
            "3 abas indisponíveis não foram abertas. 2 arquivos alterados foram abertos pela decisão explícita. Rascunhos não salvos não foram recuperados; apenas o conteúdo atual do disco foi aberto."
        );
        assert_eq!(
            restored_message(1, 0, false).render(PtBr),
            "1 aba indisponível não foi aberta. Projeto e arquivos salvos restaurados. Desfazer e processos não são restaurados."
        );
        assert_eq!(
            restored_message(0, 1, true).render(En),
            "1 changed file was opened by explicit decision. Unsaved drafts were not recovered; only the current content on disk was opened."
        );
        let changed = changed_dialog("src/a\u{202E}.md");
        assert_eq!(
            changed.message.render(PtBr),
            "src/a\u{FFFD}.md mudou desde a sessão anterior."
        );
        assert_eq!(changed.buttons[changed.default], Msg::ProjectChangedCancel);
        assert_eq!(Changed::from_button(changed.cancel), Changed::Cancel);
    }

    #[test]
    fn version_1_envelope_integers_and_limits() {
        let base = |rest: &str| {
            format!(
                r#"{{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{{"path":"C:\\p","chain":"1"}},{rest}}}"#
            )
        };
        let one = |selection: &str| {
            base(&format!(
                r#""files":[{{"names":["a"],"hash":"{HASH}","dirty":false,"language":null,"selection":{selection}}}],"active":0"#
            ))
        };
        let ok = one(r#"{"start":1048576,"end":0,"top":10000000,"left":0}"#);
        let parsed = record(&ok).expect("the limits are inclusive");
        assert_eq!(parsed.serialize(), ok, "the same bytes again");
        for bad in [
            one(r#"{"start":1048577,"end":0,"top":0,"left":0}"#),
            one(r#"{"start":0,"end":0,"top":10000001,"left":0}"#),
            one(r#"{"start":0.5,"end":0,"top":0,"left":0}"#),
            one(r#"{"start":0,"end":0,"top":1.5,"left":0}"#),
            one(r#"{"start":-1,"end":0,"top":0,"left":0}"#),
            one(r#"{"start":0,"end":0,"top":0}"#),
            one("[0,0,0,0]"),
            base(r#""files":[],"active":-1"#),
            base(r#""files":[]"#),
            base(
                r#""files":[],"active":null,"arrangement":{"split":false,"active":0,"sides":[[],[]],"selected":[null,null],"pinned":[]},"arrangement":null"#,
            ),
            ok.replace("geppio-workspace-session", "geppio-workbench"),
            ok.replace(r#""version":1"#, r#""version":2"#),
            ok.replace(
                r#""kind":"geppio-workspace-session","version":1"#,
                r#""schemaVersion":1"#,
            ),
        ] {
            assert_eq!(record(&bad), Err(Invalid), "{bad}");
        }
        // Nested too deeply.
        let deep = base(&format!(
            r#""files":[],"active":null,"x":{}{}"#,
            "[".repeat(70),
            "]".repeat(70)
        ));
        assert_eq!(record(&deep), Err(Invalid));
        // Without files the arrangement may be present, empty, but never null.
        let empty = r#""files":[],"active":null,"arrangement":{"split":false,"active":0,"sides":[[],[]],"selected":[null,null],"pinned":[]}"#;
        assert!(record(&base(empty)).is_ok());
        assert_eq!(
            record(&base(r#""files":[],"active":null,"arrangement":null"#)),
            Err(Invalid)
        );
    }

    #[test]
    fn selections_count_characters_at_the_editor_boundary() {
        let text = "a😀b";
        // UTF-16: a=0, 😀=1..3, b=3.
        assert_eq!(chars_of_utf16(text, 0), 0);
        assert_eq!(chars_of_utf16(text, 1), 1);
        assert_eq!(chars_of_utf16(text, 2), 1, "inside the pair");
        assert_eq!(chars_of_utf16(text, 3), 2);
        assert_eq!(chars_of_utf16(text, 4), 3);
        assert_eq!(chars_of_utf16(text, 99), 3);
        assert_eq!(utf16_of_chars(text, 2), 3);
        assert_eq!(utf16_of_chars(text, 99), 4);
        assert_eq!(
            bounded_selection(2, 9_999_999, -4.0, 1.6),
            Selection {
                start: 2,
                end: OFFSET_LIMIT,
                top: 0,
                left: 2
            }
        );
    }

    #[test]
    fn languages_are_stored_as_ids() {
        let with_language = |language: &str| {
            let file = file(r#"["a.ts"]"#, false)
                .replace(r#""language":null"#, &format!(r#""language":{language}"#));
            record(&format!(
                r#"{{"kind":"geppio-workspace-session","version":1,"remember":true,"project":{{"path":"C:\\p","chain":"1"}},"files":[{file}],"active":0}}"#
            ))
        };
        for id in LANGUAGES {
            let parsed = with_language(&format!("\"{id}\"")).expect("a language id");
            assert_eq!(parsed.files[0].language.as_deref(), Some(id));
            assert!(crate::document::DocumentLanguage::from_id(id).is_some());
        }
        // Display names are not ids.
        for label in ["\"TypeScript\"", "\"Texto simples\"", "\"Rust\"", "1"] {
            assert_eq!(with_language(label), Err(Invalid), "{label}");
        }
    }
}
