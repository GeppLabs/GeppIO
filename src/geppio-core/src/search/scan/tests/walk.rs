//! The walk over the project in memory: what it asks and in what order, what it leaves out, what a
//! folder swapped for another in the middle gives, the order of the files, the limits, and how
//! the window's thread and its own share a job.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::time::Duration;

use super::super::*;
use super::fake::{Dice, Fake, ROOT, clock, run};
use crate::explorer::limits;
use crate::explorer::listing::StatKind;
use crate::order::compare_names;
use crate::search::{Filters, SEARCH_LIMITS, SearchLimits};

/// Runs Quick Open's walk over the whole project.
pub fn quick(fake: &mut Fake, limits: SearchLimits) -> Arc<QuickJob> {
    let job = Arc::new(Job::quick(1, limits, clock().0));
    let chain = fake.chain(ROOT);
    job.run(fake, Some((ROOT, &chain)));
    job
}

/// Every file of the job, in the order of its list, with its chain.
pub fn listed(job: &QuickJob) -> Vec<(String, String)> {
    let state = job.lock();
    let rows = state.1.list.rows().filter(|(.., row)| !row.folder);
    let numbers: Vec<u64> = rows.map(|(number, ..)| number).collect();
    drop(state);
    let target = |number| job.quick_target(number).expect("a file");
    let targets = numbers.into_iter().map(target);
    targets.map(|target| (target.file, target.chain)).collect()
}

fn names(job: &QuickJob) -> Vec<String> {
    listed(job).into_iter().map(|(file, _)| file).collect()
}

/// A project with two folders one in the other, files beside them and files after them.
fn small() -> Fake {
    Fake::of(&["a.txt", "src/main.ts", "src/util/x.ts", "src/z.ts", "z.txt"])
}

#[test]
fn a_folder_is_inspected_once_before_it_lists_and_once_after_and_no_file_is() {
    let mut fake = small();
    let job = quick(&mut fake, SEARCH_LIMITS);
    assert_eq!(names(&job).len(), 5);
    assert_eq!(
        fake.asked,
        [
            r"inspect C:\p",
            r"list C:\p",
            r"inspect C:\p",
            r"inspect C:\p\src",
            r"list C:\p\src",
            r"inspect C:\p\src",
            r"inspect C:\p\src\util",
            r"list C:\p\src\util",
            r"inspect C:\p\src\util",
            // The project's own, once more at the end.
            r"inspect C:\p",
        ]
    );
    // What each entry is comes from its open folder: one question each, and no other.
    assert_eq!((fake.stats, job.progress().visited), (7, 7));
    // Each file has the chain that an inspection of its path would give.
    for (file, chain) in listed(&job) {
        let path = format!(r"{ROOT}\{}", file.replace('/', "\\"));
        assert_eq!(chain, fake.chain(&path));
    }
}

/// The project's own folder is asked for once more when everything below it was walked: a scan
/// that ends without it has failed, whatever it found.
#[test]
fn a_project_whose_folder_went_meanwhile_fails_the_scan() {
    let last = {
        let mut fake = small();
        quick(&mut fake, SEARCH_LIMITS);
        fake.calls - 1
    };
    let mut fake = small();
    fake.before(last, |fake| fake.broken.push(ROOT.to_owned()));
    let progress = quick(&mut fake, SEARCH_LIMITS).progress();
    assert_eq!(progress.status, Status::Failed);
    assert_eq!(progress.reason, Some(reason::ROOT));
    assert_eq!(progress.visited, 7);
}

