//! Quick Open's pure parts: the ranking, the limits and the dialog's texts.

use geppio_i18n::{Msg, Text};

use super::inventory::{Inventory, Row};
use super::text::Matcher;
use super::{SEARCH_LIMITS, SearchLimits, Status};
use crate::order::compare_names;

/// `QUICK_OPEN_LIMITS.results`: names per reply.
pub const RESULTS: usize = 200;
/// The first term waits this long before the inventory starts.
pub const DEBOUNCE_MS: u64 = 150;
/// A running inventory is read again after this long.
pub const POLL_MS: u64 = 100;
/// The walk's limits: those of the search, but for the time. Nothing of a file is read, and a walk
/// of as many entries as the Explorer holds takes longer than a person waits for a search; what
/// is listed shows meanwhile.
pub const LIMITS: SearchLimits = SearchLimits {
    deadline_ms: 120_000,
    ..SEARCH_LIMITS
};

pub const LABEL: Msg = Msg::QuickOpenCommand;
pub const TITLE: Msg = Msg::QuickOpenTitle;
pub const FIELD: Msg = Msg::QuickOpenField;
pub const LIST: Msg = Msg::QuickOpenResults;
pub const INVALID: Msg = Msg::QuickOpenInvalid;

/// Basename prefix, then basename substring, then relative-path substring; ties in the
/// order of user-visible lists ([`crate::order`]: case-insensitive first, then exact). The
/// query is literal and folds case like content search; accents are kept. What Git ignores comes
/// after all of that, the same three in the same order: many files of a build would take the place
/// of the ones a person works on. At most [`RESULTS`] files, each with its number, and whether more
/// matched.
pub(super) fn rank(list: &Inventory, query: &str) -> (Vec<(u64, String)>, bool) {
    let order = (list.in_order(), list.ignored_from());
    best_of(list.rows(), order, query)
}

/// [`rank`] of `rows`. Rows whose files are in that order need no sort: the first ones found of
/// each of the three are its best, and nothing after can change the answer once the first of the
/// three has [`RESULTS`] and one more file matched. Otherwise every row is read, what is kept of
/// each is sorted as it grows, and a path is copied only if it comes before the last of the best
/// so far. In any order, no ignored row changes the answer once more than [`RESULTS`] others match.
fn best_of<'a>(
    rows: impl Iterator<Item = (u64, &'a str, &'a Row)>,
    (in_order, ignored_from): (bool, Option<u64>),
    query: &str,
) -> (Vec<(u64, String)>, bool) {
    let Some(matcher) = Matcher::new(query, false) else {
        return (Vec::new(), false);
    };
    // A name holds no `/`: without one, what is in a path is in its folders' part or in the name.
    let across = query.contains('/');
    let mut folders = Folders::default();
    // The three of the files that Git does not ignore, and the three of those that it does.
    let mut best: [Vec<(u64, String)>; 6] = Default::default();
    // How many files matched, and how many of them Git does not ignore.
    let (mut matched, mut own) = (0, 0);
    for (number, name, row) in rows {
        let ignored = ignored_from.is_some_and(|from| number >= from);
        if ignored && own > RESULTS {
            break;
        }
        let within = folders.back_to(row.depth);
        if row.folder {
            folders.enter(name, within, &matcher);
            continue;
        }
        let rank = match matcher.find_at(name, 0) {
            Some((0, _)) => 0,
            Some(_) => 1,
            None if within || across && matcher.is_match(folders.path_of(name)) => 2,
            None => continue,
        };
        matched += 1;
        own += usize::from(!ignored);
        let kept = &mut best[rank + if ignored { 3 } else { 0 }];
        if !in_order || kept.len() < RESULTS {
            let path = folders.path_of(name);
            // From the first sort on, the last of the best is in its place.
            let last = kept.get(RESULTS - 1);
            if last.is_none_or(|(_, last)| compare_names(path, last).is_lt()) {
                kept.push((number, path.to_owned()));
                if !in_order && kept.len().is_multiple_of(RESULTS) {
                    keep_first(kept);
                }
            }
        }
        if in_order && best[0].len() == RESULTS && matched > RESULTS {
            break;
        }
    }
    if !in_order {
        best.iter_mut().for_each(keep_first);
    }
    let items = best.into_iter().flatten().take(RESULTS).collect();
    (items, matched > RESULTS)
}

