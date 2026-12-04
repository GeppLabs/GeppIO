//! Porcelain status and the snapshot model.

use super::failure::{GitError, GitFailure};
use super::limits::ENTRIES;
use crate::explorer::names::{safe_name, utf16_len};

/// One changed path of a status snapshot (`GitChange`). `id` is an opaque token, unique
/// within the store that issued it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitChange {
    pub id: u64,
    pub name: String,
    /// A rename's or copy's original name.
    pub previous: Option<String>,
    /// The porcelain index column (`X`).
    pub index: char,
    /// The porcelain working-tree column (`Y`).
    pub working: char,
    pub conflict: bool,
    pub untracked: bool,
    /// Whether "Preparar" may run (`change.stage`).
    pub stage: bool,
    /// Whether "Despreparar" may run (`change.unstage`).
    pub unstage: bool,
    /// Why neither action may run.
    pub action_reason: Option<&'static str>,
}

/// A status snapshot of the selected root (`GitStatus`, the root token kept by the caller).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatus {
    /// The folder's name (`basename(path)`).
    pub name: String,
    /// The branch, or `HEAD destacado · <12 hex>`.
    pub branch: String,
    pub detached: bool,
    pub changes: Vec<GitChange>,
}

/// A comparison for the read-only dialog (`GitComparison`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitComparison {
    pub name: String,
    pub original: String,
    pub modified: String,
    pub basis: &'static str,
}

/// The basis line of a working comparison.
pub const WORKING_BASIS: &str =
    "HEAD → arquivo salvo no disco; não representa o índice nem alterações não salvas do Editor.";
/// The basis line of a historical comparison.
pub const HISTORY_BASIS: &str =
    "Histórico Git · primeiro pai (vazio no commit inicial) → commit selecionado.";

/// Strict UTF-8 (a BOM stays a character), else unsupported.
pub fn decode(bytes: &[u8]) -> Result<&str, GitFailure> {
    std::str::from_utf8(bytes).map_err(|_| GitFailure::unsupported())
}

/// `text`: [`decode`] without control characters other than tab, LF and CR.
pub fn text(bytes: &[u8]) -> Result<String, GitFailure> {
    let value = decode(bytes)?;
    if value
        .chars()
        .any(|c| ((c as u32) < 32 && !matches!(c, '\t' | '\n' | '\r')) || c as u32 == 127)
    {
        return Err(GitFailure::unsupported());
    }
    Ok(value.to_owned())
}

/// At most 2048 UTF-16 units and 32 components, each a safe Explorer
/// name other than `.git`.
pub fn relative_name(name: &str) -> bool {
    utf16_len(name) <= 2048
        && name.split('/').count() <= 32
        && name
            .split('/')
            .all(|part| safe_name(part) && part.to_lowercase() != ".git")
}