/// Before any one question of the walk another folder takes the place of `swapped`: it holds the
/// same names, one more, and other files. Whatever is found is a file that was, or is, where the
/// chain says; never one of the new folder's under the chain of the old one, or the other way
/// round.
#[test]
fn a_folder_swapped_before_any_question_never_mixes_with_the_one_listed() {
    let swap = |fake: &mut Fake, swapped: &str| {
        fake.dir(swapped);
        let names: &[&str] = match swapped {
            "src" => &["main.ts", "z.ts", "novo.ts"],
            _ => &["x.ts", "novo.ts"],
        };
        for name in names {
            fake.file(&format!(r"{swapped}\{name}"), "valor novo");
        }
    };
    let questions = {
        let mut fake = small();
        quick(&mut fake, SEARCH_LIMITS);
        fake.calls
    };
    // The new folder was listed whole, was refused, and was not there yet.
    let (mut new, mut refused, mut late) = (0, 0, 0);
    for swapped in ["src", r"src\util"] {
        for by_path in [false, true] {
            for question in 0..questions {
                let mut fake = small();
                fake.by_path = by_path;
                let mut known = fake.files();
                fake.before(question, move |fake| swap(fake, swapped));
                let job = quick(&mut fake, SEARCH_LIMITS);
                known.extend(fake.files());
                let found = listed(&job);
                for file in &found {
                    assert!(known.contains(file), "{question} of {swapped}: {file:?}");
                }
                let prefix = format!("{}/", swapped.replace('\\', "/"));
                let within = found.iter().filter(|(file, _)| file.starts_with(&prefix));
                let within: Vec<&str> = within.map(|(file, _)| file.as_str()).collect();
                match within
                    .iter()
                    .filter(|file| file.ends_with("novo.ts"))
                    .count()
                {
                    0 if within.is_empty() => refused += 1,
                    0 => late += 1,
                    _ => new += 1,
                }
                assert!(!within.is_empty() || job.progress().skipped > 0);
            }
        }
    }
    assert!(new > 0 && refused > 0 && late > 0, "{new} {refused} {late}");
}

/// Runs the search for a text that every file of [`small`] holds.
fn search(fake: &mut Fake) -> SearchJob<usize> {
    let filters = Filters::default();
    let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock().0);
    let job: SearchJob<usize> = job.expect("valid");
    let chain = fake.chain(ROOT);
    run(fake, &job, 1, Some((ROOT, &chain)));
    job
}

/// A folder that cannot answer for its entries, and another in its place for a moment that no
/// inspection sees: what was asked meanwhile has a chain that no file has, by which it neither is
/// read nor opens. The next listing gives the files as they are.
#[test]
fn a_folder_swapped_and_back_between_two_inspections_gives_no_file_another_chain() {
    let fill = |fake: &mut Fake| fake.file(r"src\main.ts", "valor novo");
    let (mut of_none, mut skipped) = (0, 0);
    let questions = {
        let mut fake = small();
        fake.by_path = true;
        search(&mut fake);
        fake.calls
    };
    for question in 0..questions {
        let swapped = || {
            let mut fake = small();
            fake.by_path = true;
            fake.swap_and_back(question, "src", fill);
            fake
        };
        let mut fake = swapped();
        let found = listed(&quick(&mut fake, SEARCH_LIMITS));
        let known = fake.files();
        of_none += found.iter().filter(|file| !known.contains(file)).count();
        let mut fake = swapped();
        let job = search(&mut fake);
        let known = fake.files();
        for hit in &job.lock().1.hits {
            let file = (hit.found.file.clone(), hit.target.1.clone());
            assert!(known.contains(&file), "{question}: {file:?}");
            assert_eq!(hit.found.snippet, "valor");
        }
        skipped += job.progress().skipped;
    }
    assert!(of_none > 0 && skipped >= of_none, "{of_none} {skipped}");
}

/// Another folder in the place of one that lists is found while it lists, however many entries it
/// holds: no more than [`HELD_FOR`] of them are asked about after it came, by the folder that was
/// opened or by a path that leads elsewhere.
#[test]
fn a_long_listing_is_held_to_its_path_on_the_way() {
    let project = |by_path| {
        let mut fake = Fake::new();
        fake.dir("a");
        fake.fill("a", 4 * HELD_FOR, |file| format!("{file:04}.txt"));
        fake.file("b.txt", "valor");
        fake.by_path = by_path;
        fake
    };
    for by_path in [false, true] {
        let mut fake = project(by_path);
        let job = quick(&mut fake, SEARCH_LIMITS);
        assert_eq!(names(&job).len(), 4 * HELD_FOR + 1);
        let mut expected = vec![r"inspect C:\p", r"list C:\p", r"inspect C:\p"];
        expected.extend([r"inspect C:\p\a", r"list C:\p\a"]);
        expected.extend([r"inspect C:\p\a meanwhile"; 4]);
        expected.extend([r"inspect C:\p\a", r"inspect C:\p"]);
        assert_eq!(fake.asked, expected);

        // The root's eight questions, two before the first entry of `a`, two for each entry, and one
        // for each time the folder is inspected on the way.
        let (before, came) = (8 + 2, HELD_FOR + 100);
        let mut fake = project(by_path);
        fake.before(before + 2 * came + 1, |fake| fake.dir("a"));
        let job = quick(&mut fake, SEARCH_LIMITS);
        assert_eq!(names(&job), ["b.txt"]);
        let asked = fake.stats - 2 - came;
        assert!((1..=HELD_FOR).contains(&asked), "{by_path}: {asked}");
        let progress = job.progress();
        assert_eq!((progress.visited, progress.skipped), (2, 1));
    }
}