/// Leaves the first [`RESULTS`] of `files` in the order of user-visible lists.
fn keep_first(files: &mut Vec<(u64, String)>) {
    files.sort_by(|(_, a), (_, b)| compare_names(a, b));
    files.truncate(RESULTS);
}

/// The folders that a pass over the rows of a list is in.
#[derive(Default)]
struct Folders {
    /// The path of the last one entered; that of each folder above it is its beginning.
    path: String,
    /// Where the path of each ends, and whether the query is in it.
    above: Vec<(usize, bool)>,
}

impl Folders {
    /// Leaves the folders that a row of `depth` is not in: whether the query is in the path of
    /// the one it is in.
    fn back_to(&mut self, depth: u16) -> bool {
        self.above.truncate(usize::from(depth.saturating_sub(1)));
        self.above.last().is_some_and(|(_, within)| *within)
    }

    /// Enters the folder `name`, the query being `within` the path of the one that holds it.
    fn enter(&mut self, name: &str, within: bool, matcher: &Matcher) {
        let path = self.path_of(name);
        let entered = (path.len(), within || matcher.is_match(path));
        self.above.push(entered);
    }

    /// The path of `name` in the folder.
    fn path_of(&mut self, name: &str) -> &str {
        let end = self.above.last().map_or(0, |(end, _)| *end);
        self.path.truncate(end);
        self.path.push_str(name);
        &self.path
    }
}

/// The number of files, with the singular for exactly one.
fn count(items: usize) -> Text {
    Text::count(items, Msg::QuickOpenFilesOne, Msg::QuickOpenFilesOther)
}

