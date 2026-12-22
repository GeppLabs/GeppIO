//! Git's status as it prints it for programs, with the branch and the commit it compared, and
//! the snapshot model.

use geppio_i18n::Msg;

use super::failure::{GitError, GitFailure};
use super::format::ObjectFormat;
use super::limits::ENTRIES;
use super::listing;
use geppio_fs::name as names;

/// One changed path of a status snapshot (`GitChange`). `id` is an opaque token, unique
/// within the store that issued it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitChange {
    pub id: u64,
    pub name: String,
    /// A rename's or copy's original name.
    pub previous: Option<String>,
    /// The index column (`X`), a space where the index holds what the commit does.
    pub index: char,
    /// The working-tree column (`Y`), a space where the file is as the index holds it.
    pub working: char,
    pub conflict: bool,
    pub untracked: bool,
    /// Whether staging may run (`change.stage`).
    pub stage: bool,
    /// Whether unstaging may run (`change.unstage`).
    pub unstage: bool,
    /// Why neither action may run.
    pub action_reason: Option<Msg>,
}

/// A status snapshot of the selected root (`GitStatus`, the root token kept by the caller).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatus {
    /// The folder's name (`basename(path)`).
    pub name: String,
    /// The branch's name, or the detached object's 12 hex digits (`detached`).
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
    pub basis: Msg,
}

/// The basis line of a working comparison.
pub const WORKING_BASIS: Msg = Msg::GitWorkingBasis;
/// The basis line of a historical comparison.
pub const HISTORY_BASIS: Msg = Msg::GitHistoryBasis;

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

/// At most 2048 UTF-16 units and 32 components, each a shown name
/// (`geppio_fs::name::shown`) other than `.git`.
pub fn relative_name(name: &str) -> bool {
    names::units(name) <= 2048
        && name.split('/').count() <= 32
        && name
            .split('/')
            .all(|part| names::shown(part).is_ok() && !names::is_git(part))
}

/// What one `status --porcelain=v2 --branch -z` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The object `HEAD` led to; `None`: Git took it for a branch without a commit.
    pub oid: Option<String>,
    /// The branch's reference; `None` where the answer does not tell it for certain.
    pub branch: Option<String>,
    /// The changed files, the known ones first, each kind by the bytes of its names.
    pub changes: Vec<GitChange>,
}

/// The branch of a `# branch.head` line. Git writes `(detached)`, `(unknown)` and other words
/// in parentheses where there is none, and a branch may have such a name too. A name that
/// starts like a whole reference is not told for certain either.
fn branch(name: &str) -> Option<String> {
    let named = Some(name).filter(|name| !name.starts_with('(') && !name.starts_with("refs/"))?;
    listing::branch(format!("refs/heads/{named}\n").as_bytes()).ok()
}

