//! Git's status as it prints it for programs, with the branch and the commit it compared, and
//! the snapshot model.

use std::collections::HashSet;

use geppio_i18n::Msg;

use super::failure::GitFailure;
use super::format::ObjectFormat;
use super::limits::{BADGE, CHANGES, LISTED, NAMES};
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

impl GitChange {
    /// Whether it was decided which actions may run. It is for the rows the panel lists
    /// ([`listed`]), which are the ones that show an action.
    pub fn decided(&self) -> bool {
        self.stage || self.unstage || self.action_reason.is_some()
    }
}

/// A status snapshot of the selected root (`GitStatus`, the root token kept by the caller).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitStatus {
    /// The folder's name (`basename(path)`).
    pub name: String,
    /// The branch's name, or the detached object's 12 hex digits (`detached`).
    pub branch: String,
    pub detached: bool,
    /// As [`Answer::changes`].
    pub changes: Vec<GitChange>,
    /// As [`Answer::more`].
    pub more: bool,
}

/// The ones among `changes` that the panel lists, each with its place: the conflicts, then the
/// first others, up to [`LISTED`] in all, in the order of `changes`.
pub fn listed(changes: &[GitChange]) -> impl Iterator<Item = (usize, &GitChange)> {
    let mut fits = fits(changes);
    let rows = changes.iter().enumerate();
    rows.filter(move |(_, change)| fits(change))
}

/// [`listed`], to decide their actions.
pub fn listed_mut(changes: &mut [GitChange]) -> impl Iterator<Item = &mut GitChange> {
    let mut fits = fits(changes);
    changes.iter_mut().filter(move |change| fits(change))
}

/// Whether the panel lists a change, asked about each of `changes` once and in order.
fn fits(changes: &[GitChange]) -> impl FnMut(&GitChange) -> bool + use<> {
    let conflicts = changes.iter().filter(|change| change.conflict).count();
    let (mut conflicts, mut others) = (LISTED, LISTED.saturating_sub(conflicts));
    move |change: &GitChange| {
        let room = if change.conflict {
            &mut conflicts
        } else {
            &mut others
        };
        let fits = *room > 0;
        *room -= usize::from(fits);
        fits
    }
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
    /// Whether there are more than `changes` has.
    pub more: bool,
}

