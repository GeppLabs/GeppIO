//! What Git ignores comes last ([`Job::ignored_last`]), over projects in memory: against the order
//! of the walk without it, at each limit, and where a folder changes before its turn.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::*;
use super::fake::{Dice, Fake, ROOT, clock, in_time};
use super::walk::listed;
use crate::git::left_out::LeftOut;
use crate::search::{Filters, SEARCH_LIMITS, SearchLimits};

/// Git ignores the folders `names`.
pub(in crate::search) fn ignoring(names: &[&str]) -> Arc<LeftOut> {
    Arc::new(LeftOut::of(names.iter().copied()))
}

/// Whether `file` is in one of the folders of `left_out`.
pub(in crate::search) fn is_in(left_out: &LeftOut, file: &str) -> bool {
    let mut folders = file.match_indices('/');
    folders.any(|(end, _)| left_out.ignores(&file[..end]))
}

/// Up to `most` folders of `files`, one in another or side by side.
pub(in crate::search) fn some_folders<'a>(
    dice: &mut Dice,
    files: &[&'a str],
    most: usize,
) -> Vec<&'a str> {
    let folder = |file: &'a str, at: usize| {
        let ends: Vec<usize> = file.match_indices('/').map(|(end, _)| end).collect();
        (!ends.is_empty()).then(|| &file[..ends[at % ends.len()]])
    };
    let some = (0..1 + dice.next(most)).map(|_| {
        let file = files[dice.next(files.len())];
        folder(file, dice.next(8))
    });
    some.collect::<Vec<_>>().into_iter().flatten().collect()
}

/// Quick Open's walk of `fake`, with the folders of `left_out` last.
fn list(fake: &mut Fake, limits: SearchLimits, left_out: &Arc<LeftOut>) -> QuickJob {
    let job = Job::quick(1, limits, clock().0).ignored_last(left_out.clone());
    let chain = fake.chain(ROOT);
    job.run(fake, Some((ROOT, &chain)));
    job
}

/// The files of a search for the word that is in each, one match for each, as the window takes them.
fn found(
    fake: &mut Fake,
    limits: SearchLimits,
    left_out: &Arc<LeftOut>,
    readers: usize,
) -> Vec<String> {
    found_in("", fake, limits, left_out, readers).0
}

/// The same with the filter by path `filter`, and how many entries were skipped.
fn found_in(
    filter: &str,
    fake: &mut Fake,
    limits: SearchLimits,
    left_out: &Arc<LeftOut>,
    readers: usize,
) -> (Vec<String>, usize) {
    let filters = Filters::new(filter, "");
    let job = Job::search(1, "valor", false, filters, limits, clock().0);
    let job = job.expect("valid").ignored_last(left_out.clone());
    let chain = fake.chain(ROOT);
    super::fake::run(fake, &job, readers, Some((ROOT, &chain)));
    let mut files = Vec::new();
    loop {
        let page = job.batch(files.len());
        files.extend(page.items.into_iter().map(|found| found.file));
        if !page.more {
            return (files, job.progress().skipped);
        }
    }
}

/// The files that Git does not ignore come first and the others after them, each in the order that
/// the walk gives without the set, with the same path and the same chain; and nothing is lost,
/// counted twice or skipped for it. A search gives the same with any number of readers.
#[test]
fn what_git_ignores_comes_last_and_nothing_is_lost() {
    in_time(|| {
        let mut dice = Dice(20);
        let (mut both, mut nested) = (0, 0);
        for round in 0..60 {
            let paths = dice.paths(500);
            let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
            let mut fake = Fake::of(&paths);
            let plain = list(&mut fake, SEARCH_LIMITS, &Arc::default());
            let names = some_folders(&mut dice, &paths, 6);
            let left_out = ignoring(&names);
            let (last, first): (Vec<_>, Vec<_>) = listed(&plain)
                .into_iter()
                .partition(|(file, _)| is_in(&left_out, file));
            both += usize::from(!first.is_empty() && !last.is_empty());
            nested += usize::from(names.iter().any(|name| is_in(&left_out, name)));
            let expected = [first, last].concat();
            let job = list(&mut fake, SEARCH_LIMITS, &left_out);
            assert_eq!(listed(&job), expected, "round {round}: {names:?}");
            assert_eq!(job.progress(), plain.progress(), "round {round}");
            let files: Vec<String> = expected.into_iter().map(|(file, _)| file).collect();
            for readers in [1, 2, 4] {
                let found = found(&mut fake, SEARCH_LIMITS, &left_out, readers);
                assert_eq!(found, files, "round {round}, {readers} readers");
            }
        }
        assert!(both > 20 && nested > 5, "{both} with both, {nested} nested");
    });
}

