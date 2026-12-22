//! The words the Git views show, as messages: change labels and groups, the Explorer badges
//! and their descriptions, the Explorer's Git line and the context bar chips.

use std::collections::{BTreeMap, BTreeSet};

use geppio_i18n::{Msg, Text, TextArg, plural};

use super::status::{GitChange, GitStatus};

/// The label of a status column.
pub fn change_label(column: char) -> Option<Msg> {
    Some(match column {
        'M' => Msg::GitStatusModified,
        'A' => Msg::GitStatusAdded,
        'D' => Msg::GitStatusDeleted,
        'R' => Msg::GitStatusRenamed,
        'C' => Msg::GitStatusCopied,
        'U' => Msg::GitStatusConflict,
        'T' => Msg::GitStatusTypeChanged,
        _ => return None,
    })
}

/// A status label: its message, or a porcelain column without one, shown as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusLabel {
    Known(Msg),
    Column(char),
}

/// The label of a status column, or the column itself.
pub fn status_label(column: char) -> StatusLabel {
    change_label(column).map_or(StatusLabel::Column(column), StatusLabel::Known)
}

/// The layer a list group shows and acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Index,
    Working,
}

/// A row's status label in a group: conflict, new, or the layer's column label.
pub fn row_label(change: &GitChange, layer: Layer) -> StatusLabel {
    if change.conflict {
        return StatusLabel::Known(Msg::GitStatusConflict);
    }
    if change.untracked {
        return StatusLabel::Known(Msg::GitStatusNew);
    }
    status_label(match layer {
        Layer::Index => change.index,
        Layer::Working => change.working,
    })
}

/// The four groups of the changes list, in order: title, layer and members.
pub fn groups(changes: &[GitChange]) -> Vec<(Msg, Layer, Vec<&GitChange>)> {
    let pick = |f: &dyn Fn(&GitChange) -> bool| changes.iter().filter(|c| f(c)).collect::<Vec<_>>();
    vec![
        (
            Msg::GitGroupConflicts,
            Layer::Working,
            pick(&|c| c.conflict),
        ),
        (
            Msg::GitGroupStaged,
            Layer::Index,
            pick(&|c| !c.conflict && !c.untracked && c.index != ' '),
        ),
        (
            Msg::GitGroupUnstaged,
            Layer::Working,
            pick(&|c| !c.conflict && !c.untracked && c.working != ' '),
        ),
        (
            Msg::GitGroupUntracked,
            Layer::Working,
            pick(&|c| c.untracked),
        ),
    ]
}

/// A row's action: stage from the working layers, unstage from the index.
pub fn action_label(layer: Layer) -> Msg {
    match layer {
        Layer::Index => Msg::GitUnstage,
        Layer::Working => Msg::GitStage,
    }
}

/// The action's accessible name, with the file's name as `{0}`.
pub fn action_named(layer: Layer) -> Msg {
    match layer {
        Layer::Index => Msg::GitUnstageNamed,
        Layer::Working => Msg::GitStageNamed,
    }
}

/// The action's tooltip without a refusal reason.
pub fn action_title(layer: Layer) -> Msg {
    match layer {
        Layer::Index => Msg::GitUnstageHint,
        Layer::Working => Msg::GitStageHint,
    }
}

/// A row's tooltip: `previous → name` or the name.
pub fn row_title(change: &GitChange) -> String {
    match &change.previous {
        Some(previous) => format!("{previous} → {}", change.name),
        None => change.name.clone(),
    }
}

/// The policy line of the changes list.
pub const CHANGES_POLICY: Msg = Msg::GitChangesPolicy;
/// The policy line of the history list.
pub const HISTORY_POLICY: Msg = Msg::GitHistoryPolicy;
/// The panel without an open folder.
pub const NO_ROOT: Msg = Msg::GitNoRoot;
/// A clean working tree.
pub const CLEAN: Msg = Msg::GitClean;
/// A query in flight.
pub const QUERYING: Msg = Msg::GitQuerying;

/// The comparison dialog's caption: the basis, then the projection note.
pub fn comparison_note(basis: Msg) -> Text {
    Text::new(Msg::GitComparisonNote).arg(basis)
}

/// A badge on an Explorer row and its description (`GitDecoration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration {
    pub badge: String,
    pub description: Text,
}