/// NUL records of `status --porcelain=v1 -z`, keeping the rename order.
/// Unsupported names refuse the whole snapshot; more than [`ENTRIES`] changes is the limit.
/// `issue` hands out the change tokens.
pub fn parse(bytes: &[u8], issue: &mut impl FnMut() -> u64) -> Result<Vec<GitChange>, GitFailure> {
    let text = decode(bytes)?;
    let mut records: Vec<&str> = text.split('\0').collect();
    if records.pop() != Some("") {
        return Err(GitFailure::unsupported());
    }
    let mut changes = Vec::new();
    let mut i = 0;
    while i < records.len() {
        let row = records[i];
        let bytes = row.as_bytes();
        let column = |b: u8| b" MADRCUT?!".contains(&b);
        if bytes.len() < 3 || !column(bytes[0]) || !column(bytes[1]) || bytes[2] != b' ' {
            return Err(GitFailure::unsupported());
        }
        let (index, working) = (bytes[0] as char, bytes[1] as char);
        let name = &row[3..];
        if !relative_name(name) {
            return Err(GitFailure::unsupported());
        }
        let renamed = matches!(index, 'R' | 'C') || matches!(working, 'R' | 'C');
        let previous = if renamed {
            i += 1;
            match records.get(i) {
                Some(previous) if relative_name(previous) && !previous.is_empty() => {
                    Some((*previous).to_owned())
                }
                _ => return Err(GitFailure::unsupported()),
            }
        } else {
            None
        };
        let pair = [index, working];
        changes.push(GitChange {
            id: issue(),
            name: name.to_owned(),
            previous,
            index,
            working,
            conflict: index == 'U' || working == 'U' || pair == ['A', 'A'] || pair == ['D', 'D'],
            untracked: pair == ['?', '?'],
            stage: false,
            unstage: false,
            action_reason: None,
        });
        if changes.len() > ENTRIES {
            return Err(GitFailure::new(GitError::Limit));
        }
        i += 1;
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(bytes: &[u8]) -> Result<Vec<GitChange>, GitFailure> {
        let mut next = 0;
        parse(bytes, &mut || {
            next += 1;
            next
        })
    }

    #[test]
    fn porcelain_records_keep_columns_renames_and_unicode() {
        let changes = parsed(
            "M  LEIA-ME.md\0 M src/main.ts\0?? docs/notas.txt\0R  novo nome.md\0velho.md\0UU conflito.txt\0AA ambos.txt\0 D café 😀.ts\0"
                .as_bytes(),
        )
        .unwrap();
        let summary: Vec<_> = changes
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    c.index,
                    c.working,
                    c.previous.as_deref(),
                    c.conflict,
                    c.untracked,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("LEIA-ME.md", 'M', ' ', None, false, false),
                ("src/main.ts", ' ', 'M', None, false, false),
                ("docs/notas.txt", '?', '?', None, false, true),
                ("novo nome.md", 'R', ' ', Some("velho.md"), false, false),
                ("conflito.txt", 'U', 'U', None, true, false),
                ("ambos.txt", 'A', 'A', None, true, false),
                ("café 😀.ts", ' ', 'D', None, false, false),
            ]
        );
        assert_eq!(
            changes.iter().map(|c| c.id).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 7]
        );
        assert_eq!(parsed(b"").unwrap(), []);
    }

    #[test]
    fn unsupported_names_and_framing_refuse_the_snapshot() {
        for bad in [
            &b"M  a.txt"[..],    // no trailing NUL
            b"XY a.txt\0",       // unknown column
            b"M a.txt\0",        // missing separator
            b"M  .git/config\0", // .git component
            b"M  a/../b\0",      // dot-dot component
            b"M  nul.txt\0",     // device name
            b"M  a\\b\0",        // backslash
            b"R  novo\0",        // rename without its source
            b"M  \xff\0",        // not UTF-8
            b"M  trailing.\0",   // trailing dot
        ] {
            assert_eq!(
                parsed(bad).map(|_| ()),
                Err(GitFailure::unsupported()),
                "{bad:?}"
            );
        }
        let deep = ["a"; 33].join("/");
        assert!(!relative_name(&deep));
        assert!(relative_name(&["a"; 32].join("/")));
        let many: String = (0..513).map(|i| format!("?? f{i}\0")).collect();
        assert_eq!(
            parsed(many.as_bytes()).map(|_| ()),
            Err(GitFailure::new(GitError::Limit))
        );
        let enough: String = (0..512).map(|i| format!("?? f{i}\0")).collect();
        assert_eq!(parsed(enough.as_bytes()).unwrap().len(), 512);
    }

    #[test]
    fn text_refuses_controls_but_keeps_line_breaks() {
        assert_eq!(text(b"a\tb\r\nc").unwrap(), "a\tb\r\nc");
        assert!(text(b"a\x00b").is_err());
        assert!(text(b"a\x7fb").is_err());
        assert!(text(b"\xc3").is_err());
        assert_eq!(text("\u{feff}x".as_bytes()).unwrap(), "\u{feff}x");
    }
}
