//! The reads of a search on the real disk: what has the name of a listed file by the time it is
//! read, a file that changes meanwhile, a folder replaced while a reader has it open and after,
//! what is asked of the system, a cancel, that every way of reading gives the same matches, and,
//! on demand, what a file costs.

use std::cell::RefCell;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use geppio_core::explorer::DirectoryStore;
use geppio_core::search::scan::{Clock, Job, SearchMatch};
use geppio_core::search::{Filters, SEARCH_LIMITS, SearchLimits, Status, reason};

use super::tests::{Scratch, grant};
use super::tests_walk::{Raced, renamed};
use super::*;
use crate::host_fs::asked::{note, noted, record};

/// Where a test does what another program may while a file is read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Moment {
    /// Its folder was inspected and it said what it is, by its path; it is not open yet.
    Asked,
    /// Its content was read, and the last question about it comes.
    Read,
}

type Planned = (Moment, Box<dyn FnOnce()>);

thread_local! {
    /// What [`meanwhile`] runs on this thread, once, and when.
    static MEANWHILE: RefCell<Option<Planned>> = const { RefCell::new(None) };
}

pub(super) fn meanwhile(moment: Moment) {
    let planned = MEANWHILE.with_borrow_mut(|act| act.take_if(|(when, _)| *when == moment));
    if let Some((_, run)) = planned {
        run();
    }
}

/// A clock that goes on only when the test says so.
#[derive(Clone, Default)]
struct Hand(Arc<AtomicU64>);