/// A clock that goes one millisecond on each time that it is read.
struct Steps(AtomicU64);

impl Clock for Steps {
    fn elapsed_ms(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

/// Whatever ends a walk or a search early, the files that Git does not ignore were first: the items
/// that a walk may visit, the matches that a search gives, and the time.
#[test]
fn the_limits_go_first_to_what_git_does_not_ignore() {
    in_time(|| {
        let ignored: Vec<String> = (0..50).map(|n| format!("a/{n:02}.txt")).collect();
        let own: Vec<String> = (0..10).map(|n| format!("b/{n}.txt")).collect();
        let both = [ignored, own.clone()].concat();
        let both: Vec<&str> = both.iter().map(String::as_str).collect();
        let mut fake = Fake::of(&both);
        let (none, left_out) = (Arc::default(), ignoring(&["a"]));
        let visiting = |entries| SearchLimits {
            entries,
            ..SEARCH_LIMITS
        };
        let names = |job: &QuickJob| -> Vec<String> {
            listed(job).into_iter().map(|(file, _)| file).collect()
        };
        // The two folders and one file fewer than there are in `b`: with the limit met no other
        // folder opens for nothing.
        let few = names(&list(&mut fake, visiting(11), &left_out));
        assert!(few.len() == 9 && few.iter().all(|file| own.contains(file)));
        assert_eq!(fake.listed(), 1);
        assert_eq!(names(&list(&mut fake, visiting(12), &left_out)), own);
        let control = names(&list(&mut fake, visiting(12), &none));
        assert!(control.iter().all(|file| file.starts_with("a/")));
        let matches = SearchLimits {
            matches: 10,
            ..SEARCH_LIMITS
        };
        for readers in [1, 2, 4] {
            assert_eq!(found(&mut fake, matches, &left_out, readers), own);
            assert_eq!(found(&mut fake, matches, &none, readers), both[..10]);
        }
        // Each step of the walk takes a millisecond: the more it has, the more of the order it gives.
        let whole = [
            &own[..],
            &names(&list(&mut fake, SEARCH_LIMITS, &none))[..50],
        ]
        .concat();
        // How many ended before the first file, among the first ten, after them and later.
        let mut ended = [0; 4];
        for deadline_ms in 1..200 {
            let limits = SearchLimits {
                deadline_ms,
                ..SEARCH_LIMITS
            };
            let job = Job::quick(1, limits, Box::new(Steps(AtomicU64::new(0))));
            let job = job.ignored_last(left_out.clone());
            let chain = fake.chain(ROOT);
            job.run(&mut fake, Some((ROOT, &chain)));
            let names = names(&job);
            assert_eq!(names, whole[..names.len()], "{deadline_ms} steps");
            let end = match names.len() {
                0 => 0,
                1..10 => 1,
                10 => 2,
                _ => 3,
            };
            ended[end] += 1;
        }
        assert!(ended[0] > 0 && ended[2] > 0 && ended[3] > 0, "{ended:?}");
    });
}

/// Among several ignored folders each waits for its turn and is inspected then: where another folder
/// or a link took the place of one, nothing of what is there is listed or read, it counts as
/// skipped, and the ones after it have their turn. That holds at every step, for the list of Quick
/// Open and for a search with any number of readers.
#[test]
fn an_ignored_folder_is_inspected_when_its_turn_comes() {
    in_time(|| {
        let left_out = ignoring(&["a/target", "b/target", "c/target"]);
        let rest = ["b/target/y.txt", "c/target/z.txt"];
        for (link, readers) in [(false, 0), (true, 0), (false, 1), (true, 1), (false, 4)] {
            let mut refused = 0;
            for call in 0..80 {
                let mut fake = Fake::of(&["a/target/x.txt", rest[0], rest[1]]);
                fake.before(call, move |fake| {
                    if link {
                        fake.link(r"a\target");
                    } else {
                        fake.dir(r"a\target");
                        fake.file(r"a\target\other.txt", "valor");
                    }
                });
                let (names, skipped) = if readers == 0 {
                    let job = list(&mut fake, SEARCH_LIMITS, &left_out);
                    let names = listed(&job).into_iter().map(|(file, _)| file).collect();
                    (names, job.progress().skipped)
                } else {
                    found_in("", &mut fake, SEARCH_LIMITS, &left_out, readers)
                };
                let step = format!("step {call}, link {link}, {readers} readers");
                let first = names.len().checked_sub(rest.len()).expect("the others");
                assert_eq!(names[first..], rest, "{step}");
                match (names[..first].join(" ").as_str(), skipped) {
                    ("", 1) => refused += 1,
                    // It changed after its turn.
                    ("a/target/x.txt", 0) => {}
                    // Or before the folder that it is in was listed: it is the one that is there.
                    ("a/target/other.txt", 0) => assert!(refused == 0 && !link, "{step}"),
                    other => panic!("{step}: {other:?}"),
                }
            }
            assert!(
                refused > 8,
                "{refused} steps, link {link}, {readers} readers"
            );
        }
    });
}

/// An ignored folder that the filter by path names keeps its place: a limit that ends the walk does
/// not find it still waiting. The filter can name the folder, one in it or a file in it; any other
/// ignored folder goes last.
#[test]
fn a_folder_that_the_filter_names_keeps_its_place() {
    in_time(|| {
        let own: Vec<String> = (0..20).map(|n| format!("src/{n:02}.txt")).collect();
        let ignored = ["bin/deep/a.txt", "bin/deep/b.txt", "cache/c.txt"];
        let files: Vec<&str> = own.iter().map(String::as_str).chain(ignored).collect();
        let left_out = ignoring(&["bin", "cache"]);
        // The three folders of the root and all of `src`.
        let limits = SearchLimits {
            entries: 3 + 20,
            ..SEARCH_LIMITS
        };
        for (filter, expected) in [
            ("bin/", &ignored[..2]),
            ("bin/deep/", &ignored[..2]),
            ("bin/deep/a.txt", &ignored[..1]),
            ("cache/c.txt", &ignored[2..]),
            ("src/", &files[..20]),
            ("", &files[..20]),
        ] {
            let mut fake = Fake::of(&files);
            let (found, _) = found_in(filter, &mut fake, limits, &left_out, 2);
            assert_eq!(found, expected, "{filter:?}");
        }
    });
}

/// An ignored folder in one of the person's own that the filter by path asks for comes after what
/// else is there: only the ignored folder itself, or something in it, would be asked for by name.
#[test]
fn an_ignored_folder_inside_the_one_asked_for_goes_last() {
    in_time(|| {
        let mut fake = Fake::of(&[
            "packages/a/target/x.txt",
            "packages/a/web.txt",
            "packages/b/app.txt",
            "src/main.txt",
        ]);
        let left_out = ignoring(&["packages/a/target"]);
        let mut search = |filter| found_in(filter, &mut fake, SEARCH_LIMITS, &left_out, 2).0;
        assert_eq!(
            search("packages/"),
            [
                "packages/a/web.txt",
                "packages/b/app.txt",
                "packages/a/target/x.txt"
            ]
        );
        assert_eq!(
            search("packages/a/"),
            ["packages/a/web.txt", "packages/a/target/x.txt"]
        );
        assert_eq!(search("packages/a/target/"), ["packages/a/target/x.txt"]);
    });
}

/// So many ignored folders wait for the end, and one more is walked in its place.
#[test]
fn only_so_many_ignored_folders_wait() {
    in_time(|| {
        let mut fake = Fake::of(&["a/1.txt", "b/2.txt", "c/3.txt", "d/4.txt"]);
        let left_out = ignoring(&["a", "b", "c"]);
        for (kept, expected) in [
            (3, ["d/4.txt", "a/1.txt", "b/2.txt", "c/3.txt"]),
            (2, ["c/3.txt", "d/4.txt", "a/1.txt", "b/2.txt"]),
        ] {
            let limits = SearchLimits {
                kept,
                ..SEARCH_LIMITS
            };
            let job = list(&mut fake, limits, &left_out);
            let names: Vec<String> = listed(&job).into_iter().map(|(file, _)| file).collect();
            assert_eq!(names, expected, "{kept}");
            assert_eq!(found(&mut fake, limits, &left_out, 2), expected, "{kept}");
        }
    });
}
