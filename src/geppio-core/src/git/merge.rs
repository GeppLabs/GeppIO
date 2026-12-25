//! The answer of a status asked about some files alone, put in the place of what the last whole
//! status said of them, and when it cannot be: Git finds a rename, or a file added without its
//! content, by comparing several files, and an answer about one of them does not see it. And the
//! tokens of the rows that a whole status says again.

use std::collections::HashMap;

use super::status::{GitChange, fits_a_snapshot};

/// Whether an answer about `paths` alone can take the place of their rows in `held`: none of
/// them is part of a rename, a copy or a conflict there, and no row at all has a working column
/// that Git fills by comparing files (`A`, `R` or `C`).
pub fn settled(held: &[GitChange], paths: &[String]) -> bool {
    !held.iter().any(|change| {
        let asked = |name: &String| paths.contains(name);
        compared(change)
            || ((change.previous.is_some() || change.conflict)
                && (asked(&change.name) || change.previous.as_ref().is_some_and(asked)))
    })
}

/// Whether the working column is one that a change to another file can change.
fn compared(change: &GitChange) -> bool {
    matches!(change.working, 'A' | 'R' | 'C')
}

/// The index column of the known file `path`, blank where the rows do not have it.
fn index_column(rows: &[GitChange], path: &str) -> char {
    rows.iter()
        .find(|change| !change.untracked && change.name == path)
        .map_or(' ', |change| change.index)
}

/// `held` with what `fresh` says of `paths`, the whole answer of a status asked about them
/// alone; in Git's order, the known files before the new ones, each by the bytes of its name. A
/// file has two rows when it left the index and is still on disk. A row that says what its
/// last one said keeps its token, so the same answer gives equal rows, but for the actions,
/// which a fresh row does not have yet. The other rows are kept as they are.
///
/// None where the rows cannot be put together: [`settled`] refuses the held ones, a fresh one
/// is of another file or compares several, an index column is not the one held (neither the
/// index nor the commit changed, so nothing explains it), or there would be more than a
/// snapshot holds ([`fits_a_snapshot`]).
pub fn merge(
    held: &[GitChange],
    paths: &[String],
    fresh: Vec<GitChange>,
) -> Option<Vec<GitChange>> {
    let asked = |change: &GitChange| paths.contains(&change.name);
    let alone = |change: &GitChange| {
        asked(change) && change.previous.is_none() && !change.conflict && !compared(change)
    };
    let index_moved = |path: &String| index_column(held, path) != index_column(&fresh, path);
    if !settled(held, paths) || !fresh.iter().all(alone) || paths.iter().any(index_moved) {
        return None;
    }
    let fresh = fresh.into_iter().map(|mut change| {
        let kept = held.iter().find(|kept| {
            kept.name == change.name && (kept.index, kept.working) == (change.index, change.working)
        });
        change.id = kept.map_or(change.id, |kept| kept.id);
        change
    });
    let others = held.iter().filter(|change| !asked(change)).cloned();
    let mut merged: Vec<GitChange> = others.chain(fresh).collect();
    merged.sort_by(|a, b| (a.untracked, &a.name).cmp(&(b.untracked, &b.name)));
    fits_a_snapshot(&merged).then_some(merged)
}