fn decoration_label(column: &str) -> Option<Msg> {
    Some(match column {
        "M" => Msg::GitStatusModified,
        "U" => Msg::GitDecorationUntracked,
        "A" => Msg::GitStatusAdded,
        "D" => Msg::GitDecorationDeleted,
        "R" => Msg::GitStatusRenamed,
        "C" => Msg::GitStatusCopied,
        "T" => Msg::GitStatusTypeChanged,
        "I" => Msg::GitDecorationIgnored,
        _ => return None,
    })
}

pub fn file_decoration(change: &GitChange) -> Decoration {
    if change.conflict {
        return Decoration {
            badge: "!".to_owned(),
            description: Text::new(Msg::GitDecorationConflict)
                .arg(change.index)
                .arg(change.working),
        };
    }
    if change.untracked {
        return Decoration {
            badge: "U".to_owned(),
            description: Text::new(Msg::GitDecorationUntracked),
        };
    }
    if change.index == '!' && change.working == '!' {
        return Decoration {
            badge: "I".to_owned(),
            description: Text::new(Msg::GitDecorationIgnored),
        };
    }
    let index = change.index.to_string();
    let working = change.working.to_string();
    let (index, working) = (index.trim(), working.trim());
    let layer = |column: &str| decoration_label(column).unwrap_or(Msg::GitDecorationUnchanged);
    let msg = match &change.previous {
        None => Msg::GitDecorationLayers,
        Some(_) if index == "C" || working == "C" => Msg::GitDecorationCopied,
        Some(_) => Msg::GitDecorationRenamed,
    };
    let mut description = Text::new(msg).arg(layer(index)).arg(layer(working));
    if let Some(previous) = &change.previous {
        description = description.arg(previous);
    }
    let badge = [index, working]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("·");
    Decoration { badge, description }
}

/// The Explorer's badges of one snapshot: files by repository-relative
/// name, folders by relative path (the root is `""`) with the count of distinct changes
/// below them. Ignored records are not counted; a rename counts once for both folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decorations {
    pub files: BTreeMap<String, Decoration>,
    pub folders: BTreeMap<String, Decoration>,
}

pub fn decorations(status: Option<&GitStatus>) -> Decorations {
    let mut files = BTreeMap::new();
    let mut descendants: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for change in status.map_or(&[][..], |s| s.changes.as_slice()) {
        files.insert(change.name.clone(), file_decoration(change));
        if change.index == '!' && change.working == '!' {
            continue;
        }
        let mut names = vec![change.name.as_str()];
        if let Some(previous) = &change.previous
            && (change.index == 'R' || change.working == 'R')
        {
            names.push(previous);
        }
        for name in names {
            let parts: Vec<&str> = name.split('/').collect();
            for depth in 0..parts.len() {
                descendants
                    .entry(parts[..depth].join("/"))
                    .or_default()
                    .insert(change.id);
            }
        }
    }
    let folders = descendants
        .into_iter()
        .map(|(name, entries)| {
            let n = entries.len();
            (
                name,
                Decoration {
                    badge: n.to_string(),
                    description: Text::count(
                        n,
                        Msg::GitDecorationFolderOne,
                        Msg::GitDecorationFolderOther,
                    ),
                },
            )
        })
        .collect();
    Decorations { files, folders }
}

/// What a snapshot's branch shows: the branch's name as written, or a detached `HEAD` and
/// its 12-digit object name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Branch {
    Name(String),
    Detached(String),
}

impl Branch {
    pub fn of(status: &GitStatus) -> Self {
        if status.detached {
            Self::Detached(status.branch.clone())
        } else {
            Self::Name(status.branch.clone())
        }
    }

    /// The branch as the argument of a message.
    fn arg(&self) -> TextArg {
        match self {
            Self::Name(name) => name.into(),
            Self::Detached(object) => Text::new(Msg::GitDetachedHead).arg(object).into(),
        }
    }
}

/// The Explorer's Git line (`.explorer-git-status`). While Git runs (`busy`), a snapshot
/// stays until its replacement comes: the line then reads as at rest.
pub fn explorer_line(busy: bool, error: Option<&Text>, status: Option<&GitStatus>) -> Text {
    if busy && status.is_none() {
        return Text::new(Msg::GitExplorerQuerying);
    }
    if let Some(error) = error {
        return Text::new(Msg::GitExplorerError).arg(error.clone());
    }
    match status {
        Some(status) if status.changes.is_empty() => {
            Text::new(Msg::GitExplorerClean).arg(Branch::of(status).arg())
        }
        Some(status) => {
            let n = status.changes.len();
            let msg = plural(n, Msg::GitExplorerChangesOne, Msg::GitExplorerChangesOther);
            Text::new(msg).arg(Branch::of(status).arg()).arg(n)
        }
        None => Text::new(Msg::GitExplorerWaiting),
    }
}