/// The same for the search: a match has the text of the file its chain names.
#[test]
fn a_folder_swapped_before_any_question_never_lends_its_text() {
    let mut whole = small();
    assert_eq!(search(&mut whole).batch(0).found, 5);
    let (mut old, mut new) = (0, 0);
    for question in 0..whole.calls {
        let mut fake = small();
        let mut known = fake.files();
        fake.before(question, |fake| {
            fake.dir("src");
            fake.file(r"src\main.ts", "valor novo");
        });
        let job = search(&mut fake);
        known.extend(fake.files());
        for hit in &job.lock().1.hits {
            let (path, chain, _) = &*hit.target;
            let file = (hit.found.file.clone(), chain.clone());
            assert!(known.contains(&file), "{question}: {path}");
            assert_eq!(hit.found.snippet, fake.text(chain));
            let count = if hit.found.snippet == "valor" {
                &mut old
            } else {
                &mut new
            };
            *count += usize::from(hit.found.file == "src/main.ts");
        }
    }
    assert!(old > 0 && new > 0, "{old} {new}");
}

/// The folder says what an entry is, which can be late, and the entry itself decides: only a
/// folder listed as one and a file with one name listed as one are gone to. Nothing is asked
/// about what the folder says is neither.
#[test]
fn an_entry_must_be_what_its_folder_says() {
    use EntryKind::{Directory, File, Other};
    let stat = |kind, links| {
        let identity = FileId {
            volume: 7,
            index: 9,
            created: 1,
        };
        Ok(Some(Stat {
            kind,
            links,
            identity,
        }))
    };
    for (listed, told, taken) in [
        (File, stat(StatKind::File, 1), true),
        (File, stat(StatKind::File, 2), false),
        (File, stat(StatKind::Directory, 1), false),
        (File, stat(StatKind::Link, 1), false),
        (File, stat(StatKind::Other, 1), false),
        (File, Ok(Some(Stat::REFUSED)), false),
        (File, Ok(None), false),
        (File, Err(Halt::Skip), false),
        (Directory, stat(StatKind::File, 1), false),
        (Directory, stat(StatKind::Link, 1), false),
        (Directory, Ok(None), false),
        (Other, stat(StatKind::File, 1), false),
        (Other, stat(StatKind::Directory, 1), false),
    ] {
        let mut fake = Fake::new();
        fake.add("x", listed, StatKind::File, b"valor");
        fake.told.insert(r"C:\p\x".into(), told);
        // The walk goes on after it.
        fake.file("y", "valor");
        let job = quick(&mut fake, SEARCH_LIMITS);
        let expected: &[&str] = if taken { &["x", "y"] } else { &["y"] };
        assert_eq!(names(&job), expected, "{listed:?} {told:?}");
        let page = job.quick_page("x");
        let status = if taken {
            Status::Complete
        } else {
            Status::Partial
        };
        assert_eq!(
            (page.visited, page.skipped, page.status),
            (2, usize::from(!taken), status)
        );
        assert_eq!(fake.stats, if listed == Other { 1 } else { 2 });
    }
    // A name that is no text, or not a safe one, is counted and not asked about.
    let mut fake = Fake::new();
    fake.unnamed();
    fake.file("con.txt", "valor");
    let page = quick(&mut fake, SEARCH_LIMITS).quick_page("con");
    assert_eq!((page.visited, page.skipped, page.total), (2, 2, 0));
    assert_eq!(fake.stats, 0);
}

