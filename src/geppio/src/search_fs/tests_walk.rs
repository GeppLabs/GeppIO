//! The walk of both jobs on the real disk: what it asks the system, that a folder which cannot
//! answer for its entries gives the same list, folders swapped at every step of it, and, on demand,
//! what an entry and a folder cost.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use geppio_core::explorer::DirectoryStore;
use geppio_core::search::scan::{Clock, Job, SystemClock};
use geppio_core::search::{Filters, SEARCH_LIMITS, Status};

use super::tests::{Scratch, grant};
use super::*;
use crate::host_fs::asked::{note, noted};
use crate::host_fs::one_open_each;

fn inventory() -> QuickJob {
    Job::quick(1, SEARCH_LIMITS, Box::new(SystemClock::start()))
}

/// The files that the job lists, each with its chain: fewer than Quick Open shows, all with a
/// name that ends in `.txt`.
fn listed(job: &QuickJob) -> BTreeMap<String, String> {
    let page = job.quick_page(".txt");
    assert!(!page.truncated);
    assert_eq!(page.items.len(), page.total);
    let targets = page.items.iter().map(|(id, _)| job.quick_target(*id));
    let targets = targets.map(|target| target.expect("a file of the page"));
    targets.map(|target| (target.file, target.chain)).collect()
}

/// `run`, or `run` where no folder answers for its entries.
fn asked_by_path<T>(by_path: bool, run: impl FnOnce() -> T) -> T {
    if by_path { one_open_each(run) } else { run() }
}

#[test]
fn the_walk_inspects_each_folder_twice_and_asks_about_no_file() {
    let scratch = Scratch::new("asked");
    for file in ["a.txt", r"src\b.txt", r"src\util\c.txt", r"src\util\d.txt"] {
        scratch.write(file, "valor");
    }
    let (store, root) = grant(&scratch);
    let job = inventory();
    note();
    run_inventory(&job, &store, root);
    let asked = noted();
    assert_eq!(listed(&job).len(), 4);
    let files = asked.iter().filter(|path| path.ends_with(".txt"));
    assert_eq!(files.count(), 0, "{asked:?}");
    // The last step of an inspection resolves the path, which is noted with a `\` at its end.
    for folder in ["src", r"src\util"] {
        let resolved = format!(r"{}\{folder}\", scratch.text());
        let inspections = asked.iter().filter(|path| **path == resolved).count();
        assert_eq!(inspections, 2, "{folder}");
    }
}

/// The chain of a file is written from what its folder answered: the one that an inspection of its
/// path gives. A folder that cannot answer, whose entries are opened one by one, gives the same
/// list and leaves the same out.
#[test]
fn both_ways_of_listing_give_the_same_files() {
    let mut scratch = Scratch::new("ways");
    for file in [
        "a.txt",
        "B.txt",
        "c-1.txt",
        r"c\d.txt",
        r"c\e\f.txt",
        r"node_modules\g.txt",
        r".git\h.txt",
        "i.txt",
    ] {
        scratch.write(file, "valor");
    }
    assert!(scratch.mklink("/J", "j", "c"));
    assert!(scratch.mklink("/H", "k.txt", "i.txt"));
    scratch.write("l.txt", "valor");
    let _denied = crate::testkit::Denied::new(&scratch.path("l.txt"));
    let (store, root) = grant(&scratch);
    let run = |by_path| {
        let job = inventory();
        asked_by_path(by_path, || run_inventory(&job, &store, root));
        let progress = job.progress();
        assert_eq!(progress.status, Status::Partial);
        (listed(&job), progress.visited, progress.skipped)
    };
    let held = run(false);
    let names: Vec<&str> = held.0.keys().map(String::as_str).collect();
    let expected = ["B.txt", "a.txt", "c-1.txt", "c/d.txt", "c/e/f.txt"];
    assert_eq!(names, expected);
    for (file, chain) in &held.0 {
        let path = scratch.path(&file.replace('/', r"\"));
        assert_eq!(file_chain(path.to_str().unwrap()).as_ref(), Ok(chain));
    }
    // The junction, both names of a file and the one that nobody may open.
    assert_eq!((held.1, held.2), (11, 4));
    assert_eq!(run(true), held);
}

/// The host, where another program acts before one of the questions that the walk asks.
struct Raced<'a> {
    question: usize,
    asked: usize,
    act: &'a dyn Fn(),
}

impl Raced<'_> {
    fn host(&mut self) -> HostScanFs {
        if self.asked == self.question {
            (self.act)();
        }
        self.asked += 1;
        HostScanFs
    }
}

impl ScanFs for Raced<'_> {
    type Dir = HostDir;
    type Witness = Witness;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        self.host().inspect(path, expect)
    }
    fn open_dir(&mut self, path: &str, chain: &str) -> Result<HostDir, Halt> {
        self.host().open_dir(path, chain)
    }
    fn next_entry(&mut self, dir: &mut HostDir) -> Option<Result<Entry, Halt>> {
        self.host().next_entry(dir)
    }
    fn lstat_entry(&mut self, dir: &mut HostDir, path: &str) -> Result<Option<Stat>, Halt> {
        self.host().lstat_entry(dir, path)
    }
    fn read(
        &mut self,
        path: &str,
        chain: &str,
        control: &mut dyn ReadControl,
    ) -> Result<(String, Witness), Halt> {
        self.host().read(path, chain, control)
    }
}