impl Clock for Hand {
    fn elapsed_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The project's folder and its chain.
fn project(scratch: &Scratch) -> (String, String) {
    let (store, root) = grant(scratch);
    root_of(&store, root).expect("the folder of a project")
}

fn new_job(query: &str, clock: impl Clock + 'static) -> SearchJob {
    within(SEARCH_LIMITS, query, clock)
}

/// A search with other limits than the application's.
fn within(limits: SearchLimits, query: &str, clock: impl Clock + 'static) -> SearchJob {
    let job = Job::search(1, query, false, Filters::default(), limits, Box::new(clock));
    job.expect("a valid search")
}

/// Runs a search with a reader for each of `acts`, which does before each of its questions what
/// another program may. With `by_path` no folder answers for its entries or opens its files.
fn run<A: FnMut(Option<&str>) + Send>(
    job: &SearchJob,
    (folder, chain): &(String, String),
    by_path: bool,
    acts: impl IntoIterator<Item = A>,
) {
    let readers = acts.into_iter().map(|act| Raced {
        by_path,
        record: record(),
        act,
    });
    let mut walk = Raced {
        by_path,
        record: record(),
        act: |_: Option<&str>| {},
    };
    job.run(&mut walk, readers.collect(), Some((folder, chain)));
}

/// Every match with its file as the job keeps it.
fn matches(job: &SearchJob) -> Vec<(SearchMatch, Target)> {
    let mut matches = Vec::new();
    loop {
        let page = job.batch(matches.len());
        let ids = page.items.iter().map(|found| job.target(found.id));
        matches.extend(ids.map(|found| found.expect("a match of the job")));
        if !page.more {
            return matches;
        }
    }
}

/// The files with a match, how many were read and how many skipped.
fn outcome(job: &SearchJob) -> (Vec<String>, usize, usize) {
    let mut files: Vec<String> = matches(job).into_iter().map(|(m, _)| m.file).collect();
    files.dedup();
    let page = job.batch(0);
    (files, page.files, page.skipped)
}

/// Another program puts something else where a listed file is, before it is read: a file with the
/// same name, the same file with one more name, a link, a folder, or nothing. None of it is read,
/// and the file is skipped and counted, whichever way it would be opened. A link to a file needs a
/// right that a person may not have: the test says when it did not check one.
#[test]
fn what_took_the_place_of_a_listed_file_is_not_read() {
    type Put = fn(&mut Scratch);
    const PLACE: &str = "b.txt";
    let puts: [(&str, Put); 6] = [
        ("a link to a file", |scratch| {
            std::fs::remove_file(scratch.path(PLACE)).unwrap();
            let link = scratch.path(PLACE);
            if std::os::windows::fs::symlink_file(scratch.path("a.txt"), link).is_err() {
                // Past the capture of the tests' output, so it shows although the test passes.
                let _ = writeln!(
                    std::io::stderr(),
                    "a link to a file was not checked (no right to make one here)"
                );
            }
        }),
        ("another file", |scratch| {
            std::fs::remove_file(scratch.path(PLACE)).unwrap();
            scratch.write(PLACE, "outro valor");
        }),
        ("one more name", |scratch| {
            assert!(scratch.mklink("/H", "outro", PLACE));
        }),
        ("a junction", |scratch| {
            std::fs::remove_file(scratch.path(PLACE)).unwrap();
            assert!(scratch.mklink("/J", PLACE, "pasta"));
        }),
        ("a folder", |scratch| {
            std::fs::remove_file(scratch.path(PLACE)).unwrap();
            std::fs::create_dir(scratch.path(PLACE)).unwrap();
        }),
        ("nothing", |scratch| {
            std::fs::remove_file(scratch.path(PLACE)).unwrap();
        }),
    ];
    for by_path in [false, true] {
        for (what, put) in puts {
            let mut scratch = Scratch::new("put");
            for file in ["a.txt", PLACE, "c.txt", r"pasta\d.txt"] {
                scratch.write(file, "valor");
            }
            let project = project(&scratch);
            let job = new_job("valor", Hand::default());
            let act = |file: Option<&str>| {
                if file == Some(PLACE) {
                    put(&mut scratch);
                }
            };
            run(&job, &project, by_path, [act]);
            let left = ["a.txt", "c.txt", "pasta/d.txt"].map(str::to_owned);
            let expected = (left.to_vec(), 3, 1);
            assert_eq!(outcome(&job), expected, "{what}, by path {by_path}");
        }
    }
}

/// What an open file says of itself decides whether it is read, whatever its folder said: that it
/// is the one that was listed, with that one name, a plain file kept here and not too large.
#[test]
fn a_file_is_read_by_what_it_says_of_itself() {
    type Change = fn(&mut geppio_platform::Status);
    let scratch = Scratch::new("says");
    scratch.write("a.txt", "valor");
    let path = verbatim(scratch.path("a.txt").to_str().unwrap()).unwrap();
    let status = geppio_platform::file_status(&path).unwrap().unwrap();
    let listed = file_id(status.stamp.identity);
    assert!(readable(&status, listed, 5));
    let changes: [(&str, Change); 8] = [
        ("another file", |says| says.stamp.identity.file_index ^= 1),
        ("two names", |says| says.stamp.identity.links = 2),
        ("larger", |says| says.size = 6),
        ("a folder", |says| {
            says.stamp.attributes |= geppio_platform::DIRECTORY;
        }),
        ("a link", |says| {
            says.stamp.attributes |= geppio_platform::REPARSE_POINT;
        }),
        ("offline", |says| says.stamp.attributes |= 0x1000),
        ("brought back when opened", |says| {
            says.stamp.attributes |= 0x0004_0000;
        }),
        ("brought back when read", |says| {
            says.stamp.attributes |= 0x0040_0000;
        }),
    ];
    for (what, change) in changes {
        let mut says = status;
        change(&mut says);
        assert!(!readable(&says, listed, 5), "{what}");
    }
}

/// Where files are opened by their paths, the folder of each is inspected first. One that is kept
/// elsewhere is refused by what the object says, before an inspection resolves its path.
#[test]
fn a_file_kept_elsewhere_is_refused_before_its_path_is_resolved() {
    let scratch = Scratch::new("elsewhere");
    scratch.write(r"src\a.txt", "valor");
    scratch.write(r"src\b.txt", "valor");
    let offline = std::process::Command::new("cmd")
        .args(["/c", "attrib", "+O"])
        .arg(scratch.path(r"src\a.txt"))
        .status();
    assert!(offline.unwrap().success());
    let project = project(&scratch);
    let job = new_job("valor", Hand::default());
    note();
    run(&job, &project, true, [|_: Option<&str>| {}]);
    let asked = noted();
    assert_eq!(outcome(&job), (vec!["src/b.txt".to_owned()], 1, 1));
    // The last step of an inspection resolves the path, which is noted with a `\` at its end.
    let resolved = |path| {
        let path = format!(r"{}\{path}\", scratch.text());
        asked.iter().filter(|asked| **asked == path).count()
    };
    assert_eq!(resolved(r"src\a.txt"), 0);
    assert_eq!(resolved(r"src\b.txt"), 3);
    // Twice by the walk, once by the reader when it came to the folder, and once for each file.
    assert_eq!(resolved("src"), 2 + 1 + 2);
}

/// A search that the person cancels ends with the files that its readers are at: each of those is
/// read, no other is, and what was found stays.
#[test]
fn a_canceled_search_keeps_what_it_read() {
    const AT: usize = 10;
    let scratch = Scratch::new("cancel");
    for file in 0..40 {
        scratch.write(&format!(r"{}\{file:02}.txt", file % 4), "valor");
    }
    let project = project(&scratch);
    for readers in [1, 4] {
        let job = new_job("valor", Hand::default());
        let begun = AtomicUsize::new(0);
        let act = |file: Option<&str>| {
            if file.is_none() {
                return;
            }
            // One that comes to a file after the cancel began waits for it to be done.
            match begun.fetch_add(1, Ordering::SeqCst) + 1 {
                AT => job.cancel(),
                at if at > AT => {
                    let start = Instant::now();
                    while job.running().is_ok() {
                        assert!(start.elapsed().as_secs() < 60, "nobody canceled");
                        std::thread::yield_now();
                    }
                }
                _ => {}
            }
        };
        run(&job, &project, false, vec![act; readers]);
        let page = job.batch(0);
        let how = (page.status, page.reason);
        assert_eq!(how, (Status::Canceled, Some(reason::CANCELED)));
        let begun = begun.into_inner();
        assert!((AT..AT + readers).contains(&begun), "{readers}: {begun}");
        assert_eq!((page.files, page.found), (begun, begun), "{readers}");
    }
}

/// While a reader has a folder open no other program renames the ones above it. Once it was held for
/// its time the reader lets it go, and before it opens again another program may.
#[test]
fn a_folder_above_can_be_renamed_once_the_reader_let_go() {
    let scratch = Scratch::new("above");
    let outside = Scratch::new("above-outside");
    for name in ["a", "b", "c"] {
        scratch.write(&format!(r"above\in\{name}.txt"), "valor");
    }
    let project = project(&scratch);
    let clock = Hand::default();
    let job = new_job("valor", clock.clone());
    let (above, aside) = (scratch.path("above"), outside.path("aside"));
    let (mut held, mut let_go) = (false, false);
    let act = |file: Option<&str>| match file {
        Some("b.txt") => {
            held = std::fs::rename(&above, &aside).is_err();
            clock.0.store(1_000, Ordering::SeqCst);
        }
        // The question before the folder opens again.
        None if held && !let_go => {
            renamed(&above, &aside);
            renamed(&aside, &above);
            let_go = true;
        }
        _ => {}
    };
    run(&job, &project, false, [act]);
    assert_eq!((held, let_go), (true, true));
    assert_eq!(outcome(&job).1, 3, "it reads the rest after it");
}

/// The time of the last change of the file at `path`.
fn change_time(path: &Path) -> u64 {
    let path = verbatim(path.to_str().expect("a Unicode path")).expect("a drive path");
    let stamp = geppio_platform::file_stamp(&path).expect("a file");
    stamp.change_time
}

/// Another program changes a file while it is read: what was read of it is not used. To look at it
/// is no change.
#[test]
fn a_file_that_changes_while_it_is_read_is_skipped() {
    type Act = fn(&Path);
    let acts: [(&str, Act, bool); 7] = [
        ("read", |path| drop(std::fs::read(path).unwrap()), true),
        (
            "written again, of the same size",
            |path| std::fs::write(path, "VALOR").unwrap(),
            false,
        ),
        (
            "larger",
            |path| std::fs::write(path, "valores").unwrap(),
            false,
        ),
        (
            "renamed",
            |path| std::fs::rename(path, path.with_extension("old")).unwrap(),
            false,
        ),
        (
            "with one more name",
            |path| std::fs::hard_link(path, path.with_extension("old")).unwrap(),
            false,
        ),
        (
            "saved by another file in its place",
            |path| {
                let new = path.with_extension("new");
                std::fs::write(&new, "valor").unwrap();
                std::fs::rename(new, path).unwrap();
            },
            false,
        ),
        ("deleted", |path| std::fs::remove_file(path).unwrap(), false),
    ];
    for by_path in [false, true] {
        for (what, act, stays) in acts {
            let scratch = Scratch::new("meanwhile");
            let outside = Scratch::new("meanwhile-outside");
            for file in ["a.txt", "b.txt", "c.txt"] {
                scratch.write(file, "valor");
            }
            let path = scratch.path("b.txt");
            // The clock of the changes goes in steps: a later one has another time.
            let (before, start) = (change_time(&path), Instant::now());
            loop {
                outside.write("now", "");
                if change_time(&outside.path("now")) > before {
                    break;
                }
                assert!(start.elapsed().as_secs() < 10, "the clock stands still");
            }
            let project = project(&scratch);
            let job = new_job("valor", Hand::default());
            let act = move |file: Option<&str>| {
                if file == Some("b.txt") {
                    let path = path.clone();
                    MEANWHILE.set(Some((Moment::Read, Box::new(move || act(&path)))));
                }
            };
            run(&job, &project, by_path, [act]);
            let mut left = vec!["a.txt".to_owned(), "b.txt".to_owned(), "c.txt".to_owned()];
            if !stays {
                left.remove(1);
            }
            let expected = (left.clone(), left.len(), 3 - left.len());
            assert_eq!(outcome(&job), expected, "{what}, by path {by_path}");
        }
    }
}

#[test]
fn a_file_over_the_limit_or_kept_by_another_program_is_skipped() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let scratch = Scratch::new("limit");
    // Less than what the reading of a text refuses by itself, once the whole file is in memory.
    let limits = SearchLimits {
        file_bytes: 100,
        ..SEARCH_LIMITS
    };
    scratch.write("a.txt", &format!("valor{}", " ".repeat(95)));
    scratch.write("b.txt", &format!("valor{}", " ".repeat(96)));
    scratch.write("c.txt", "");
    scratch.write("d.txt", "valor");
    let alone = std::fs::File::options()
        .read(true)
        .share_mode(0)
        .open(scratch.path("d.txt"));
    let _kept = alone.unwrap();
    let project = project(&scratch);
    for by_path in [false, true] {
        let job = within(limits, "valor", Hand::default());
        run(&job, &project, by_path, [|_: Option<&str>| {}]);
        let expected = (vec!["a.txt".to_owned()], 2, 2);
        assert_eq!(outcome(&job), expected, "by path {by_path}");
    }
}

/// While a reader has a folder open, another program renames it and puts another one in its place,
/// or a link that leads to it: the files that are read are those of the folder that was listed.
/// Once the reader let it go, its path does not lead to it as it did, and the files that are left
/// are skipped. Where files are opened by their paths, that comes with the next file.
#[test]
fn a_folder_replaced_while_its_files_are_read_gives_none_of_the_other() {
    for (by_path, read, linked) in [
        (false, 3, false),
        (false, 3, true),
        (true, 1, false),
        (true, 1, true),
    ] {
        let what = format!("by path {by_path}, linked {linked}");
        let mut scratch = Scratch::new("held");
        let outside = Scratch::new("held-outside");
        for name in ["a", "b", "c", "d", "e"] {
            scratch.write(&format!(r"src\{name}.txt"), "valor");
            outside.write(&format!(r"src\{name}.txt"), "outro valor");
        }
        let project = project(&scratch);
        let clock = Hand::default();
        let job = new_job("valor", clock.clone());
        let act = |file: Option<&str>| match file {
            Some("b.txt") => {
                let aside = outside.path("aside");
                renamed(&scratch.path("src"), &aside);
                if linked {
                    assert!(scratch.mklink("/J", "src", aside.to_str().unwrap()));
                } else {
                    renamed(&outside.path("src"), &scratch.path("src"));
                }
            }
            Some("c.txt") => clock.0.store(1_000, Ordering::SeqCst),
            _ => {}
        };
        run(&job, &project, by_path, [act]);
        let (files, counted, skipped) = outcome(&job);
        let expected = (read, read, 5 - read);
        assert_eq!((files.len(), counted, skipped), expected, "{what}");
        assert!(
            matches(&job)
                .iter()
                .all(|(found, _)| found.snippet == "valor")
        );
        let now = std::fs::read_to_string(scratch.path(r"src\a.txt")).unwrap();
        let there = if linked { "valor" } else { "outro valor" };
        assert_eq!(now, there, "the control: what took the place, {what}");
    }
}

/// Where a file is read by its path, a link that takes the place of its folder once the folder was
/// inspected leads to the same file, which says the same of itself: only the path tells.
#[test]
fn a_path_that_comes_to_lead_through_a_link_is_not_read() {
    for replaced in [false, true] {
        let scratch = Scratch::new("leads");
        let outside = Scratch::new("leads-outside");
        for name in ["a", "b"] {
            scratch.write(&format!(r"src\{name}.txt"), "valor");
        }
        let project = project(&scratch);
        let job = new_job("valor", Hand::default());
        let (src, aside) = (scratch.path("src"), outside.path("aside"));
        let scratch = Arc::new(Mutex::new(scratch));
        let act = |file: Option<&str>| {
            if file == Some("a.txt") && replaced {
                let (scratch, src, aside) = (scratch.clone(), src.clone(), aside.clone());
                let swap = move || {
                    renamed(&src, &aside);
                    let mut scratch = scratch.lock().unwrap();
                    assert!(scratch.mklink("/J", "src", aside.to_str().unwrap()));
                };
                MEANWHILE.set(Some((Moment::Asked, Box::new(swap))));
            }
        };
        run(&job, &project, true, [act]);
        let (files, counted, skipped) = outcome(&job);
        let read = if replaced { 0 } else { 2 };
        assert_eq!((files.len(), counted, skipped), (read, read, 2 - read));
        let now = std::fs::read_to_string(src.join("a.txt")).unwrap();
        assert_eq!(now, "valor", "the control: the path leads to the file");
        assert_eq!(aside.exists(), replaced, "the control: through a link");
    }
}

/// No read inspects a file through its path. A folder is inspected twice for its listing, and once
/// more where a reader has files to read in it. What the platform crate asks by a path of its own is
/// not noted here: the listing opens the first ordinary entry of a folder so, to compare its two
/// ways of asking.
#[test]
fn no_read_asks_for_a_file_by_its_path() {
    let scratch = Scratch::new("asked-reads");
    for file in [
        "a.txt",
        r"src\b.txt",
        r"src\c.txt",
        r"src\util\d.txt",
        r"vazia\sub\e.txt",
    ] {
        scratch.write(file, "valor");
    }
    let project = project(&scratch);
    let job = new_job("valor", Hand::default());
    note();
    run(&job, &project, false, [|_: Option<&str>| {}; 2]);
    let asked = noted();
    assert_eq!(job.batch(0).files, 5);
    let files = asked.iter().filter(|path| path.contains(".txt"));
    assert_eq!(files.count(), 0, "{asked:?}");
    // The last step of an inspection resolves the path, which is noted with a `\` at its end.
    for (folder, expected) in [
        ("src", 3),
        (r"src\util", 3),
        ("vazia", 2),
        (r"vazia\sub", 3),
    ] {
        let resolved = format!(r"{}\{folder}\", scratch.text());
        let inspections = asked.iter().filter(|path| **path == resolved).count();
        assert_eq!(inspections, expected, "{folder}");
    }
}

/// Folders of more files than a reader takes at a time give the same matches, in the order of the
/// walk and each with the same chain and witness, through any number of readers and by either way
/// of opening.
#[test]
fn every_way_of_reading_gives_the_same_matches() {
    let scratch = Scratch::new("same");
    let mut expected = Vec::new();
    for folder in 0..4 {
        for file in 0..90 {
            let name = format!("{folder}/{file:02}.txt");
            let text = ["nada", "um valor", "valor\ne valor"][file % 3];
            scratch.write(&name.replace('/', r"\"), text);
            expected.extend(std::iter::repeat_n(name, file % 3));
        }
    }
    let project = project(&scratch);
    let found = |by_path, readers| {
        let job = new_job("valor", Hand::default());
        run(&job, &project, by_path, vec![|_: Option<&str>| {}; readers]);
        assert_eq!(job.batch(0).files, 360);
        matches(&job)
    };
    let one = found(false, 1);
    let files: Vec<&str> = one.iter().map(|(found, _)| found.file.as_str()).collect();
    assert_eq!(files, expected);
    for (by_path, readers) in [(false, 2), (false, 4), (true, 3)] {
        let more = found(by_path, readers);
        assert!(more == one, "by path {by_path}, {readers} readers");
    }
}

/// A clock on which no job is ever late: it starts again before.
struct Again(Instant);

impl Clock for Again {
    fn elapsed_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64 % (SEARCH_LIMITS.deadline_ms / 2)
    }
}

/// Prints what a search that finds nothing takes in the project, with one, two and four readers.
fn measure(what: &str, project: &(String, String), by_path: bool) {
    let root = Some((project.0.as_str(), project.1.as_str()));
    for readers in [1, 2, 4] {
        let mut runs: Vec<(f64, usize, usize)> = (0..3)
            .map(|_| {
                let job = new_job("nothing at all that is there", Again(Instant::now()));
                let start = Instant::now();
                if by_path {
                    run(&job, project, true, vec![|_: Option<&str>| {}; readers]);
                } else {
                    job.run(&mut HostScanFs, vec![HostScanFs; readers], root);
                }
                let time = start.elapsed().as_secs_f64();
                let page = job.batch(0);
                (time, page.files, page.skipped)
            })
            .collect();
        runs.sort_by(|one, other| one.0.total_cmp(&other.0));
        let (time, files, skipped) = runs[1];
        println!(
            "{what}, by path {by_path}, {readers} readers: {time:.2} s ({:.2} to {:.2}), {:.1} us a file; {files} files, {skipped} skipped",
            runs[0].0,
            runs[2].0,
            time * 1e6 / files.max(1) as f64,
        );
    }
}

/// Prints what a search takes, on a machine at rest: run by itself, by its name, among the tests
/// that are ignored.
#[test]
#[ignore = "a measurement: writes 100,000 files and prints numbers"]
fn measure_the_search() {
    let text = "uma linha de texto comum\n".repeat(200);
    for (folders, each, by_path) in [(100, 1_000, false), (20, 100, false), (20, 100, true)] {
        let scratch = Scratch::new("measure-reads");
        for folder in 0..folders {
            let folder = scratch.path(&format!("folder{folder:03}"));
            std::fs::create_dir(&folder).unwrap();
            for file in 0..each {
                std::fs::write(folder.join(format!("file{file:04}.txt")), &text[..4_096]).unwrap();
            }
        }
        let what = format!("{folders} folders of {each} files of 4 KB");
        measure(&what, &project(&scratch), by_path);
    }
}

/// The same of a project of this machine, whose folder `GEPPIO_MEASURE_FOLDER` names.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_search_of_a_project() {
    let Ok(folder) = std::env::var("GEPPIO_MEASURE_FOLDER") else {
        return println!("GEPPIO_MEASURE_FOLDER names no folder");
    };
    let mut store = DirectoryStore::new();
    let selected = store.select(&folder, &mut HostFs);
    let root = selected.expect("a folder that can be a project").id;
    let project = root_of(&store.root_grant(), root).expect("its folder");
    measure("the project", &project, false);
}