/// The Explorer's Git line tooltip.
pub fn explorer_title(error: Option<&Text>) -> Text {
    error
        .cloned()
        .unwrap_or_else(|| Text::new(Msg::GitExplorerHint))
}

/// The context bar's two chips for an open project: the branch chip (`None` before the
/// first snapshot, which shows the product name) and the state chip, each with its tooltip.
/// While Git runs (`busy`), they keep what a snapshot says, as [`explorer_line`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chips {
    pub branch: Option<Branch>,
    pub branch_title: Text,
    pub state: Text,
    pub state_title: Text,
}

pub fn context_chips(busy: bool, error: Option<&Text>, status: Option<&GitStatus>) -> Chips {
    let state = if busy && status.is_none() {
        Text::new(Msg::GitChipQuerying)
    } else if error.is_some() {
        Text::new(Msg::GitChipUnavailable)
    } else {
        match status {
            None => Text::new(Msg::GitChipWaiting),
            Some(s) if s.changes.is_empty() => Text::new(Msg::GitChipClean),
            Some(s) => Text::count(
                s.changes.len(),
                Msg::GitChipChangesOne,
                Msg::GitChipChangesOther,
            ),
        }
    };
    let title = |fallback: Msg| error.cloned().unwrap_or_else(|| Text::new(fallback));
    Chips {
        branch: status.map(Branch::of),
        branch_title: title(Msg::GitChipBranchHint),
        state,
        state_title: title(Msg::GitChipStateHint),
    }
}

#[cfg(test)]
mod tests {
    use geppio_i18n::Locale;

    use super::*;

    fn change(id: u64, name: &str, columns: &str, previous: Option<&str>) -> GitChange {
        let mut c = columns.chars();
        let (index, working) = (c.next().unwrap(), c.next().unwrap());
        GitChange {
            id,
            name: name.to_owned(),
            previous: previous.map(str::to_owned),
            index,
            working,
            conflict: index == 'U' || working == 'U',
            untracked: columns == "??",
            stage: false,
            unstage: false,
            action_reason: None,
        }
    }

    fn snapshot(changes: Vec<GitChange>) -> GitStatus {
        GitStatus {
            name: "repo-teste".into(),
            branch: "main".into(),
            detached: false,
            changes,
        }
    }

    fn pt(text: &Text) -> String {
        text.render(Locale::PtBr)
    }

    fn pt_label(label: StatusLabel) -> String {
        match label {
            StatusLabel::Known(msg) => geppio_i18n::text(Locale::PtBr, msg).to_owned(),
            StatusLabel::Column(column) => column.to_string(),
        }
    }

    #[test]
    fn s80_badges_and_folder_counts() {
        let status = snapshot(vec![
            change(1, "LEIA-ME.md", "M ", None),
            change(2, "src/main.ts", " M", None),
            change(3, "docs/notas.txt", "??", None),
        ]);
        let d = decorations(Some(&status));
        assert_eq!(d.files["docs/notas.txt"].badge, "U");
        assert_eq!(
            pt(&d.files["docs/notas.txt"].description),
            "Não versionado (não rastreado pelo Git)"
        );
        assert_eq!(d.files["src/main.ts"].badge, "M");
        assert_eq!(
            pt(&d.files["src/main.ts"].description),
            "Índice: sem alteração; árvore de trabalho: Modificado."
        );
        assert_eq!(
            pt(&d.files["LEIA-ME.md"].description),
            "Índice: Modificado; árvore de trabalho: sem alteração."
        );
        assert_eq!(d.folders[""].badge, "3");
        assert_eq!(
            pt(&d.folders["docs"].description),
            "1 arquivo com alterações Git nos descendentes (índice ou disco)."
        );
        assert_eq!(
            pt(&d.folders[""].description),
            "3 arquivos com alterações Git nos descendentes (índice ou disco)."
        );
        assert_eq!(d.folders["src"].badge, "1");
        assert_eq!(d.folders.len(), 3);
        assert_eq!(decorations(None), Decorations::default());
    }