/// Two folders that take turns at one place of the project.
struct Turns {
    place: PathBuf,
    other: PathBuf,
    aside: PathBuf,
}

impl Turns {
    /// Puts the other folder in the place. The system refuses while something in the one that is
    /// there is open, and then nothing changes. Twice is the same as never.
    fn turn(&self) -> bool {
        let gone = std::fs::rename(&self.place, &self.aside).is_ok();
        if gone {
            renamed(&self.other, &self.place);
            renamed(&self.aside, &self.other);
        }
        gone
    }

    /// The same with no walk under way.
    fn turn_at_rest(&self) {
        renamed(&self.place, &self.aside);
        renamed(&self.other, &self.place);
        renamed(&self.aside, &self.other);
    }
}

/// Renames a folder that no walk has open: another program of the machine may, for a moment.
fn renamed(from: &Path, to: &Path) {
    let start = Instant::now();
    while let Err(error) = std::fs::rename(from, to) {
        assert!(
            start.elapsed().as_secs() < 10,
            "{from:?} to {to:?}: {error}"
        );
        std::thread::yield_now();
    }
}

/// Every file below the root with its chain, and what it holds.
fn files(scratch: &Scratch) -> BTreeMap<(String, String), String> {
    let mut found = BTreeMap::new();
    let mut folders = vec![scratch.root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let below = path.strip_prefix(&scratch.root).unwrap();
            let file = below.to_str().unwrap().replace('\\', "/");
            let chain = file_chain(path.to_str().unwrap()).unwrap();
            found.insert((file, chain), std::fs::read_to_string(&path).unwrap());
        }
    }
    found
}

/// Before each question of the walk, one after the other, another folder with files of the same
/// names, and one more, takes the place of one. Whatever is found was, or is, a file where its
/// chain says, with the text of that file: never one of the new folder's under the chain of the old
/// one, or the other way round.
#[test]
fn a_folder_swapped_at_any_step_never_mixes_with_the_one_listed() {
    let scratch = Scratch::new("swapped");
    let outside = Scratch::new("swapped-outside");
    for file in ["a.txt", r"src\b.txt", r"src\c\d.txt", r"src\e.txt", "z.txt"] {
        scratch.write(file, "valor");
    }
    outside.write(r"other\src\b.txt", "valor novo");
    outside.write(r"other\src\e.txt", "valor novo");
    outside.write(r"other\src\novo.txt", "valor novo");
    outside.write(r"other\c\d.txt", "valor novo");
    outside.write(r"other\c\novo.txt", "valor novo");
    let (store, root) = grant(&scratch);
    let (folder, chain) = root_of(&store, root).unwrap();
    // How each of the walks ended: with the new folder, without either, with the old one.
    let mut ends = [0; 3];
    for (place, other) in [("src", r"other\src"), (r"src\c", r"other\c")] {
        let turns = Turns {
            place: scratch.path(place),
            other: outside.path(other),
            aside: outside.path("aside"),
        };
        let mut known = files(&scratch);
        turns.turn_at_rest();
        known.extend(files(&scratch));
        turns.turn_at_rest();
        for (by_path, search) in [(false, false), (true, false), (false, true)] {
            for question in 0.. {
                let turned = std::cell::Cell::new(false);
                let act = || turned.set(turns.turn());
                let mut fs = Raced {
                    question,
                    asked: 0,
                    act: &act,
                };
                let found = asked_by_path(by_path, || {
                    let root = Some((folder.as_str(), chain.as_str()));
                    if search {
                        let clock = Box::new(SystemClock::start());
                        let filters = Filters::default();
                        let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock);
                        let job: SearchJob = job.unwrap();
                        job.run(&mut fs, root);
                        let hits = job.batch(0).items.into_iter();
                        let hits = hits.map(|found| {
                            let (_, target) = job.target(found.id).unwrap();
                            let file = (found.file, target.1.clone());
                            assert_eq!(known.get(&file), Some(&found.snippet));
                            file
                        });
                        hits.collect::<BTreeMap<_, _>>()
                    } else {
                        let job = inventory();
                        job.run(&mut fs, root);
                        listed(&job)
                    }
                });
                let whole = fs.asked <= question;
                if turned.get() {
                    turns.turn_at_rest();
                }
                for (file, chain) in &found {
                    let file = (file.clone(), chain.clone());
                    assert!(known.contains_key(&file), "{question} of {place}: {file:?}");
                }
                if whole {
                    assert_eq!(found.len(), 5, "the control: nothing happened");
                    break;
                }
                let prefix = format!("{}/", place.replace('\\', "/"));
                let mut within = found.keys().filter(|file| file.starts_with(&prefix));
                let end = match within.next() {
                    None => 1,
                    Some(_) if found.keys().any(|file| file.ends_with("novo.txt")) => 0,
                    Some(_) => 2,
                };
                ends[end] += 1;
            }
        }
    }
    assert!(ends.iter().all(|end| *end > 0), "{ends:?}");
}

