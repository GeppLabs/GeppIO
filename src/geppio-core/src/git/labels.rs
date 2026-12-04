//! The words the Git views show: change labels and groups, the
//! Explorer badges and their descriptions, the Explorer's Git line and the context bar
//! chips.

use std::collections::{BTreeMap, BTreeSet};

use super::status::{GitChange, GitStatus};

/// The label of a status column.
pub fn change_label(column: char) -> Option<&'static str> {
    Some(match column {
        'M' => "Modificado",
        'A' => "Adicionado",
        'D' => "Excluído",
        'R' => "Renomeado",
        'C' => "Copiado",
        'U' => "Conflito",
        'T' => "Tipo alterado",
        _ => return None,
    })
}

/// The layer a list group shows and acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Index,
    Working,
}

/// A row's status label in a group: conflict, new, or the layer's column label.
pub fn row_label(change: &GitChange, layer: Layer) -> String {
    if change.conflict {
        return "Conflito".to_owned();
    }
    if change.untracked {
        return "Novo".to_owned();
    }
    let column = match layer {
        Layer::Index => change.index,
        Layer::Working => change.working,
    };
    change_label(column).map_or_else(|| column.to_string(), str::to_owned)
}

/// The four groups of the changes list, in order: title, layer and members.
pub fn groups(changes: &[GitChange]) -> Vec<(&'static str, Layer, Vec<&GitChange>)> {
    let pick = |f: &dyn Fn(&GitChange) -> bool| changes.iter().filter(|c| f(c)).collect::<Vec<_>>();
    vec![
        ("Conflitos", Layer::Working, pick(&|c| c.conflict)),
        (
            "Preparadas (índice)",
            Layer::Index,
            pick(&|c| !c.conflict && !c.untracked && c.index != ' '),
        ),
        (
            "Não preparadas",
            Layer::Working,
            pick(&|c| !c.conflict && !c.untracked && c.working != ' '),
        ),
        ("Não rastreados", Layer::Working, pick(&|c| c.untracked)),
    ]
}

/// A row's action: "Preparar" from the working layers, "Despreparar" from the index.
pub fn action_label(layer: Layer) -> &'static str {
    match layer {
        Layer::Index => "Despreparar",
        Layer::Working => "Preparar",
    }
}

/// The action's tooltip without a refusal reason.
pub fn action_title(layer: Layer) -> &'static str {
    match layer {
        Layer::Index => "Retirar este arquivo do índice; mantém o disco.",
        Layer::Working => "Preparar o arquivo salvo no disco; não salva o rascunho.",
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
pub const CHANGES_POLICY: &str = "Preparar usa o arquivo salvo no disco, sem salvar rascunhos. Configuração global ignorada; filtros não suportados. Comparação: HEAD → disco.";
/// The policy line of the history list.
pub const HISTORY_POLICY: &str = "A partir de HEAD, a lista segue apenas o primeiro pai de cada commit. Renomeações aparecem como exclusão e adição.";
/// The panel without an open folder.
pub const NO_ROOT: &str = "Abra uma pasta no Explorador para consultar sua raiz Git.";
/// A clean working tree.
pub const CLEAN: &str = "Árvore de trabalho limpa.";
/// A query in flight.
pub const QUERYING: &str = "Consultando Git…";
/// The comparison dialog's projection note after the basis.
pub const COMPARISON_NOTE: &str = "Somente leitura. EOL/BOM podem ser projetados pelo editor.";

/// A badge on an Explorer row and its description (`GitDecoration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration {
    pub badge: String,
    pub description: String,
}

fn decoration_label(column: &str) -> Option<&'static str> {
    Some(match column {
        "M" => "Modificado",
        "U" => "Unversionado (não rastreado pelo Git)",
        "A" => "Adicionado",
        "D" => "Deletado",
        "R" => "Renomeado",
        "C" => "Copiado",
        "T" => "Tipo alterado",
        "I" => "Ignorado",
        _ => return None,
    })
}

pub fn file_decoration(change: &GitChange) -> Decoration {
    if change.conflict {
        return Decoration {
            badge: "!".to_owned(),
            description: format!(
                "Conflito (índice: {}; árvore de trabalho: {}).",
                change.index, change.working
            ),
        };
    }
    if change.untracked {
        return Decoration {
            badge: "U".to_owned(),
            description: decoration_label("U").unwrap_or_default().to_owned(),
        };
    }
    if change.index == '!' && change.working == '!' {
        return Decoration {
            badge: "I".to_owned(),
            description: decoration_label("I").unwrap_or_default().to_owned(),
        };
    }
    let index = change.index.to_string();
    let working = change.working.to_string();
    let (index, working) = (index.trim(), working.trim());
    let origin = match &change.previous {
        Some(previous) => {
            let verb = if index == "C" || working == "C" {
                " Copiado de "
            } else {
                " Renomeado de "
            };
            format!("{verb}{previous}.")
        }
        None => String::new(),
    };
    let badge = [index, working]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("·");
    Decoration {
        badge,
        description: format!(
            "Índice: {}; árvore de trabalho: {}.{origin}",
            decoration_label(index).unwrap_or("sem alteração"),
            decoration_label(working).unwrap_or("sem alteração"),
        ),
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
                    description: format!(
                        "{n} arquivo(s) com alterações Git nos descendentes (índice ou disco)."
                    ),
                },
            )
        })
        .collect();
    Decorations { files, folders }
}