/// What a listing counted and left out counts once the folder holds: one that is refused counts by
/// itself.
#[test]
fn a_refused_listing_counts_as_one() {
    let project = || {
        let mut fake = small();
        fake.link(r"src\atalho");
        fake
    };
    let counts = |fake: &mut Fake| {
        let page = quick(fake, SEARCH_LIMITS).quick_page("s");
        (page.visited, page.skipped)
    };
    assert_eq!(counts(&mut project()), (8, 1));
    let mut fake = project();
    // The inspection after the listing of `src`.
    let at = {
        let mut fake = project();
        let seen = Arc::new(AtomicUsize::new(0));
        for call in 0..60 {
            let seen = seen.clone();
            fake.before(call, move |fake| {
                let listed = r"list C:\p\src".to_owned();
                if fake.asked.last() == Some(&listed) {
                    seen.store(call, Ordering::SeqCst);
                }
            });
        }
        quick(&mut fake, SEARCH_LIMITS);
        seen.load(Ordering::SeqCst)
    };
    fake.before(at, |fake| fake.dir("src"));
    assert_eq!(counts(&mut fake), (3, 1));

    // One that reached a limit leaves the room it took to the next folder.
    let paths = ["a/1", "a/2", "a/3", "a/4", "a/5", "a/6", "b/7", "c"];
    for limits in [
        SearchLimits {
            entries: 8,
            ..SEARCH_LIMITS
        },
        SearchLimits {
            names: 8,
            ..SEARCH_LIMITS
        },
    ] {
        let mut fake = Fake::of(&paths);
        let job = quick(&mut fake, limits);
        assert_eq!(job.progress().reason, Some(reason::ENTRIES));
        assert_eq!(names(&job), ["a/1", "a/2", "a/3", "a/4", "a/5", "c"]);
        // In the middle of the listing of `a`: the root's ten questions come first.
        let mut fake = Fake::of(&paths);
        fake.before(10 + 4, |fake| fake.dir("a"));
        let job = quick(&mut fake, limits);
        assert_eq!(names(&job), ["b/7", "c"]);
        let progress = job.progress();
        assert_eq!((progress.visited, progress.skipped), (4, 1));
        assert_eq!(progress.reason, Some(reason::SKIPPED));
    }
}

/// A folder that fails in the middle of its listing gives none of its files, and counts as one
/// skipped entry.
#[test]
fn a_listing_that_fails_halfway_gives_nothing() {
    let mut fake = small();
    fake.fails_at = Some("z.ts".into());
    let job = quick(&mut fake, SEARCH_LIMITS);
    assert_eq!(names(&job), ["a.txt", "z.txt"]);
    assert!(!fake.asked.contains(&r"inspect C:\p\src\util".to_owned()));
    let progress = job.progress();
    assert_eq!((progress.visited, progress.skipped), (3, 1));
    let why = (progress.status, progress.reason);
    assert_eq!(why, (Status::Partial, Some(reason::SKIPPED)));
}

/// The walk gives the files as a list of their paths is sorted, over trees that look random, and
/// says where it cannot: where two folders side by side differ only in letter case.
#[test]
fn the_files_come_in_the_order_of_their_paths() {
    let mut dice = Dice(20);
    let (mut sorted, mut alike) = (0, 0);
    for _ in 0..300 {
        let paths = dice.paths(120);
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let job = quick(&mut Fake::of(&paths), SEARCH_LIMITS);
        let mut expected = paths.clone();
        expected.sort_by(|a, b| compare_names(a, b));
        let found = names(&job);
        if job.lock().1.list.in_order() {
            assert_eq!(found, expected);
            sorted += 1;
        } else {
            let folders = |paths: &[&str]| {
                let mut folders: Vec<String> = Vec::new();
                for path in paths {
                    let ends = path.match_indices('/').map(|(at, _)| path[..at].to_owned());
                    folders.extend(ends);
                }
                folders.sort();
                folders.dedup();
                folders
            };
            let folders = folders(&paths);
            let twins = folders.iter().enumerate().any(|(at, one)| {
                let mut others = folders[at + 1..].iter();
                others.any(|other| folded(one) == folded(other))
            });
            assert!(twins, "{found:?}");
            alike += 1;
        }
        let mut found = found;
        found.sort_by(|a, b| compare_names(a, b));
        assert_eq!(found, expected, "every file, once");
    }
    assert!(sorted > 20 && alike > 20, "{sorted} {alike}");
}