/// The columns and the name of one row, without its other fields, which are only checked: `1`
/// a changed file, `2` one with its original's name in the next record, `u` one in conflict,
/// `?` a new one.
fn row(record: &str, format: ObjectFormat) -> Option<(char, char, &str)> {
    let (kind, rest) = record.split_once(' ')?;
    let (modes, names, last) = match kind {
        "?" => return Some(('?', '?', rest)),
        "1" => (3, 2, 7),
        "2" => (3, 2, 8),
        "u" => (4, 3, 9),
        _ => return None,
    };
    let fields: Vec<&str> = rest.splitn(last + 1, ' ').collect();
    let [columns, submodule, ..] = fields[..] else {
        return None;
    };
    let &[index, working] = columns.as_bytes() else {
        return None;
    };
    let one_of = |allowed: &[u8]| allowed.contains(&index) && allowed.contains(&working);
    let compared = [index, working].iter().any(|c| matches!(c, b'R' | b'C'));
    let columns_fit = match kind {
        "1" => one_of(b".MTAD") && columns != "..",
        "2" => one_of(b".MTADRC") && compared,
        _ => matches!(columns, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU"),
    };
    let submodule_fits = match submodule.as_bytes() {
        b"N..." => true,
        [b'S', commit, changed, new] => {
            matches!(commit, b'.' | b'C')
                && matches!(changed, b'.' | b'M')
                && matches!(new, b'.' | b'U')
        }
        _ => false,
    };
    let mode = |field: &&str| field.len() == 6 && field.bytes().all(|b| matches!(b, b'0'..=b'7'));
    let score = |field: &str| {
        let digits = field.strip_prefix(['R', 'C']);
        digits.is_some_and(|d| d.len() <= 3 && d.parse::<u8>().is_ok_and(|score| score <= 100))
    };
    let fits = fields.len() == last + 1
        && columns_fit
        && submodule_fits
        && fields[2..2 + modes].iter().all(mode)
        && fields[2 + modes..2 + modes + names]
            .iter()
            .all(|name| format.hex_name(name))
        && (kind != "2" || score(fields[last - 1]));
    let column = |c: u8| if c == b'.' { ' ' } else { char::from(c) };
    fits.then(|| (column(index), column(working), fields[last]))
}

/// NUL records of `status --porcelain=v2 --branch -z` in a repository of `format`: `HEAD`
/// first, then the rows, in the order `--porcelain=v1` gives them (the conflicts among the
/// other known files). Unsupported names refuse the whole snapshot; more than [`ENTRIES`]
/// changes is the limit. `issue` hands out the change tokens.
pub fn parse(
    bytes: &[u8],
    format: ObjectFormat,
    issue: &mut impl FnMut() -> u64,
) -> Result<Answer, GitFailure> {
    let refuse = GitFailure::unsupported;
    let text = decode(bytes)?.strip_suffix('\0').ok_or_else(refuse)?;
    let mut records = text.split('\0').peekable();
    let mut told = |line: &str| records.next().and_then(|record| record.strip_prefix(line));
    let oid = match told("# branch.oid ").ok_or_else(refuse)? {
        "(initial)" => None,
        name if format.oid(name) => Some(name.to_owned()),
        _ => return Err(refuse()),
    };
    let branch = branch(told("# branch.head ").ok_or_else(refuse)?);
    // Git may add lines about the branch, and asks that the ones nobody knows are passed over.
    while records.next_if(|record| record.starts_with("# ")).is_some() {}
    let mut changes = Vec::new();
    while let Some(record) = records.next() {
        let (index, working, name) = row(record, format).ok_or_else(refuse)?;
        let previous = match record.starts_with("2 ") {
            true => Some(records.next().ok_or_else(refuse)?),
            false => None,
        };
        if !relative_name(name) || previous.is_some_and(|name| !relative_name(name)) {
            return Err(refuse());
        }
        changes.push(GitChange {
            id: 0,
            name: name.to_owned(),
            previous: previous.map(str::to_owned),
            index,
            working,
            conflict: record.starts_with("u "),
            untracked: index == '?',
            stage: false,
            unstage: false,
            action_reason: None,
        });
        if changes.len() > ENTRIES {
            return Err(GitFailure::new(GitError::Limit));
        }
    }
    changes.sort_by(|a, b| (a.untracked, &a.name).cmp(&(b.untracked, &b.name)));
    for change in &mut changes {
        change.id = issue();
    }
    Ok(Answer {
        oid,
        branch,
        changes,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The answer of a status on the branch `main` in a SHA-1 repository, from its rows in the
    /// short form: `XY name`, each ended by a `|`, a rename's original name in the next one.
    pub(crate) fn answer(rows: &str) -> Vec<u8> {
        let name = "a1".repeat(20);
        let mut answer = format!("# branch.oid {name}\0# branch.head main\0");
        let mut rows = rows.split_terminator('|');
        while let Some(row) = rows.next() {
            let (columns, path) = (row[..2].replace(' ', "."), &row[3..]);
            let conflict = matches!(&*columns, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU");
            let (one, two) = ("100644 ", format!("{name} "));
            let record = if columns == "??" {
                format!("? {path}")
            } else if conflict {
                format!("u {columns} N... {}{}{path}", one.repeat(4), two.repeat(3))
            } else if columns.contains(['R', 'C']) {
                let previous = rows.next().expect("the original name");
                let fields = one.repeat(3) + &two.repeat(2);
                format!("2 {columns} N... {fields}R100 {path}\0{previous}")
            } else {
                format!("1 {columns} N... {}{}{path}", one.repeat(3), two.repeat(2))
            };
            answer.push_str(&record);
            answer.push('\0');
        }
        answer.into_bytes()
    }

    /// The rows of an answer, their tokens from `first` on.
    pub(crate) fn rows(bytes: &[u8], first: u64) -> Result<Vec<GitChange>, GitFailure> {
        let mut next = first;
        let parsed = parse(bytes, ObjectFormat::Sha1, &mut || {
            next += 1;
            next - 1
        });
        parsed.map(|answer| answer.changes)
    }

    fn parsed(short: &str) -> Result<Vec<GitChange>, GitFailure> {
        rows(&answer(short), 1)
    }

    /// Each kind of row keeps its columns and names; the known files come by name, whatever
    /// place Git gave them, and the new ones after them.
    #[test]
    fn rows_keep_their_columns_renames_and_unicode() {
        let changes = parsed(
            "M  LEIA-ME.md| M src/main.ts|R  novo nome.md|velho.md|UU conflito.txt|AA ambos.txt| D caf\u{e9} \u{1f600}.ts|?? b.txt|?? a b.txt|",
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
                ("ambos.txt", 'A', 'A', None, true, false),
                ("caf\u{e9} \u{1f600}.ts", ' ', 'D', None, false, false),
                ("conflito.txt", 'U', 'U', None, true, false),
                ("novo nome.md", 'R', ' ', Some("velho.md"), false, false),
                ("src/main.ts", ' ', 'M', None, false, false),
                ("a b.txt", '?', '?', None, false, true),
                ("b.txt", '?', '?', None, false, true),
            ]
        );
        assert_eq!(
            changes.iter().map(|c| c.id).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(parsed("").unwrap(), []);
    }

    /// `HEAD` as the answer tells it, in both formats. What stands in parentheses may be Git's
    /// word for no branch or a branch's own name, so it is never taken for either, nor is a
    /// whole reference or a name no branch has.
    #[test]
    fn the_branch_and_the_commit_come_first() {
        for format in ObjectFormat::ALL {
            let name = "a1".repeat(format.bytes());
            let told = |oid: &str, head: &str, more: &str| {
                let text = format!("# branch.oid {oid}\0# branch.head {head}\0{more}");
                let answer = parse(text.as_bytes(), format, &mut || 0);
                answer.map(|a| (a.oid, a.branch, a.changes.len()))
            };
            let main = Some("refs/heads/feature/x".to_owned());
            assert_eq!(
                told(&name, "feature/x", ""),
                Ok((Some(name.clone()), main.clone(), 0))
            );
            assert_eq!(told("(initial)", "feature/x", ""), Ok((None, main, 0)));
            // Lines nobody knows are passed over before the rows, and are no rows after them.
            let known = told(&name, "x", "# branch.ab +1 -2\0# stash 3\0? a.txt\0");
            assert_eq!(known.map(|(.., rows)| rows), Ok(1));
            let refused = Err(GitFailure::unsupported());
            assert_eq!(told(&name, "x", "? a.txt\0# stash 3\0"), refused);
            let uncertain = ["(detached)", "(unknown)", "(NULL)", "(", "refs/tags/v1"];
            for head in uncertain.into_iter().chain(["a..b", "", "x y"]) {
                let told = told(&name, head, "");
                assert_eq!(told.map(|(_, branch, _)| branch), Ok(None), "{head}");
            }
            // An object name of the other length, of zeros, or none.
            for oid in [&name[2..], &"0".repeat(name.len()), "", "initial"] {
                assert_eq!(told(oid, "main", ""), refused, "{oid}");
            }
        }
        let commit = "a1".repeat(20);
        for text in [
            String::new(),
            format!("# branch.oid {commit}\0"),
            format!("# branch.oid {commit}\0? a.txt\0"),
            format!("# branch.head main\0# branch.oid {commit}\0"),
            // The last record without its end.
            format!("# branch.oid {commit}\0# branch.head main"),
        ] {
            assert_eq!(rows(text.as_bytes(), 1), Err(GitFailure::unsupported()));
        }
    }

    #[test]
    fn unsupported_rows_and_names_refuse_the_snapshot() {
        let refused = Err(GitFailure::unsupported());
        for bad in [
            "M  .git/config|",  // .git component
            "M  a/../b|",       // dot-dot component
            "M  nul.txt|",      // device name
            "M  a\\b|",         // backslash
            "M  trailing.|",    // trailing dot
            "?? a//b|",         // empty component
            "R  a.txt|a/../b|", // an unsupported original
            "R  a.txt||",       // an empty one
        ] {
            assert_eq!(parsed(bad), refused, "{bad:?}");
        }
        // One field at a time of rows that are right.
        let name = "a1".repeat(20);
        let two = format!("{name} {name}");
        let three = format!("{name} {two}");
        let row = |text: &str| {
            let text = format!("# branch.oid {name}\0# branch.head main\0{text}\0");
            rows(text.as_bytes(), 1).map(|rows| rows.len())
        };
        let modes = "100644 100644 100644";
        for good in [
            format!("1 .M N... {modes} {two} a b.txt"),
            format!("1 .M SCMU {modes} {two} a.txt"),
            format!("1 A. S... {modes} {two} a.txt"),
            format!("2 R. N... {modes} {two} R100 b.txt\0a.txt"),
            format!("2 .C N... {modes} {two} C75 b.txt\0a.txt"),
            format!("u UU N... {modes} 100644 {three} a.txt"),
            "? a b.txt".to_owned(),
        ] {
            assert_eq!(row(&good), Ok(1), "{good}");
        }
        for bad in [
            format!("1 .X N... {modes} {two} a.txt"), // unknown column
            format!("1 .. N... {modes} {two} a.txt"), // nothing changed
            format!("1 M N... {modes} {two} a.txt"),  // one column
            format!("1 R. N... {modes} {two} a.txt"), // a rename without its original
            format!("1 UU N... {modes} {two} a.txt"), // a conflict without its contents
            format!("1 .M N.. {modes} {two} a.txt"),  // the submodule's field
            format!("1 .M X... {modes} {two} a.txt"),
            format!("1 .M SMMU {modes} {two} a.txt"),
            format!("1 .M N... 100644 100644 {two} a.txt"), // a mode less
            format!("1 .M N... 100644 100644 10064 {two} a.txt"),
            format!("1 .M N... 100644 100644 100648 {two} a.txt"),
            format!("1 .M N... {modes} {name} {} a.txt", &name[2..]), // a shorter name
            format!("1 .M N... {modes} {two}"),                       // no file
            format!("1 .M N... {modes} {two} "),
            format!("2 M. N... {modes} {two} R100 b.txt\0a.txt"), // a rename in no column
            format!("2 RX N... {modes} {two} R100 b.txt\0a.txt"),
            format!("2 R. N... {modes} {two} R101 b.txt\0a.txt"),
            format!("2 R. N... {modes} {two} 100 b.txt\0a.txt"),
            format!("2 R. N... {modes} {two} R b.txt\0a.txt"),
            format!("2 R. N... {modes} {two} R100 b.txt"), // its original left out
            format!("u .M N... {modes} 100644 {three} a.txt"), // no conflict
            format!("u UU N... {modes} {three} a.txt"),    // a mode less
            "! a.txt".to_owned(),                          // ignored files are never asked for
            "3 a.txt".to_owned(),
            "?a.txt".to_owned(),
            String::new(),
        ] {
            assert_eq!(row(&bad), Err(GitFailure::unsupported()), "{bad:?}");
        }
        let mut bytes = answer("?? a.txt|");
        let last = bytes.len() - 2;
        bytes[last] = 0xff;
        assert_eq!(rows(&bytes, 1), refused, "not UTF-8");
        let deep = ["a"; 33].join("/");
        assert!(!relative_name(&deep));
        assert!(relative_name(&["a"; 32].join("/")));
        let many: String = (0..513).map(|i| format!("?? f{i}|")).collect();
        assert_eq!(parsed(&many), Err(GitFailure::new(GitError::Limit)));
        let enough: String = (0..512).map(|i| format!("?? f{i}|")).collect();
        assert_eq!(parsed(&enough).unwrap().len(), 512);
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
