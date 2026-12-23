//! The words the Git views show, as messages: change labels and groups, the Explorer badges
//! and their descriptions, the Explorer's Git line and the context bar chips.

use std::collections::BTreeMap;

use geppio_i18n::{Msg, Text, TextArg, plural};

use super::limits::LISTED;
use super::status::{GitChange, GitStatus, listed};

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

/// A group of the changes list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: Msg,
    pub layer: Layer,
    /// The places, among the changes, of those of the group that the panel lists.
    pub(super) listed: Vec<usize>,
    /// The changes of the group, listed or not.
    pub count: usize,
}

/// The four groups of the changes list, in order.
pub(super) fn groups(changes: &[GitChange]) -> Vec<Group> {
    let group = |title, layer| Group {
        title,
        layer,
        listed: Vec::new(),
        count: 0,
    };
    let mut groups = vec![
        group(Msg::GitGroupConflicts, Layer::Working),
        group(Msg::GitGroupStaged, Layer::Index),
        group(Msg::GitGroupUnstaged, Layer::Working),
        group(Msg::GitGroupUntracked, Layer::Working),
    ];
    for change in changes {
        for (group, member) in groups.iter_mut().zip(membership(change)) {
            group.count += usize::from(member);
        }
    }
    for (at, change) in listed(changes) {
        for (group, member) in groups.iter_mut().zip(membership(change)) {
            if member {
                group.listed.push(at);
            }
        }
    }
    groups
}

/// Whether `change` is in each of the four groups: a file changed in both columns is in two.
fn membership(change: &GitChange) -> [bool; 4] {
    let known = !change.conflict && !change.untracked;
    [
        change.conflict,
        known && change.index != ' ',
        known && change.working != ' ',
        change.untracked,
    ]
}

/// The line over the changes where the list is not all of them: how many it has and how many
/// there are, or the number past which they were not counted.
pub fn first_changes(status: &GitStatus) -> Option<Text> {
    let total = status.changes.len();
    let msg = match status.more {
        true => Msg::GitFirstChangesMore,
        false if total > LISTED => Msg::GitFirstChanges,
        false => return None,
    };
    let numbers = [total.min(LISTED), total].map(TextArg::grouped);
    Some(Text::with(msg, numbers))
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

/// The action's tooltip: why it may not run, for its file's own reason or because the rows wait
/// for Git (`waits`), else what it does.
pub fn action_tip(change: &GitChange, layer: Layer, waits: bool) -> Msg {
    let hint = match layer {
        Layer::Index => Msg::GitUnstageHint,
        Layer::Working => Msg::GitStageHint,
    };
    let wait = waits.then_some(Msg::GitErrorBusy);
    change.action_reason.or(wait).unwrap_or(hint)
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
    /// A file's letters, as written, or a folder's number of changes.
    pub badge: TextArg,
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
            badge: "!".into(),
            description: Text::new(Msg::GitDecorationConflict)
                .arg(change.index)
                .arg(change.working),
        };
    }
    if change.untracked {
        return Decoration {
            badge: "U".into(),
            description: Text::new(Msg::GitDecorationUntracked),
        };
    }
    if change.index == '!' && change.working == '!' {
        return Decoration {
            badge: "I".into(),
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
    Decoration {
        badge: badge.into(),
        description,
    }
}

/// The Explorer's badges of one snapshot: files by repository-relative
/// name, folders by relative path (the root is `""`) with the count of distinct changes
/// below them. Ignored records are not counted; a rename counts once for both folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decorations {
    pub files: BTreeMap<String, Decoration>,
    pub folders: BTreeMap<String, Decoration>,
}

/// The folders above `name`, from the root down, each by its relative path.
fn folders(name: &str) -> impl Iterator<Item = &str> {
    let below = name.match_indices('/').map(|(at, _)| &name[..at]);
    std::iter::once("").chain(below)
}

/// Whether `folder` is above `name`.
fn above(folder: &str, name: &str) -> bool {
    let below = name.strip_prefix(folder);
    folder.is_empty() || below.is_some_and(|below| below.starts_with('/'))
}