/// A folder that cannot answer for its entries gives the same list.
#[test]
fn entries_asked_by_their_path_give_the_same_list() {
    let mut dice = Dice(7);
    for _ in 0..20 {
        let paths = dice.paths(120);
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let held = quick(&mut Fake::of(&paths), SEARCH_LIMITS);
        let mut fake = Fake::of(&paths);
        fake.by_path = true;
        assert_eq!(listed(&quick(&mut fake, SEARCH_LIMITS)), listed(&held));
    }
}

/// A project of `entries` entries: a hundred folders, and files in them.
fn large(entries: usize) -> Fake {
    let mut fake = Fake::new();
    let files = entries - 100;
    for folder in 0..100 {
        let name = format!("folder{folder:02}");
        fake.dir(&name);
        let count = files / 100 + usize::from(folder < files % 100);
        fake.fill(&name, count, |file| format!("file{file:05}.txt"));
    }
    fake
}

/// The project may be as large as the one that the Explorer shows, and one entry more says that
/// something was left out.
#[test]
fn a_project_as_large_as_the_explorer_holds_is_whole() {
    let most = limits::TOTAL;
    let page = quick(&mut large(most), SEARCH_LIMITS).quick_page("file02999.txt");
    assert_eq!((page.status, page.visited), (Status::Complete, most));
    assert_eq!((page.total, page.items.len()), (most - 100, 0));
    let job = quick(&mut large(most + 1), SEARCH_LIMITS);
    let page = job.quick_page("file02998.txt");
    assert_eq!((page.status, page.visited), (Status::Partial, most));
    assert_eq!(job.progress().reason, Some(reason::ENTRIES));
    assert_eq!((page.total, page.items.len()), (most - 100, 99));
    // The names of so many entries may take as much as the Explorer holds of them.
    assert_eq!(SEARCH_LIMITS.names, limits::HELD_BYTES);
}

/// At a limit of the project no other folder lists, and what was counted is still given: the
/// files after the folder that reached it, and those of the folders above.
#[test]
fn a_limit_keeps_every_file_already_counted() {
    let paths = ["a/b/1", "a/b/2", "a/b/3", "a/c/4", "a/d", "e/5", "f"];
    // The root holds `a`, `e` and `f`; `a` holds `b`, `c` and `d`; then `b` lists.
    let of = |limits, link: Option<&str>| {
        let mut fake = Fake::of(&paths);
        if let Some(link) = link {
            fake.link(link);
        }
        let job = quick(&mut fake, limits);
        let progress = job.progress();
        assert_eq!(progress.status, Status::Partial);
        assert_eq!(progress.reason, Some(reason::ENTRIES));
        assert_eq!(progress.skipped, usize::from(link.is_some()));
        (names(&job), fake)
    };
    let entries = |entries| SearchLimits {
        entries,
        ..SEARCH_LIMITS
    };
    let (found, fake) = of(entries(8), None);
    assert_eq!(found, ["a/b/1", "a/b/2", "a/d", "f"]);
    assert!(!fake.asked.contains(&r"inspect C:\p\a\c".to_owned()));
    assert!(!fake.asked.contains(&r"inspect C:\p\e".to_owned()));
    // The same by the bytes of the names: `aef`, `bcd` and `12`.
    let bytes = SearchLimits {
        names: 8,
        ..SEARCH_LIMITS
    };
    assert_eq!(of(bytes, None).0, found);
    // A link among them is skipped, and the limit is the reason that is told.
    assert_eq!(of(entries(9), Some("g")).0, found);
    // With room for all of them the project is whole.
    for limits in [
        entries(11),
        SearchLimits {
            names: 11,
            ..SEARCH_LIMITS
        },
    ] {
        let job = quick(&mut Fake::of(&paths), limits);
        assert_eq!(job.progress().status, Status::Complete);
        assert_eq!(names(&job).len(), 7);
    }
}