/// The Explorer's Git line (`.explorer-git-status`).
pub fn explorer_line(busy: bool, error: Option<&str>, status: Option<&GitStatus>) -> String {
    if busy {
        return "Git: consultando…".to_owned();
    }
    if let Some(error) = error {
        return format!("Git: {error}");
    }
    match status {
        Some(status) if status.changes.is_empty() => {
            format!("Git · {} · árvore limpa", status.branch)
        }
        Some(status) => format!(
            "Git · {} · {} arquivo(s) com alterações",
            status.branch,
            status.changes.len()
        ),
        None => "Git: aguardando consulta".to_owned(),
    }
}

/// The Explorer's Git line tooltip.
pub fn explorer_title(error: Option<&str>) -> String {
    error.map_or_else(
        || "Git usa o disco salvo; configuração global ignorada. Selecione a raiz exata de um repositório local comum.".to_owned(),
        str::to_owned,
    )
}

/// The context bar's two chips for an open project: the branch chip and
/// the state chip, each with its tooltip.
pub fn context_chips(
    busy: bool,
    error: Option<&str>,
    status: Option<&GitStatus>,
) -> [(String, String); 2] {
    let branch = status.map_or_else(|| "Git".to_owned(), |s| s.branch.clone());
    let state = if busy {
        "Consultando…".to_owned()
    } else if error.is_some() {
        "Indisponível".to_owned()
    } else {
        match status {
            None => "Aguardando".to_owned(),
            Some(s) if s.changes.is_empty() => "Limpo".to_owned(),
            Some(s) => format!("{} alterações", s.changes.len()),
        }
    };
    [
        (branch, error.unwrap_or("Git local").to_owned()),
        (state, error.unwrap_or("Estado do disco salvo").to_owned()),
    ]
}

#[cfg(test)]
mod tests {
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
            d.files["docs/notas.txt"].description,
            "Unversionado (não rastreado pelo Git)"
        );
        assert_eq!(d.files["src/main.ts"].badge, "M");
        assert_eq!(
            d.files["src/main.ts"].description,
            "Índice: sem alteração; árvore de trabalho: Modificado."
        );
        assert_eq!(
            d.files["LEIA-ME.md"].description,
            "Índice: Modificado; árvore de trabalho: sem alteração."
        );
        assert_eq!(d.folders[""].badge, "3");
        assert_eq!(
            d.folders["docs"].description,
            "1 arquivo(s) com alterações Git nos descendentes (índice ou disco)."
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
            d.files["x/novo.txt"].description,
            "Índice: Renomeado; árvore de trabalho: sem alteração. Renomeado de y/velho.txt."
        );
        assert_eq!(d.files["c.txt"].badge, "!");
        assert_eq!(
            d.files["c.txt"].description,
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
        assert_eq!(g[1].0, "Preparadas (índice)");
        assert_eq!(names(0), Vec::<&str>::new());
        assert_eq!(names(1), ["LEIA-ME.md", "both.txt"]);
        assert_eq!(names(2), ["src/main.ts", "both.txt"]);
        assert_eq!(names(3), ["docs/notas.txt"]);
        assert_eq!(row_label(&changes[3], Layer::Working), "Excluído");
        assert_eq!(row_label(&changes[2], Layer::Working), "Novo");
        assert_eq!(row_label(&changes[0], Layer::Index), "Modificado");
        assert_eq!(action_label(Layer::Index), "Despreparar");
        let status = snapshot(changes);
        assert_eq!(
            explorer_line(false, None, Some(&status)),
            "Git · main · 4 arquivo(s) com alterações"
        );
        assert_eq!(
            explorer_line(true, None, Some(&status)),
            "Git: consultando…"
        );
        assert_eq!(explorer_line(false, None, None), "Git: aguardando consulta");
        assert_eq!(explorer_line(false, Some("X"), None), "Git: X");
        let clean = snapshot(Vec::new());
        assert_eq!(
            explorer_line(false, None, Some(&clean)),
            "Git · main · árvore limpa"
        );
        assert_eq!(
            context_chips(false, None, Some(&status))[1].0,
            "4 alterações"
        );
        assert_eq!(context_chips(false, None, Some(&clean))[1].0, "Limpo");
        assert_eq!(
            context_chips(false, None, None),
            [
                ("Git".to_owned(), "Git local".to_owned()),
                ("Aguardando".to_owned(), "Estado do disco salvo".to_owned()),
            ]
        );
        assert_eq!(
            context_chips(false, Some("E"), None)[1],
            ("Indisponível".to_owned(), "E".to_owned())
        );
        assert_eq!(context_chips(true, None, None)[1].0, "Consultando…");
    }
}