pub(super) fn decorations(changes: &[GitChange]) -> Decorations {
    let mut files = BTreeMap::new();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for change in changes {
        files.insert(change.name.clone(), file_decoration(change));
        if change.index == '!' && change.working == '!' {
            continue;
        }
        let renamed = change.index == 'R' || change.working == 'R';
        let original = change.previous.as_deref().filter(|_| renamed);
        // A folder above both names of a rename has one change below it.
        let left = original.into_iter().flat_map(folders);
        let left = left.filter(|folder| !above(folder, &change.name));
        for folder in folders(&change.name).chain(left) {
            *counts.entry(folder).or_default() += 1;
        }
    }
    let folders = counts
        .into_iter()
        .map(|(name, n)| {
            (
                name.to_owned(),
                Decoration {
                    badge: TextArg::grouped(n),
                    description: Text::count_grouped(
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
            let msg = match status.more {
                true => Msg::GitExplorerChangesMore,
                false => plural(n, Msg::GitExplorerChangesOne, Msg::GitExplorerChangesOther),
            };
            let branch = Branch::of(status).arg();
            Text::new(msg).arg(branch).arg(TextArg::grouped(n))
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
            Some(s) if s.more => {
                Text::new(Msg::GitChipChangesMore).arg(TextArg::grouped(s.changes.len()))
            }
            Some(s) => Text::count_grouped(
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
            more: false,
        }
    }

    /// `n` new files at the root.
    fn many(n: u64) -> Vec<GitChange> {
        (0..n)
            .map(|id| change(id, &format!("f{id:05}"), "??", None))
            .collect()
    }

    fn pt(text: &Text) -> String {
        text.render(Locale::PtBr)
    }

    /// `text` in English and in pt-BR.
    fn both(text: &Text) -> [String; 2] {
        [Locale::En, Locale::PtBr].map(|locale| text.render(locale))
    }

    fn badge(decoration: &Decoration) -> String {
        decoration.badge.render(Locale::PtBr)
    }

    fn pt_label(label: StatusLabel) -> String {
        match label {
            StatusLabel::Known(msg) => geppio_i18n::text(Locale::PtBr, msg).to_owned(),
            StatusLabel::Column(column) => column.to_string(),
        }
    }

    #[test]
    fn s80_badges_and_folder_counts() {
        let d = decorations(&[
            change(1, "LEIA-ME.md", "M ", None),
            change(2, "src/main.ts", " M", None),
            change(3, "docs/notas.txt", "??", None),
        ]);
        assert_eq!(badge(&d.files["docs/notas.txt"]), "U");
        assert_eq!(
            pt(&d.files["docs/notas.txt"].description),
            "Não versionado (não rastreado pelo Git)"
        );
        assert_eq!(badge(&d.files["src/main.ts"]), "M");
        assert_eq!(
            pt(&d.files["src/main.ts"].description),
            "Índice: sem alteração; árvore de trabalho: Modificado."
        );
        assert_eq!(
            pt(&d.files["LEIA-ME.md"].description),
            "Índice: Modificado; árvore de trabalho: sem alteração."
        );
        assert_eq!(badge(&d.folders[""]), "3");
        assert_eq!(
            pt(&d.folders["docs"].description),
            "1 arquivo com alterações Git nos descendentes (índice ou disco)."
        );
        assert_eq!(
            pt(&d.folders[""].description),
            "3 arquivos com alterações Git nos descendentes (índice ou disco)."
        );
        assert_eq!(badge(&d.folders["src"]), "1");
        assert_eq!(d.folders.len(), 3);
        assert_eq!(decorations(&[]), Decorations::default());
    }

    /// A folder's number is written as the language writes numbers, in the badge and in its
    /// description.
    #[test]
    fn a_folder_s_thousands_are_grouped() {
        let folder = &decorations(&many(1_234)).folders[""];
        let shown = [Locale::En, Locale::PtBr].map(|locale| folder.badge.render(locale));
        assert_eq!(shown, ["1,234", "1.234"]);
        assert_eq!(
            pt(&folder.description),
            "1.234 arquivos com alterações Git nos descendentes (índice ou disco)."
        );
    }

    #[test]
    fn both_layers_renames_and_conflicts() {
        let d = decorations(&[
            change(1, "a/b.txt", "MM", None),
            change(2, "x/novo.txt", "R ", Some("y/velho.txt")),
            change(3, "c.txt", "UU", None),
        ]);
        assert_eq!(badge(&d.files["a/b.txt"]), "M·M");
        assert_eq!(
            pt(&d.files["x/novo.txt"].description),
            "Índice: Renomeado; árvore de trabalho: sem alteração. Renomeado de y/velho.txt."
        );
        assert_eq!(badge(&d.files["c.txt"]), "!");
        assert_eq!(
            pt(&d.files["c.txt"].description),
            "Conflito (índice: U; árvore de trabalho: U)."
        );
        // The rename counts once at the root and once in each folder.
        assert_eq!(badge(&d.folders[""]), "3");
        assert_eq!(badge(&d.folders["x"]), "1");
        assert_eq!(badge(&d.folders["y"]), "1");
    }

    /// Each folder above a rename has it once, those above both of its names too; a copy's
    /// original did not change.
    #[test]
    fn a_rename_counts_once_in_each_folder_above_it() {
        let counts = |columns: &str, to: &str, from: &str| -> Vec<(String, String)> {
            let folders = decorations(&[change(1, to, columns, Some(from))]).folders;
            let count = |(name, d): (String, Decoration)| (name, badge(&d));
            folders.into_iter().map(count).collect()
        };
        let once = |names: &[&str]| -> Vec<(String, String)> {
            let one = |name: &&str| ((*name).to_owned(), "1".to_owned());
            names.iter().map(one).collect()
        };
        assert_eq!(
            counts("R ", "a/b/c/new.txt", "a/b/d/old.txt"),
            once(&["", "a", "a/b", "a/b/c", "a/b/d"])
        );
        assert_eq!(counts(" R", "a/new.txt", "a/old.txt"), once(&["", "a"]));
        assert_eq!(counts("R ", "new.txt", "a/old.txt"), once(&["", "a"]));
        assert_eq!(counts("C ", "a/new.txt", "b/old.txt"), once(&["", "a"]));
        // A name that only starts like a folder's is not below it.
        assert_eq!(
            counts("R ", "abc/new.txt", "ab/old.txt"),
            once(&["", "ab", "abc"])
        );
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
        let names = |i: usize| -> Vec<&str> {
            assert_eq!(g[i].listed.len(), g[i].count, "all are listed");
            g[i].listed.iter().map(|at| &*changes[*at].name).collect()
        };
        assert_eq!(g[1].title, Msg::GitGroupStaged);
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

    /// A group counts all its changes and lists those there is room for: one with none of
    /// them still says how many it has.
    #[test]
    fn a_group_counts_the_changes_it_does_not_list() {
        let mut changes: Vec<GitChange> = (0..LISTED as u64)
            .map(|id| change(id, &format!("f{id:03}"), "MM", None))
            .collect();
        changes.extend([
            change(600, "z.txt", "UU", None),
            change(601, "new.txt", "??", None),
        ]);
        let told: Vec<(usize, Option<usize>, usize)> = groups(&changes)
            .iter()
            .map(|group| {
                (
                    group.listed.len(),
                    group.listed.last().copied(),
                    group.count,
                )
            })
            .collect();
        // The conflict takes the place of the last known file, in both of that one's groups.
        let known = (LISTED - 1, Some(LISTED - 2), LISTED);
        assert_eq!(told, [(1, Some(LISTED), 1), known, known, (0, None, 1)]);
    }

    /// The line is there when the list is not all the changes, and says "more than" where
    /// they were not all counted.
    #[test]
    fn the_first_changes_are_told_with_their_number() {
        let line = |changes: Vec<GitChange>, more: bool| {
            let status = GitStatus {
                more,
                ..snapshot(changes)
            };
            first_changes(&status).map(|text| both(&text))
        };
        assert_eq!(line(Vec::new(), false), None);
        assert_eq!(line(many(LISTED as u64), false), None);
        assert_eq!(
            line(many(LISTED as u64 + 1), false).unwrap(),
            [
                "Showing the first 512 of 513 changes.",
                "Exibindo as primeiras 512 de 513 alterações."
            ]
        );
        assert_eq!(
            line(many(10_000), true).unwrap(),
            [
                "Showing the first 512 of more than 10,000 changes.",
                "Exibindo as primeiras 512 de mais de 10.000 alterações."
            ]
        );
        // An output cut early can leave fewer than the list has room for.
        assert_eq!(
            line(many(3), true).unwrap()[0],
            "Showing the first 3 of more than 3 changes."
        );
    }

    /// The Explorer's line and the chip group their number, and say "more than" where the
    /// changes were not all counted.
    #[test]
    fn a_number_that_is_not_exact_is_told_as_such() {
        let exact = snapshot(many(1_234));
        let over = GitStatus {
            more: true,
            ..exact.clone()
        };
        let line = |status: &GitStatus| both(&explorer_line(false, None, Some(status)));
        let chip = |status: &GitStatus| both(&context_chips(false, None, Some(status)).state);
        assert_eq!(
            line(&exact),
            [
                "Git · main · 1,234 files with changes",
                "Git · main · 1.234 arquivos com alterações"
            ]
        );
        assert_eq!(chip(&exact), ["1,234 changes", "1.234 alterações"]);
        assert_eq!(
            line(&over),
            [
                "Git · main · more than 1,234 files with changes",
                "Git · main · mais de 1.234 arquivos com alterações"
            ]
        );
        assert_eq!(
            chip(&over),
            ["More than 1,234 changes", "Mais de 1.234 alterações"]
        );
    }

    /// While the rows wait for Git each action says so, unless its file has a reason of its own.
    #[test]
    fn an_action_says_why_it_may_not_run() {
        let mut file = change(1, "a.txt", " M", None);
        let tips =
            |file: &GitChange| [false, true].map(|waits| action_tip(file, Layer::Working, waits));
        assert_eq!(tips(&file), [Msg::GitStageHint, Msg::GitErrorBusy]);
        let unstage = action_tip(&file, Layer::Index, false);
        assert_eq!(unstage, Msg::GitUnstageHint);
        file.action_reason = Some(Msg::GitStageNotOrdinary);
        assert_eq!(tips(&file), [Msg::GitStageNotOrdinary; 2]);
    }
}