/// A folder at the limit of depth is not listed, and counts as skipped.
#[test]
fn the_walk_goes_as_deep_as_the_explorer() {
    let deepest = "d/".repeat(limits::DEPTH - 1);
    let shown = format!("{deepest}shown.txt");
    let hidden = format!("{deepest}d/hidden.txt");
    let mut fake = Fake::of(&[shown.as_str(), hidden.as_str()]);
    let job = quick(&mut fake, SEARCH_LIMITS);
    assert_eq!(names(&job), [shown]);
    let progress = job.progress();
    assert_eq!((progress.status, progress.skipped), (Status::Partial, 1));
}

/// Once the job is let go the walk asks one thing more at the most, in the middle of a listing
/// too, and what it had found by then does not come back into the job.
#[test]
fn a_job_let_go_asks_nothing_more_and_stays_empty() {
    let whole = {
        let mut fake = small();
        quick(&mut fake, SEARCH_LIMITS);
        fake.calls
    };
    for question in 0..whole {
        let mut fake = small();
        let job = Arc::new(Job::quick(1, SEARCH_LIMITS, clock().0));
        let window = job.clone();
        fake.before(question, move |_| window.revoke_all());
        let chain = fake.chain(ROOT);
        job.run(&mut fake, Some((ROOT, &chain)));
        assert!(fake.calls <= question + 2, "{} {question}", fake.calls);
        assert_eq!(job.quick_page("a").total, 0, "{question}");
        assert_eq!(job.progress().status, Status::Running, "expired");
    }
}

/// Lets its job go when it is looked at for the last of `left` times. The walk looks before each
/// entry, the job's lock free.
struct LetsGo {
    job: Weak<QuickJob>,
    left: Arc<AtomicUsize>,
}

impl Clock for LetsGo {
    fn elapsed_ms(&self) -> u64 {
        if self.left.fetch_sub(1, Ordering::SeqCst) == 1
            && let Some(job) = self.job.upgrade()
        {
            job.revoke_all();
        }
        0
    }
}

/// The window lets a job go at any moment, also between two files of a folder that is listed
/// already, when some of them wait to be given.
#[test]
fn a_job_let_go_takes_nothing_back() {
    let mut fake = Fake::of(&["a.txt", "b.txt", "c.txt"]);
    let mut run = |left| {
        let left = Arc::new(AtomicUsize::new(left));
        let job = Arc::new_cyclic(|job| {
            let clock = LetsGo {
                job: job.clone(),
                left: left.clone(),
            };
            Job::quick(1, SEARCH_LIMITS, Box::new(clock))
        });
        let chain = fake.chain(ROOT);
        job.run(&mut fake, Some((ROOT, &chain)));
        (job, left.load(Ordering::SeqCst))
    };
    // Before the root, around its first inspection, after it opens, at each entry, around its
    // second inspection, before each file and around its last inspection.
    let looks = 1 + 2 + 1 + 3 + 2 + 3 + 2;
    // The last look comes with the job's lock held, where no one lets it go.
    let (_, left) = run(usize::MAX);
    assert_eq!(usize::MAX - left, looks + 1);
    for left in 1..=looks {
        let (job, _) = run(left);
        assert!(!job.current(), "{left}: the walk was over before");
        assert_eq!(job.lock().1.list.files(), 0, "{left}");
    }
}

/// The time is looked at before every step, in the middle of a listing too, and what was found
/// until then stays.
#[test]
fn the_time_ends_the_walk_at_any_entry() {
    let mut fake = Fake::new();
    fake.dir("a");
    fake.fill("a", 10, |file| format!("{file}.txt"));
    fake.fill("", 1000, |file| format!("{file:04}.txt"));
    let (clock, time) = clock();
    let job = Job::quick(1, SEARCH_LIMITS, clock);
    // Three inspections, one of them on the way, one opening, the end and two questions an entry in
    // the root; then `a`, as far as its tenth entry. The files of the root come before it.
    let question = (3 + 1 + 1 + 2 * 1001) + 2 + 2 * 9;
    fake.before(question, move |_| time.store(30_000, Ordering::SeqCst));
    let chain = fake.chain(ROOT);
    job.run(&mut fake, Some((ROOT, &chain)));
    assert_eq!(fake.calls, question + 1);
    let progress = job.progress();
    assert_eq!(progress.reason, Some(reason::TIME));
    assert_eq!((progress.status, progress.visited), (Status::Partial, 1010));
    assert_eq!(names(&job).len(), 1000);
}