    #[test]
    fn both_layers_renames_and_conflicts() {
        let status = snapshot(vec![
            change(1, "a/b.txt", "MM", None),
            change(2, "x/novo.txt", "R ", Some("y/velho.txt")),
            change(3, "c.txt", "UU", None),
        ]);
        let d = decorations(Some(&status));
        assert_eq!(d.files["a/b.txt"].badge, "M·M");
        assert_eq!(
            pt(&d.files["x/novo.txt"].description),
            "Índice: Renomeado; árvore de trabalho: sem alteração. Renomeado de y/velho.txt."
        );
        assert_eq!(d.files["c.txt"].badge, "!");
        assert_eq!(
            pt(&d.files["c.txt"].description),
            "Conflito (índice: U; árvore de trabalho: U)."
        );
        // The rename counts once at the root and once in each folder.
        assert_eq!(d.folders[""].badge, "3");
        assert_eq!(d.folders["x"].badge, "1");
        assert_eq!(d.folders["y"].badge, "1");
    }

    #[test]
    fn groups_labels_and_lines() {
        let changes = vec![
            change(1, "LEIA-ME.md", "M ", None),
            change(2, "src/main.ts", " M", None),
            change(3, "docs/notas.txt", "??", None),
            change(4, "both.txt", "MD", None),
        ];
        let g = groups(&changes);
        let names = |i: usize| g[i].2.iter().map(|c| c.name.as_str()).collect::<Vec<_>>();
        assert_eq!(g[1].0, Msg::GitGroupStaged);
        assert_eq!(names(0), Vec::<&str>::new());
        assert_eq!(names(1), ["LEIA-ME.md", "both.txt"]);
        assert_eq!(names(2), ["src/main.ts", "both.txt"]);
        assert_eq!(names(3), ["docs/notas.txt"]);
        assert_eq!(pt_label(row_label(&changes[3], Layer::Working)), "Excluído");
        assert_eq!(pt_label(row_label(&changes[2], Layer::Working)), "Novo");
        assert_eq!(pt_label(row_label(&changes[0], Layer::Index)), "Modificado");
        assert_eq!(pt_label(status_label('?')), "?");
        assert_eq!(action_label(Layer::Index), Msg::GitUnstage);
        let status = snapshot(changes);
        assert_eq!(
            pt(&explorer_line(false, None, Some(&status))),
            "Git · main · 4 arquivos com alterações"
        );
        assert_eq!(
            pt(&explorer_line(true, None, Some(&status))),
            "Git · main · 4 arquivos com alterações",
            "the snapshot stays while Git runs"
        );
        assert_eq!(pt(&explorer_line(true, None, None)), "Git: consultando…");
        assert_eq!(
            pt(&explorer_line(false, None, None)),
            "Git: aguardando consulta"
        );
        let error = Text::new(Msg::GitErrorBusy);
        assert_eq!(
            pt(&explorer_line(false, Some(&error), None)),
            "Git: Aguarde a consulta Git em andamento."
        );
        let clean = snapshot(Vec::new());
        assert_eq!(
            pt(&explorer_line(false, None, Some(&clean))),
            "Git · main · árvore limpa"
        );
        let detached = GitStatus {
            branch: "8f283991ce48".into(),
            detached: true,
            ..snapshot(vec![change(1, "a.txt", " M", None)])
        };
        assert_eq!(
            pt(&explorer_line(false, None, Some(&detached))),
            "Git · HEAD destacado · 8f283991ce48 · 1 arquivo com alterações"
        );
        let chips = context_chips(false, None, Some(&status));
        assert_eq!(pt(&chips.state), "4 alterações");
        assert_eq!(chips.branch, Some(Branch::Name("main".into())));
        let one = context_chips(false, None, Some(&detached));
        assert_eq!(pt(&one.state), "1 alteração");
        assert_eq!(one.branch, Some(Branch::Detached("8f283991ce48".into())));
        assert_eq!(pt(&context_chips(false, None, Some(&clean)).state), "Limpo");
        let waiting = context_chips(false, None, None);
        assert_eq!(waiting.branch, None);
        assert_eq!(pt(&waiting.branch_title), "Git local");
        assert_eq!(pt(&waiting.state), "Aguardando");
        assert_eq!(pt(&waiting.state_title), "Estado do disco salvo");
        let failed = context_chips(false, Some(&error), None);
        assert_eq!(pt(&failed.state), "Indisponível");
        assert_eq!(failed.state_title, error);
        assert_eq!(pt(&context_chips(true, None, None).state), "Consultando…");
        assert_eq!(context_chips(true, None, Some(&status)), chips);
    }
}