/// Each of the `fresh` rows of a whole answer that says of its file what one of the `held` ones
/// said takes that one's token: who stands on a row stays on it.
pub fn keep_tokens(held: &[GitChange], fresh: &mut [GitChange]) {
    fn said(change: &GitChange) -> (&str, Option<&str>, char, char) {
        let previous = change.previous.as_deref();
        (&change.name, previous, change.index, change.working)
    }
    let held = held.iter().map(|change| (said(change), change.id));
    let tokens: HashMap<_, _> = held.collect();
    for change in fresh {
        if let Some(token) = tokens.get(&said(change)).copied() {
            change.id = token;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::limits::{CHANGES, NAMES};
    use crate::git::status;
    use crate::git::status::tests::alone;

    /// The rows of an answer in the short form of [`status::tests::answer`], their tokens from
    /// `first` on.
    fn rows(answer: &str, first: u64) -> Vec<GitChange> {
        status::tests::rows(&status::tests::answer(answer), first).expect("an answer")
    }

    fn owned(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    /// The merged rows as (token, row).
    fn merged(held: &str, paths: &[&str], fresh: &str) -> Option<Vec<(u64, String)>> {
        let merged = merge(&rows(held, 1), &owned(paths), rows(fresh, 50))?;
        let row = |c: &GitChange| (c.id, format!("{}{} {}", c.index, c.working, c.name));
        Some(merged.iter().map(row).collect())
    }

    fn expected(rows: &[(u64, &str)]) -> Option<Vec<(u64, String)>> {
        Some(rows.iter().map(|(id, row)| (*id, (*row).into())).collect())
    }

    /// The files asked about, the answer, and the rows then.
    type Case<'a> = (&'a [&'a str], &'a str, &'a [(u64, &'a str)]);

    /// Rows come, change and go in Git's order, and every other row stays as it was; the row
    /// that says the same keeps its token, and the one that changed takes a new one.
    #[test]
    fn the_merge_keeps_git_s_order_and_the_other_rows_tokens() {
        let held = " M b.txt| M src/a.rs|?? new.txt|?? z.txt|";
        let cases: [Case<'_>; 3] = [
            (
                &["a.txt"],
                " M a.txt|",
                &[
                    (50, " M a.txt"),
                    (1, " M b.txt"),
                    (2, " M src/a.rs"),
                    (3, "?? new.txt"),
                    (4, "?? z.txt"),
                ],
            ),
            (
                &["b.txt", "o.txt"],
                " D b.txt|?? o.txt|",
                &[
                    (50, " D b.txt"),
                    (2, " M src/a.rs"),
                    (3, "?? new.txt"),
                    (51, "?? o.txt"),
                    (4, "?? z.txt"),
                ],
            ),
            (
                &["b.txt", "new.txt", "src/a.rs"],
                " M src/a.rs|",
                &[(2, " M src/a.rs"), (4, "?? z.txt")],
            ),
        ];
        for (paths, fresh, now) in cases {
            assert_eq!(merged(held, paths, fresh), expected(now), "{paths:?}");
        }
        // Capitals come before small letters, and a file that left the index can have two rows.
        assert_eq!(
            merged(
                "D  a.txt|?? a.txt|",
                &["a.txt", "Z.txt"],
                "D  a.txt| M Z.txt|"
            ),
            expected(&[(50, " M Z.txt"), (1, "D  a.txt")])
        );
    }

    /// A row of a whole answer keeps its token while it says the same of the same file, wherever
    /// it is among the others; no token is given twice.
    #[test]
    fn a_whole_answer_keeps_the_tokens_of_the_rows_it_says_again() {
        let held = rows(" M b.txt|R  new.txt|old.txt|D  c.txt|?? c.txt|", 1);
        let mut fresh = rows(
            " M a.txt| M b.txt|R  new.txt|other.txt|D  c.txt|?? c.txt|?? d.txt|",
            50,
        );
        keep_tokens(&held, &mut fresh);
        let tokens: Vec<_> = fresh.iter().map(|c| (c.id, c.name.as_str())).collect();
        // The rows take their numbers in Git's order.
        let expected = [
            (50, "a.txt"),
            (1, "b.txt"),
            (2, "c.txt"),
            // Renamed from another file by now.
            (53, "new.txt"),
            (4, "c.txt"),
            (55, "d.txt"),
        ];
        assert_eq!(tokens, expected);
        let mut other = rows("MM b.txt|", 60);
        keep_tokens(&held, &mut other);
        assert_eq!(other[0].id, 60, "it says something else");
        let mut again = rows(" M b.txt|R  new.txt|old.txt|D  c.txt|?? c.txt|", 70);
        keep_tokens(&held, &mut again);
        assert_eq!(again, held);
    }

    /// The same answer twice gives rows that are equal, but for their actions.
    #[test]
    fn an_answer_that_changes_nothing_gives_the_same_rows() {
        let held = rows("MM a.txt|?? b.txt|", 1);
        let again = merge(&held, &owned(&["a.txt"]), rows("MM a.txt|", 50));
        assert_eq!(again, Some(held));
    }

    /// Each rule on both sides: with the refused file or row, no answer; with the file beside
    /// it, or the row without the reason, one.
    #[test]
    fn the_merge_refuses_what_one_path_cannot_settle() {
        for (held, refused, beside) in [
            // Either name of a rename, a copy and a conflict.
            ("R  new.txt|old.txt|", "new.txt", "b.txt"),
            ("R  new.txt|old.txt|", "old.txt", "b.txt"),
            ("C  new.txt|old.txt|", "old.txt", "b.txt"),
            ("UU a.txt|", "a.txt", "b.txt"),
        ] {
            assert_eq!(merged(held, &[refused], ""), None, "{held} {refused}");
            assert!(merged(held, &[beside], " M b.txt|").is_some(), "{held}");
        }
        // An intent to add, or what Git found by comparing files, stops every file.
        for held in [" A ita.txt|", " R new.txt|old.txt|", " C new.txt|old.txt|"] {
            assert_eq!(merged(held, &["b.txt"], " M b.txt|"), None, "{held}");
        }
        assert!(merged("A  ita.txt|", &["b.txt"], " M b.txt|").is_some());
        for (held, fresh) in [
            // Another file's row, a conflict, a comparison and a rename.
            ("", " M other.txt|"),
            ("", "UU b.txt|"),
            ("", " A b.txt|"),
            ("", "R  b.txt|a.txt|"),
            // The index column moved, in both directions.
            ("", "M  b.txt|"),
            ("MM b.txt|", " M b.txt|"),
            ("M  b.txt|", ""),
        ] {
            assert_eq!(merged(held, &["b.txt"], fresh), None, "{held} {fresh}");
        }
        for (held, fresh) in [
            ("M  b.txt|", "MM b.txt|"),
            ("MM b.txt|", "M  b.txt|"),
            ("D  b.txt|", "D  b.txt|?? b.txt|"),
            ("?? b.txt|", ""),
            ("", "?? b.txt|"),
        ] {
            let answer = merged(held, &["b.txt"], fresh);
            assert!(answer.is_some(), "{held} {fresh}");
        }
    }

    /// As many rows as a snapshot holds, and no more.
    #[test]
    fn a_merged_snapshot_has_the_same_limit() {
        let full: String = (0..CHANGES).map(|n| format!("?? f{n}|")).collect();
        assert_eq!(merged(&full, &["new.txt"], "?? new.txt|"), None);
        let kept = merged(&full, &["f0", "new.txt"], "?? new.txt|");
        assert_eq!(kept.map(|rows| rows.len()), Some(CHANGES));
        // The folders have one too: here each row brings its own.
        let name = |n: usize| format!("{n:04}/{}f", format!("{}/", "x".repeat(60)).repeat(30));
        let row = |n: usize| format!("?? {}|", name(n));
        let full: String = (0..NAMES / alone(&name(0))).map(row).collect();
        assert_eq!(merged(&full, &[&name(9_999)], &row(9_999)), None);
        assert!(merged(&full, &["0000/x"], "?? 0000/x|").is_some());
    }

    /// The names of the files have a bound together too: a status of the whole project has it by
    /// the bytes of its output, and saved files with long names could pass it one by one.
    #[test]
    fn the_names_that_saves_bring_have_a_bound() {
        // Characters of three bytes, as many as a name has at most.
        let folder = format!("{}/", "\u{4e00}".repeat(60)).repeat(30);
        let name = |n: usize| format!("{folder}{n:04}");
        let first = rows(&format!("?? {}|", name(0)), 1).remove(0);
        let change = |n: usize| GitChange {
            id: n as u64,
            name: name(n),
            ..first.clone()
        };
        let folders = alone(&name(0)) - 2 * name(0).len();
        let most = (NAMES - folders) / (2 * name(0).len());
        assert!(most < CHANGES, "{most}");
        let with_another = |held: usize| {
            let held: Vec<GitChange> = (0..held).map(change).collect();
            merge(&held, &[name(9_999)], vec![change(9_999)]).map(|rows| rows.len())
        };
        assert_eq!(with_another(most - 1), Some(most));
        assert_eq!(with_another(most), None);
    }
}