/// What was found is in the window's reach before the walk asks about another folder, which can
/// take the disk long.
#[test]
fn what_was_found_is_given_before_a_folder_is_asked_about() {
    let mut fake = Fake::of(&["a.txt", "b.txt", "c/d.txt", "e/f.txt"]);
    let job = Arc::new(Job::quick(1, SEARCH_LIMITS, clock().0));
    let window = job.clone();
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_by_window = seen.clone();
    for call in 0..60 {
        let (window, seen) = (window.clone(), seen_by_window.clone());
        fake.before(call, move |fake| {
            let page = window.quick_page("txt");
            let at = (fake.asked.len(), page.total, page.visited);
            let mut seen = seen.lock().unwrap();
            if seen.last() != Some(&at) {
                seen.push(at);
            }
        });
    }
    let chain = fake.chain(ROOT);
    job.run(&mut fake, Some((ROOT, &chain)));
    // The root's three steps, then those of `c` with its two files given, then those of `e`, and
    // the root once more.
    let totals: Vec<(usize, usize)> = seen.lock().unwrap().iter().map(|at| (at.0, at.1)).collect();
    assert_eq!(
        totals,
        [
            (0, 0),
            (1, 0),
            (2, 0),
            (3, 2),
            (4, 2),
            (5, 2),
            (6, 3),
            (7, 3),
            (8, 3),
            (9, 4)
        ]
    );
    assert_eq!(job.quick_page("txt").total, 4);
}

/// Tells when it was looked at so many times.
struct Passes {
    looks: AtomicUsize,
    at: usize,
    passed: mpsc::Sender<&'static str>,
}

impl Clock for Passes {
    fn elapsed_ms(&self) -> u64 {
        if self.looks.fetch_add(1, Ordering::SeqCst) == self.at {
            let _ = self.passed.send("passed");
        }
        0
    }
}

/// Neither a listing of any length nor the files after it ask for a lock: the window holds it while
/// a thousand entries pass, and then half of them as files.
#[test]
fn a_folder_never_waits_for_the_window() {
    let mut fake = Fake::new();
    fake.fill("", 1000, |file| format!("file{file:04}.txt"));
    let (reached, at) = mpsc::channel();
    let clock = Passes {
        looks: AtomicUsize::new(0),
        at: 1500,
        passed: reached.clone(),
    };
    let job = Arc::new(Job::quick(1, SEARCH_LIMITS, Box::new(clock)));
    let (go, wait) = mpsc::channel::<()>();
    // After the first inspection and the opening.
    fake.before(3, move |_| {
        reached.send("listing").unwrap();
        wait.recv().unwrap();
    });
    let chain = fake.chain(ROOT);
    let walk = {
        let job = job.clone();
        std::thread::spawn(move || job.run(&mut fake, Some((ROOT, &chain))))
    };
    assert_eq!(at.recv_timeout(Duration::from_secs(20)), Ok("listing"));
    let held = job.lock();
    go.send(()).unwrap();
    let step = at.recv_timeout(Duration::from_secs(20));
    drop(held);
    walk.join().unwrap();
    assert_eq!(step, Ok("passed"));
    assert_eq!(names(&job).len(), 1000);
}

/// Putting the entries of one folder in order is a step of the walk that nothing ends early.
/// Run by itself, on the optimised build, as `measure_the_list_at_the_ceiling`.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_order_of_a_large_folder() {
    for files in [20_000, limits::TOTAL] {
        // As a disk lists them, and with each name far from the ones beside it.
        for step in [1, 7919] {
            let mut listing = Listing::default();
            for file in 0..files {
                let name = format!("Generated-{:08}.ts", file * step % files);
                let identity = FileId {
                    volume: 7,
                    index: file as u64,
                    created: 1000,
                };
                listing.push(&name, EntryKind::File, identity);
            }
            let start = std::time::Instant::now();
            listing.sort();
            let sorted = start.elapsed();
            assert!(!listing.alike());
            println!("{files} names, {step} apart: in order in {sorted:.1?}");
        }
    }
}