/// The dialog's status line (`role="status"`). `page` is the last reply: its status, how
/// many names it holds and whether it was truncated.
pub fn status_line(
    opening: bool,
    error: Option<&Text>,
    query: &str,
    page: Option<(Status, usize, bool)>,
) -> Text {
    let line = if opening {
        Text::new(Msg::QuickOpenOpening)
    } else if let Some(error) = error {
        error.clone()
    } else if query.is_empty() {
        Text::new(Msg::QuickOpenPrompt)
    } else {
        match page {
            None | Some((Status::Running, _, _)) => Text::new(Msg::QuickOpenSearching),
            Some((Status::Failed, _, _)) => Text::new(Msg::QuickOpenFailed),
            Some((Status::Partial, items, _)) => Text::new(Msg::QuickOpenPartial).arg(count(items)),
            Some((_, 0, _)) => Text::new(Msg::QuickOpenNone),
            Some((_, items, _)) => count(items),
        }
    };
    if page.is_some_and(|(_, _, truncated)| truncated) {
        Text::new(Msg::QuickOpenTruncated).arg(line).arg(RESULTS)
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::explorer::FileId;
    use crate::git::left_out::LeftOut;
    use crate::order::folded;
    use crate::search::inventory::Block;
    use crate::search::scan::tests::fake::{Dice, Fake, ROOT, clock};
    use crate::search::scan::tests::ignored::{ignoring, is_in, some_folders};
    use crate::search::scan::{Job, QuickJob};

    /// The files of a project as the walk lists them, with nothing ignored.
    fn listed(files: &[&str]) -> Inventory {
        listed_with(files, &[])
    }

    /// The same where Git ignores the folders `ignored`.
    fn listed_with(files: &[&str], ignored: &[&str]) -> Inventory {
        let mut fake = Fake::of(files);
        let root = fake.chain(ROOT);
        let job: QuickJob = Job::quick(1, SEARCH_LIMITS, clock().0).ignored_last(ignoring(ignored));
        job.run(&mut fake, Some((ROOT, &root)));
        job.lock().1.list.clone()
    }

    /// Its best names for `query`.
    fn ranked(files: &[&str], query: &str) -> (Vec<String>, bool) {
        let (items, truncated) = rank(&listed(files), query);
        (items.into_iter().map(|(_, file)| file).collect(), truncated)
    }

    /// The same by the rule and nothing else: every file that matches, sorted, the ones in the
    /// folders of `left_out` after all the others.
    fn by_the_rule(files: &[&str], left_out: &LeftOut, query: &str) -> (Vec<String>, bool) {
        let Some(matcher) = Matcher::new(query, false) else {
            return (Vec::new(), false);
        };
        let mut hits: Vec<(bool, u8, Cow<'_, str>, &str)> = Vec::new();
        for &name in files {
            let basename = name.rsplit('/').next().unwrap_or(name);
            let rank = match matcher.find_at(basename, 0) {
                Some((0, _)) => 0,
                Some(_) => 1,
                None if matcher.is_match(name) => 2,
                None => continue,
            };
            hits.push((is_in(left_out, name), rank, folded(name), name));
        }
        hits.sort();
        let truncated = hits.len() > RESULTS;
        let first = hits.into_iter().take(RESULTS);
        (first.map(|(.., name)| name.to_owned()).collect(), truncated)
    }

    #[test]
    fn ranking_follows_the_recorded_order() {
        // Prefix, substring, path; lexical ties.
        let files = [
            "src/util/formatar.ts",
            "src/util/manual.txt",
            "docs/guia.md",
            "src/main.ts",
            "notas.txt",
        ];
        assert_eq!(
            ranked(&files, "ma").0,
            ["src/main.ts", "src/util/manual.txt", "src/util/formatar.ts"]
        );
        // A path-only match ranks last.
        assert_eq!(
            ranked(&["util/zeta.ts", "src/utilidades.ts", "util.rs"], "util").0,
            ["src/utilidades.ts", "util.rs", "util/zeta.ts"]
        );
        // Case folds for the match; ties use the folded spelling, then the original.
        assert_eq!(
            ranked(&["b/Main.ts", "a/main.ts", "A/main.ts"], "MAIN").0,
            ["A/main.ts", "a/main.ts", "b/Main.ts"]
        );
        // Accents are kept and punctuation is literal.
        assert_eq!(ranked(&["ação.txt", "acao.txt"], "ação").0, ["ação.txt"]);
        assert_eq!(ranked(&["a.b", "axb"], "a.b").0, ["a.b"]);
        assert_eq!(ranked(&["a(b).ts"], "(b)").0, ["a(b).ts"]);
        // Invalid queries match nothing.
        assert_eq!(ranked(&files, "").0, Vec::<String>::new());
        assert_eq!(ranked(&files, "a\nb").0, Vec::<String>::new());
    }

    /// A file that Git ignores comes after every other one that matches, however well its name does,
    /// and the ignored ones have the same order among themselves.
    #[test]
    fn an_ignored_file_comes_after_every_other_match() {
        let files = [
            "app/main.config.ts",
            "config/readme.md",
            "out-of-tree/config.js",
            "target/a/config.js",
            "target/b/my.config.js",
            "target/config/x.js",
        ];
        let list = listed_with(&files, &["target", "out-of-tree"]);
        let names = |query: &str| -> Vec<String> {
            let (items, _) = rank(&list, query);
            items.into_iter().map(|(_, file)| file).collect()
        };
        assert_eq!(names("config"), files);
        assert_eq!(names("my."), ["target/b/my.config.js"]);
    }

    /// The pass over the list answers as the rule does, name by name, for projects and queries
    /// that look random: in the order of the list or not, cut at the limit or not, inside a name,
    /// a folder's name or across them, with ignored folders in half of the projects.
    #[test]
    fn the_ranking_is_the_rule_over_any_project() {
        let mut dice = Dice(3);
        // [in order, cut]: how many queries of each kind were compared.
        let mut compared = [[0; 2]; 2];
        let mut last = [0; 2];
        for round in 0..48 {
            let paths = dice.paths(900);
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            let ignored = match round % 2 {
                0 => Vec::new(),
                _ => some_folders(&mut dice, &paths, 4),
            };
            let (list, left_out) = (listed_with(&paths, &ignored), ignoring(&ignored));
            let part = |dice: &mut Dice| {
                let path: Vec<char> = dice.pick(&paths).chars().collect();
                let from = dice.next(path.len());
                let to = from + 1 + dice.next((path.len() - from).min(3));
                let part: String = path[from..to].iter().collect();
                match dice.next(3) {
                    0 => part.to_uppercase(),
                    _ => part,
                }
            };
            let mut queries: Vec<String> = (0..16).map(|_| part(&mut dice)).collect();
            queries.extend(["a", "", "/", "a\n", "nothing"].map(str::to_owned));
            for query in queries {
                let (items, truncated) = rank(&list, &query);
                let items: Vec<String> = items.into_iter().map(|(_, file)| file).collect();
                let among = items.iter().any(|file| is_in(&left_out, file));
                let expected = by_the_rule(&paths, &left_out, &query);
                assert_eq!((items, truncated), expected, "{query:?}, {ignored:?}");
                compared[usize::from(list.in_order())][usize::from(truncated)] += 1;
                last[usize::from(truncated)] += usize::from(among);
            }
        }
        assert!(last.iter().all(|kind| *kind > 5), "{last:?}");
        assert!(
            compared.iter().flatten().all(|kind| *kind > 20),
            "{compared:?}"
        );
    }

    /// Two hundred names that begin with the query and one more file that matches are enough: the
    /// rest of the list is not looked at. While one of them is wanting, or the list is in no order,
    /// all of it is; but not what Git ignores, once so many others match.
    #[test]
    fn the_ranking_ends_as_soon_as_its_answer_is_known() {
        let list = |alike, ignored_from| {
            let mut part = Block::default();
            for file in 0..5000_u64 {
                if file == ignored_from {
                    part.ignored_from_here();
                }
                let identity = FileId {
                    volume: 7,
                    index: file + 1,
                    created: 1000,
                };
                let first = if file.is_multiple_of(2) { "f" } else { "g" };
                part.push(&format!("{first}{file:04}"), 1, identity);
            }
            part.alike = alike;
            let mut list = Inventory::default();
            list.append(&mut part);
            list
        };
        let read = |list: &Inventory, query: &str| {
            let mut read = 0;
            let rows = list.rows().inspect(|_| read += 1);
            let (items, truncated) = best_of(rows, (list.in_order(), list.ignored_from()), query);
            (read, items.len(), truncated)
        };
        // One file of two begins with it: the 201st that matches is the 401st.
        assert_eq!(read(&list(false, 5000), "f"), (401, 200, true));
        assert_eq!(read(&list(true, 5000), "f"), (5000, 200, true));
        // Many names have it, none at its beginning; and fifty begin with it.
        assert_eq!(read(&list(false, 5000), "0"), (5000, 200, true));
        assert_eq!(read(&list(false, 5000), "f00"), (5000, 50, false));
        // More than two hundred that are not ignored have it, in order or not; and then too few.
        assert_eq!(read(&list(false, 1000), "0"), (1001, 200, true));
        assert_eq!(read(&list(true, 1000), "0"), (1001, 200, true));
        assert_eq!(read(&list(false, 100), "0"), (5000, 200, true));
    }

    #[test]
    fn code_point_order_breaks_ties() {
        // Characters compare by code point: U+FF5E before the astral U+1F600.
        let (items, _) = ranked(&["x\u{1F600}", "x\u{FF5E}"], "x");
        assert_eq!(items, ["x\u{FF5E}", "x\u{1F600}"]);
    }

    #[test]
    fn at_most_two_hundred_results() {
        let files: Vec<String> = (0..250).map(|i| format!("f{i:03}.txt")).collect();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let (items, truncated) = ranked(&refs, "f");
        assert_eq!(items.len(), 200);
        assert!(truncated);
        assert_eq!(items[0], "f000.txt");
    }

    #[test]
    fn status_texts() {
        let line = |opening: bool,
                    error: Option<&Text>,
                    query: &str,
                    page: Option<(Status, usize, bool)>| {
            status_line(opening, error, query, page).render(geppio_i18n::Locale::PtBr)
        };
        assert_eq!(
            line(false, None, "", None),
            "Digite parte do nome ou do caminho do arquivo."
        );
        assert_eq!(line(false, None, "ma", None), "Procurando arquivos…");
        assert_eq!(
            line(false, None, "ma", Some((Status::Running, 3, false))),
            "Procurando arquivos…"
        );
        assert_eq!(
            line(false, None, "ma", Some((Status::Complete, 3, false))),
            "3 arquivos"
        );
        assert_eq!(
            line(false, None, "ma", Some((Status::Complete, 1, false))),
            "1 arquivo"
        );
        assert_eq!(
            line(false, None, "zz", Some((Status::Complete, 0, false))),
            "Nenhum arquivo encontrado."
        );
        assert_eq!(
            line(false, None, "a", Some((Status::Partial, 200, true))),
            "Listagem parcial · 200 arquivos · Exibindo os primeiros 200 resultados."
        );
        assert_eq!(
            line(false, None, "a", Some((Status::Failed, 0, false))),
            "Não foi possível concluir a listagem."
        );
        let invalid = Text::new(INVALID);
        assert_eq!(line(true, Some(&invalid), "a", None), "Abrindo arquivo…");
        assert_eq!(status_line(false, Some(&invalid), "a\n", None), invalid);
        assert_eq!(
            status_line(false, None, "a", Some((Status::Partial, 1, true)))
                .render(geppio_i18n::Locale::En),
            "Partial listing · 1 file · Showing the first 200 results."
        );
    }
}