/// Prints what the walk takes, on a machine at rest: run by itself, by its name, among the tests
/// that are ignored.
#[test]
#[ignore = "a measurement: writes 40,000 files and prints numbers"]
fn measure_the_walk() {
    for (folders, each) in [(1, 20_000), (100, 100), (2_000, 5)] {
        let scratch = Scratch::new("measure");
        for folder in 0..folders {
            let folder = scratch.path(&format!("folder{folder:04}"));
            std::fs::create_dir(&folder).unwrap();
            for file in 0..each {
                std::fs::write(folder.join(format!("generated-{file:08}.txt")), "").unwrap();
            }
        }
        let (store, root) = grant(&scratch);
        for by_path in [false, true] {
            let mut times: Vec<f64> = (0..5)
                .map(|_| {
                    let job = inventory();
                    let start = Instant::now();
                    asked_by_path(by_path, || run_inventory(&job, &store, root));
                    let time = start.elapsed().as_secs_f64() * 1e3;
                    assert_eq!(job.quick_page("x").total, folders * each);
                    time
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "{folders} folders of {each} files, by path {by_path}: {:.1} ms, worst {:.1} ms; {:.1} us an entry",
                times[2],
                times[4],
                times[2] * 1e3 / (folders * (each + 1)) as f64
            );
        }
        // Beside them, a question about one file through its whole path.
        let file = scratch.path(r"folder0000\generated-00000000.txt");
        let start = Instant::now();
        for _ in 0..1000 {
            file_chain(file.to_str().unwrap()).unwrap();
        }
        println!(
            "an inspection of a file: {:.1} us",
            start.elapsed().as_secs_f64() * 1e3
        );
    }
}

/// A clock on which no job is ever late.
struct Unhurried;

impl Clock for Unhurried {
    fn elapsed_ms(&self) -> u64 {
        0
    }
}

/// The same of a project of this machine, whose folder `GEPPIO_MEASURE_FOLDER` names.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_walk_of_a_project() {
    let Ok(folder) = std::env::var("GEPPIO_MEASURE_FOLDER") else {
        return println!("GEPPIO_MEASURE_FOLDER names no folder");
    };
    let mut store = DirectoryStore::new();
    let selected = store.select(&folder, &mut HostFs);
    let root = selected.expect("a folder that can be a project").id;
    let store = store.root_grant();
    for _ in 0..3 {
        let job = Job::quick(1, SEARCH_LIMITS, Box::new(Unhurried));
        let start = Instant::now();
        run_inventory(&job, &store, root);
        let time = start.elapsed().as_secs_f64();
        let page = job.quick_page("nothing at all");
        println!(
            "{:.2} s, {:.1} us an item: {:?}, {} items, {} of them files, {} skipped",
            time,
            time * 1e6 / page.visited.max(1) as f64,
            page.status,
            page.visited,
            page.total,
            page.skipped
        );
    }
}