/// Which rows of a status are kept, and so whether its output may be only the first part of
/// what Git printed.
#[derive(Clone, Copy, Debug)]
pub enum Keep<'a> {
    /// What is shown: the conflicts, then the first others as Git prints them, up to
    /// [`CHANGES`] in all. Git prints the conflicts after the other known files, so every row
    /// is read. `cut`: the output ended at its bound. What it has after its last whole row is
    /// left out, and conflicts can be in the part that is missing. Without a whole row it says
    /// nothing, not that there is no change: a limit.
    First { cut: bool },
    /// What a write to this file decides from, out of a whole output: each row with its name,
    /// as the file's or as the original's.
    Naming(&'a str),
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

/// Whether a snapshot may hold `changes`: no more than [`CHANGES`], which take no more than
/// [`NAMES`] together ([`weight`]).
pub(super) fn fits_a_snapshot(changes: &[GitChange]) -> bool {
    changes.len() <= CHANGES && weight(changes) <= NAMES
}

/// The bytes of the names of `changes`, those of the originals included, each twice, for its row
/// and for its badge, and of the badges of the folders they are in, each folder once; counted no
/// further than past [`NAMES`].
fn weight(changes: &[GitChange]) -> usize {
    let names = changes.iter().map(|change| change.name.as_str());
    let originals = changes.iter().filter_map(|c| c.previous.as_deref());
    let mut badges = HashSet::new();
    let (mut weight, mut before) = (0, "");
    for name in names.chain(originals) {
        // Most names come after one of the same folder.
        for folder in listing::folders(before, name) {
            if badges.insert(folder) {
                weight += folder.len() + BADGE;
            }
        }
        weight += 2 * name.len();
        if weight > NAMES {
            break;
        }
        before = name;
    }
    weight
}

/// NUL records of `status --porcelain=v2 --branch -z` in a repository of `format`: `HEAD`
/// first, then the rows `keep` asks for, in the order `--porcelain=v1` gives them (the
/// conflicts among the other known files). An unsupported name in any row refuses the whole
/// snapshot, and changes that take more than a snapshot may ([`fits_a_snapshot`]) are a limit.
/// `issue` hands out the change tokens.
pub fn parse(
    bytes: &[u8],
    format: ObjectFormat,
    keep: Keep<'_>,
    issue: &mut impl FnMut() -> u64,
) -> Result<Answer, GitFailure> {
    let refuse = GitFailure::unsupported;
    let cut = matches!(keep, Keep::First { cut: true });
    // A cut output can end inside a character: only its whole records are read.
    let whole = match bytes.iter().rposition(|byte| *byte == 0) {
        Some(last) if cut => &bytes[..=last],
        _ => bytes,
    };
    let text = decode(whole)?.strip_suffix('\0').ok_or_else(refuse)?;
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
    let (mut changes, mut others) = (Vec::new(), Vec::new());
    let mut more = cut;
    while let Some(record) = records.next() {
        let (index, working, name) = row(record, format).ok_or_else(refuse)?;
        let renamed = record.starts_with("2 ");
        let previous = records.next_if(|_| renamed);
        if renamed && previous.is_none() {
            if cut {
                break;
            }
            return Err(refuse());
        }
        if !relative_name(name) || previous.is_some_and(|name| !relative_name(name)) {
            return Err(refuse());
        }
        let conflict = record.starts_with("u ");
        let rows = if conflict { &mut changes } else { &mut others };
        let kept = match keep {
            Keep::First { .. } => rows.len() < CHANGES,
            Keep::Naming(file) => name == file || previous == Some(file),
        };
        if !kept {
            more = true;
            continue;
        }
        rows.push(GitChange {
            id: 0,
            name: name.to_owned(),
            previous: previous.map(str::to_owned),
            index,
            working,
            conflict,
            untracked: index == '?',
            stage: false,
            unstage: false,
            action_reason: None,
        });
    }
    let room = CHANGES.saturating_sub(changes.len());
    more |= others.len() > room;
    others.truncate(room);
    changes.append(&mut others);
    changes.sort_by(|a, b| (a.untracked, &a.name).cmp(&(b.untracked, &b.name)));
    if (cut && changes.is_empty()) || !fits_a_snapshot(&changes) {
        return Err(GitFailure::limit());
    }
    for change in &mut changes {
        change.id = issue();
    }
    Ok(Answer {
        oid,
        branch,
        changes,
        more,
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

    /// What an answer is read as when `keep` is asked of it, its tokens from `first` on.
    fn kept(bytes: &[u8], keep: Keep<'_>, first: u64) -> Result<Answer, GitFailure> {
        let mut next = first;
        parse(bytes, ObjectFormat::Sha1, keep, &mut || {
            next += 1;
            next - 1
        })
    }

    /// The rows of a whole answer, their tokens from `first` on.
    pub(crate) fn rows(bytes: &[u8], first: u64) -> Result<Vec<GitChange>, GitFailure> {
        kept(bytes, Keep::First { cut: false }, first).map(|answer| answer.changes)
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
                let keep = Keep::First { cut: false };
                let answer = parse(text.as_bytes(), format, keep, &mut || 0);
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
        // Past the rows that are kept, a name still refuses them all.
        let many: String = (0..CHANGES).map(|i| format!("?? f{i:05}|")).collect();
        assert_eq!(parsed(&format!("{many}?? z/../b|")), refused);
    }

    /// Exactly as many changes as a snapshot holds are all of them; one more is not kept, and
    /// the answer says that there are more.
    #[test]
    fn more_than_ten_thousand_changes_say_so() {
        for columns in ["??", "UU"] {
            let told = |n: usize| {
                let rows: String = (0..n).map(|i| format!("{columns} f{i:05}|")).collect();
                kept(&answer(&rows), Keep::First { cut: false }, 1).unwrap()
            };
            for (n, more) in [(1, false), (10_000, false), (10_001, true)] {
                let told = told(n);
                let found = (told.changes.len(), told.more);
                assert_eq!(found, (n.min(10_000), more), "{columns} {n}");
            }
            let last = told(10_001).changes.pop().unwrap();
            assert_eq!(last.name, "f09999", "the first ones stay");
        }
    }

    /// Git prints a conflict after every other known file, however many there are: it takes
    /// the place of the last of them, in the snapshot and in the list.
    #[test]
    fn a_late_conflict_is_listed() {
        let many: String = (0..10_000).map(|i| format!(" M f{i:05}|")).collect();
        let told = kept(
            &answer(&format!("{many}UU z.txt|")),
            Keep::First { cut: false },
            1,
        );
        let told = told.unwrap();
        assert!(told.more);
        assert_eq!(told.changes.len(), 10_000);
        assert_eq!(told.changes[9_998].name, "f09998");
        assert_eq!(told.changes[9_999].name, "z.txt", "in its place by name");
        let names = |changes: &[GitChange]| -> Vec<String> {
            listed(changes).map(|(_, c)| c.name.clone()).collect()
        };
        let shown = names(&told.changes);
        assert_eq!(shown.len(), 512);
        assert_eq!(shown[510..], ["f00510", "z.txt"]);
        // More conflicts than the list holds leave no room for another change.
        let many: String = (0..513).map(|i| format!("UU f{i:03}|")).collect();
        let mut changes = parsed(&format!("{many} M a.txt|")).unwrap();
        let shown = names(&changes);
        assert_eq!(shown.len(), 512);
        assert_eq!([&*shown[0], &*shown[511]], ["f000", "f511"]);
        // Their actions are decided for the same ones.
        let decided = listed_mut(&mut changes).map(|c| c.name.clone());
        assert_eq!(decided.collect::<Vec<_>>(), shown);
    }

    /// What the change of the file `name` takes in a snapshot, in folders that hold nothing else:
    /// its name twice and, for each folder, the folder's name and a badge.
    pub(crate) fn alone(name: &str) -> usize {
        let folders = name.match_indices('/').map(|(at, _)| at + BADGE);
        2 * name.len() + folders.sum::<usize>()
    }

    /// The badges have each folder of the changes by its whole name, so many are a limit, by
    /// their names or by their number, those of a rename's original too.
    #[test]
    fn the_folders_of_a_snapshot_have_a_bound() {
        let told = |row: &dyn Fn(usize) -> String, n: usize| {
            let rows: String = (0..n).map(row).collect();
            parsed(&rows).map(|changes| changes.len())
        };
        let long = format!("{}/", "x".repeat(60)).repeat(30);
        for folders in [long, "a/".repeat(30)] {
            let name = |n: usize| format!("{n:04}/{folders}f");
            let apart = |n: usize| format!(" M {}|", name(n));
            let most = NAMES / alone(&name(0));
            assert!(most < CHANGES, "{most}");
            assert_eq!(told(&apart, most), Ok(most));
            assert_eq!(told(&apart, most + 1), Err(GitFailure::limit()));
            let moved = |n: usize| format!("R  f{n:04}|{}|", name(n));
            let most = NAMES / (alone(&name(0)) + 2 * "f0000".len());
            assert_eq!(told(&moved, most), Ok(most));
            assert_eq!(told(&moved, most + 1), Err(GitFailure::limit()));
        }
    }

    /// A folder counts once, however many changes are in it and wherever their rows are: the
    /// known files, the new ones, and the originals of the renames.
    #[test]
    fn a_folder_of_many_changes_counts_once() {
        let deep = format!("{}/", "x".repeat(60)).repeat(30);
        // A known file and a new one in each of as many folders as the bound takes.
        let name = |n: usize| format!("{n:04}/{deep}f");
        let both = |n: usize| format!(" M {0}|?? {0}g|", name(n));
        let most = NAMES / (alone(&name(0)) + 2 * (name(0).len() + 1));
        let told = |n: usize| {
            let rows: String = (0..n).map(both).collect();
            parsed(&rows).map(|changes| changes.len())
        };
        assert_eq!(told(most), Ok(2 * most));
        assert_eq!(told(most + 1), Err(GitFailure::limit()));
        // As many files as a snapshot holds, moved with the deep folder they are in.
        let folder = "pasta/".repeat(20);
        let moved = |n: usize| format!("R  novo/{folder}f{n:04}|velho/{folder}f{n:04}|");
        let rows: String = (0..CHANGES).map(moved).collect();
        assert_eq!(parsed(&rows).map(|changes| changes.len()), Ok(CHANGES));
    }

    /// Wherever the bound falls, the rows that came whole are read and the answer says that
    /// there are more; a rename whose original did not come is not one of them. Where none
    /// came whole it is a limit: no change would read as a project without one. The same bytes
    /// as a whole output are refused.
    #[test]
    fn an_answer_cut_at_the_bound_ends_at_a_whole_record() {
        let bytes = answer(" M caf\u{e9}.txt|R  new.txt|old.txt|?? z.txt|");
        let ends: Vec<usize> = (0..bytes.len()).filter(|at| bytes[*at] == 0).collect();
        // The two lines of `HEAD`, the first row, the rename in two and the new file.
        let [_, head, first, renamed, rename, last] = ends[..] else {
            panic!("six records: {ends:?}");
        };
        for at in 0..=bytes.len() {
            let expected = match at {
                _ if at <= head => Err(GitFailure::unsupported()),
                _ if at <= first => Err(GitFailure::limit()),
                _ if at <= rename => Ok((1, true)),
                _ if at <= last => Ok((2, true)),
                _ => Ok((3, true)),
            };
            let told = kept(&bytes[..at], Keep::First { cut: true }, 1);
            let told = told.map(|told| (told.changes.len(), told.more));
            assert_eq!(told, expected, "cut at {at}");
        }
        let whole = |bytes: &[u8]| kept(bytes, Keep::First { cut: false }, 1);
        for part in [&bytes[..first], &bytes[..=renamed]] {
            assert_eq!(whole(part), Err(GitFailure::unsupported()));
        }
        assert!(!whole(&bytes).unwrap().more);
    }

    /// What a write decides from has every row that names its file, however many come before
    /// it, and no other.
    #[test]
    fn a_write_reads_every_row_of_its_file() {
        let many: String = (0..10_001).map(|i| format!("M  f{i:05}|")).collect();
        let bytes = answer(&format!("{many}R  new.txt|z.txt|UU conflict.txt|?? z.txt|"));
        let naming = |file: &str| {
            let told = kept(&bytes, Keep::Naming(file), 1).unwrap();
            let row = |c: &GitChange| format!("{}{} {}", c.index, c.working, c.name);
            told.changes.iter().map(row).collect::<Vec<_>>()
        };
        assert_eq!(naming("z.txt"), ["R  new.txt", "?? z.txt"]);
        assert_eq!(naming("f10000"), ["M  f10000"]);
        assert_eq!(naming("conflict.txt"), ["UU conflict.txt"]);
        assert_eq!(naming("other.txt"), Vec::<String>::new());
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
