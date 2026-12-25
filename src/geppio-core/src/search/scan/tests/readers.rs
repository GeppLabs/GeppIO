//! The reads of a search over the project in memory: that any number of readers gives what one
//! does, how each holds its folder, and that nobody is left or waits when one stops or fails. A test
//! with more than one reader has a limit of time ([`in_time`]).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak, mpsc};
use std::time::{Duration, Instant};

use super::super::readers::{BLOCK, HOLD_MS};
use super::super::*;
use super::fake::{Dice, Fake, LATE, Open, ROOT, Share, clock, in_time, run};
use crate::search::{Filters, Msg, SEARCH_LIMITS, SearchLimits};

/// A reader that does something of the test's before each file, while the others go on.
struct Hooked<H> {
    share: Share,
    before: H,
}

impl<H> ScanFs for Hooked<H> {
    type Dir = Open;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        self.share.inspect(path, expect)
    }
    fn open_dir(&mut self, path: &str, chain: &str) -> Result<Open, Halt> {
        self.share.open_dir(path, chain)
    }
    fn next_entry(&mut self, dir: &mut Open) -> Option<Result<Entry, Halt>> {
        self.share.next_entry(dir)
    }
    fn lstat_entry(&mut self, dir: &mut Open, path: &str) -> Result<Option<Stat>, Halt> {
        self.share.lstat_entry(dir, path)
    }
}

impl<H: FnMut(&Share, &Listed<'_>)> ReadFs for Hooked<H> {
    type Witness = usize;

    fn read(
        &mut self,
        dir: &mut Open,
        file: &Listed<'_>,
        most: u64,
        look: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<usize>, Halt> {
        (self.before)(&self.share, file);
        self.share.read(dir, file, most, look)
    }
}

/// Runs `job` over the project with `readers` readers, each of which does before a file what `hook`
/// makes for it.
fn hooked<H: FnMut(&Share, &Listed<'_>) + Send>(
    fake: &mut Fake,
    job: &SearchJob<usize>,
    readers: usize,
    hook: impl Fn(usize) -> H,
) {
    let chain = fake.chain(ROOT);
    let mut walk = Share::of(std::mem::replace(fake, Fake::new()));
    let reader = |number| Hooked {
        share: walk.another(),
        before: hook(number),
    };
    let all = (0..readers).map(reader).collect();
    job.run(&mut walk, all, Some((ROOT, &chain)));
    *fake = walk.whole();
}

fn job(limits: SearchLimits) -> SearchJob<usize> {
    Job::search(1, "valor", false, Filters::default(), limits, clock().0).expect("valid")
}

/// Waits until `job` is over. A reader that comes to a file after the one with which a test ends the
/// search does this first, so that how many files are read does not depend on how fast it ends.
fn over(job: &SearchJob<usize>) {
    let late = Instant::now() + LATE;
    while job.running().is_ok() {
        assert!(Instant::now() < late, "the search goes on");
        std::thread::yield_now();
    }
}

/// The file and the line of each match that the window takes, batch after batch, with the chain of
/// its file.
fn taken(job: &SearchJob<usize>) -> Vec<(String, usize, String)> {
    let mut taken = Vec::new();
    loop {
        let page = job.batch(taken.len());
        for found in page.items {
            let (_, target) = job.target(found.id).expect("a match of the job");
            taken.push((found.file, found.line, target.1.clone()));
        }
        if !page.more {
            return taken;
        }
    }
}

/// A project of random folders and files: some hold a line or two with the query and others none,
/// and some are not text or are larger than a search reads. Where `spoiled`, some folders do not
/// answer and some entries are links, which the walk skips.
fn random(dice: &mut Dice, files: usize, limits: SearchLimits, spoiled: bool) -> Fake {
    let paths = dice.paths(files);
    let mut fake = Fake::of(&[]);
    for path in &paths {
        fake.folders_of(path);
        let text = match dice.next(8) {
            0 => "valor\0".to_owned(),
            1 => "valor\n".repeat(limits.file_bytes as usize),
            2 | 3 => "nada".to_owned(),
            lines => "um valor\n".repeat((lines - 3) / 2),
        };
        fake.file(&path.replace('/', "\\"), &text);
    }
    let links = if spoiled { 6 } else { 0 };
    for link in 0..links {
        let folder = |path: &String| path.rfind('/').map(|end| path[..end].replace('/', "\\"));
        if let Some(folder) = folder(&paths[dice.next(paths.len())]) {
            fake.link(&format!(r"{folder}\link{link}"));
        }
        if let (0, Some(folder)) = (link % 3, folder(&paths[dice.next(paths.len())])) {
            fake.broken.push(format!(r"{ROOT}\{folder}"));
        }
    }
    fake
}

/// Whichever reader ends first, the window gets the matches of the files in the order of the walk,
/// up to the limit, with the numbers of the files until then: what a plain loop over the files
/// gives. It is told of each whole batch and of the end.
#[test]
fn any_number_of_readers_gives_the_same_search() {
    in_time(|| {
        let mut dice = Dice(4);
        let (mut whole, mut cut, mut spoiled, mut held) = (0, 0, 0, 0);
        for round in 0..40 {
            let mut limits = SearchLimits {
                file_bytes: 200,
                ..SEARCH_LIMITS
            };
            let mut fake = random(&mut dice, 1_200, limits, round % 3 == 0);
            if round % 4 > 0 {
                limits.matches = 1 + dice.next(900);
            }
            // The order of the walk, as Quick Open's list has it, and what the walk itself skips.
            let inventory = super::walk::quick(&mut fake, SEARCH_LIMITS);
            let list = super::walk::listed(&inventory);
            let left_out = inventory.progress().skipped;
            let (first, count) = (list[0].0.clone(), list.len());
            let (mut expected, mut files, mut skipped) = (Vec::new(), 0, 0);
            for (file, chain) in list {
                if expected.len() == limits.matches {
                    break;
                }
                match fake.text(&chain) {
                    text if text.len() as u64 > limits.file_bytes || text.contains('\0') => {
                        skipped += 1;
                    }
                    text => {
                        files += 1;
                        let lines = (1..).zip(text.lines());
                        let found = lines.filter(|(_, line)| line.contains("valor"));
                        expected.extend(found.map(|(line, _)| (file.clone(), line, chain.clone())));
                        expected.truncate(limits.matches);
                    }
                }
            }
            let all = expected.len() < limits.matches;
            let (status, why) = if all {
                whole += 1;
                spoiled += usize::from(left_out > 0);
                (Status::Partial, Some(reason::SKIPPED))
            } else {
                cut += 1;
                (Status::Partial, Some(reason::RESULTS))
            };
            let mut numbers = None;
            for readers in [1, 2, 4] {
                let pushes = Arc::new(AtomicUsize::new(0));
                let pushed = pushes.clone();
                let job = job(limits).pushing(Arc::new(move || {
                    pushed.fetch_add(1, Ordering::SeqCst);
                }));
                // In a search that ends with its files the first block waits until another reader
                // took more files than a block has: a later block was read before it. One of them
                // does, where the files are more than a block for each reader.
                let holds = all && readers > 1 && count > readers * BLOCK;
                let later = AtomicBool::new(false);
                let seed = AtomicUsize::new(round);
                hooked(&mut fake, &job, readers, |_| {
                    let mut dice = Dice(seed.fetch_add(1, Ordering::SeqCst) as u64);
                    let (first, later, mut read) = (&first, &later, 0);
                    move |_: &Share, file: &Listed<'_>| {
                        for _ in 0..dice.next(4) {
                            std::thread::yield_now();
                        }
                        read += 1;
                        if read > BLOCK {
                            later.store(true, Ordering::SeqCst);
                        }
                        let start = Instant::now();
                        while holds && file.relative() == *first && !later.load(Ordering::SeqCst) {
                            assert!(start.elapsed() < LATE, "no later block was told");
                            std::thread::yield_now();
                        }
                    }
                });
                held += usize::from(holds && later.into_inner());
                let page = job.batch(0);
                let what = format!("round {round}, {readers} readers");
                assert_eq!((page.status, page.reason), (status, why), "{what}");
                assert_eq!((page.files, page.found), (files, expected.len()), "{what}");
                // What the walk had skipped by the last match is its own affair.
                if all || left_out == 0 {
                    assert_eq!(page.skipped, left_out + skipped, "{what}");
                }
                let numbers = *numbers.get_or_insert((page.visited, page.skipped));
                assert_eq!((page.visited, page.skipped), numbers, "{what}");
                assert_eq!(taken(&job), expected, "{what}");
                let batches = expected.len() / limits.batch;
                assert_eq!(pushes.load(Ordering::SeqCst), batches + 1, "{what}");
            }
        }
        let rounds = [whole, cut, spoiled, held];
        assert!(rounds.iter().all(|rounds| *rounds > 2), "{rounds:?}");
    });
}

/// What is less than a batch is told while the search goes on: with the block that ends 250 ms or
/// more after the last time, if there is a match or a file read that the window does not know of.
///
/// The files are of one folder, so that the walk has a block to give each time and tells nothing by
/// itself: it does not wait for the clock, which moves with the first file of each block.
#[test]
fn what_was_found_is_told_while_the_search_goes_on() {
    let mut fake = Fake::new();
    for block in 0..12 {
        for file in 0..BLOCK {
            let text = match block {
                0..=5 if file == BLOCK - 1 => "valor",
                0..=8 => "nada",
                _ => "not text\0",
            };
            fake.file(&format!("{block:02}-{file:02}"), text);
        }
    }
    let (clock, time) = clock();
    let window: Arc<OnceLock<Weak<SearchJob<usize>>>> = Arc::default();
    let seen: Arc<Mutex<Vec<(usize, usize)>>> = Arc::default();
    let (follows, sees) = (window.clone(), seen.clone());
    let filters = Filters::default();
    let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock).expect("valid");
    let job = Arc::new(job.pushing(Arc::new(move || {
        let job = follows.get().and_then(Weak::upgrade).expect("the job");
        let page = job.batch(0);
        sees.lock().unwrap().push((page.found, page.files));
    })));
    window.set(Arc::downgrade(&job)).expect("once");
    hooked(&mut fake, &job, 1, |_| {
        let time = &time;
        move |_: &Share, file: &Listed<'_>| {
            if file.name.ends_with("-00") {
                time.fetch_add(125, Ordering::SeqCst);
            }
        }
    });
    // Nothing comes for the files that are not text, but at the end.
    let expected = [(2, 2), (4, 4), (6, 6), (6, 8), (6, 9), (6, 9)];
    assert_eq!(
        *seen.lock().unwrap(),
        expected.map(|(found, blocks)| (found, blocks * BLOCK))
    );
    assert_eq!(taken(&job).len(), 6);
}

/// The walk's side of a project, which does something of the test's before each inspection.
struct Inspects<H> {
    share: Share,
    before: H,
}

impl<H: FnMut(&str)> ScanFs for Inspects<H> {
    type Dir = Open;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        (self.before)(path);
        self.share.inspect(path, expect)
    }
    fn open_dir(&mut self, path: &str, chain: &str) -> Result<Open, Halt> {
        self.share.open_dir(path, chain)
    }
    fn next_entry(&mut self, dir: &mut Open) -> Option<Result<Entry, Halt>> {
        self.share.next_entry(dir)
    }
    fn lstat_entry(&mut self, dir: &mut Open, path: &str) -> Result<Option<Stat>, Halt> {
        self.share.lstat_entry(dir, path)
    }
}

thread_local! {
    /// What [`OwnTime`] says on this thread.
    static TIME: Cell<u64> = const { Cell::new(0) };
}

/// A clock with a time of its own for each thread.
struct OwnTime;

impl Clock for OwnTime {
    fn elapsed_ms(&self) -> u64 {
        TIME.get()
    }
}

/// What was found is told also when no file comes after it: with the next folder that the walk goes
/// to, once its time passed. The reader's time stands still, so it is the walk that tells.
#[test]
fn what_was_found_is_told_while_the_walk_finds_no_other_file() {
    in_time(|| {
        let mut fake = Fake::of(&["a/a"]);
        fake.dir("m");
        fake.dir("z");
        let clock = Box::new(OwnTime);
        let window: Arc<OnceLock<Weak<SearchJob<usize>>>> = Arc::default();
        let seen: Arc<Mutex<Vec<(usize, Status)>>> = Arc::default();
        let (follows, sees) = (window.clone(), seen.clone());
        let filters = Filters::default();
        let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock).expect("valid");
        let job = Arc::new(job.pushing(Arc::new(move || {
            let job = follows.get().and_then(Weak::upgrade).expect("the job");
            let page = job.batch(0);
            sees.lock().unwrap().push((page.found, page.status));
        })));
        window.set(Arc::downgrade(&job)).expect("once");
        let chain = fake.chain(ROOT);
        let share = Share::of(fake);
        let reader = share.another();
        let start = Instant::now();
        let mut walk = Inspects {
            share,
            // At `m` the only file was read, and 250 ms pass before `z`.
            before: |path: &str| {
                while path == r"C:\p\m" && job.lock().1.hits.is_empty() {
                    assert!(start.elapsed() < LATE, "nobody read the file");
                    std::thread::yield_now();
                }
                if path == r"C:\p\m" {
                    TIME.set(250);
                }
            },
        };
        job.run(&mut walk, vec![reader], Some((ROOT, &chain)));
        let expected = [(1, Status::Running), (1, Status::Complete)];
        assert_eq!(*seen.lock().unwrap(), expected);
    });
}

/// The walk goes no further than what the readers will take: two blocks wait for each of them, and
/// no other is given once the ones that were read have all the matches that the search gives.
#[test]
fn the_walk_goes_no_further_than_its_readers_need() {
    /// Long enough for a walk that nothing keeps to go too far.
    const MOMENT: Duration = Duration::from_millis(50);
    in_time(|| {
        // The folders of a file each that are listed, at the most: the ones that are read, the ones
        // that wait and the one that the walk would give next.
        for (readers, matches, most) in [(1, 1_000, 1 + 2 + 1), (2, 2, 3 + 4 + 1)] {
            let mut fake = many(40, 1);
            let job = job(SearchLimits {
                matches,
                ..SEARCH_LIMITS
            });
            let listed = AtomicUsize::new(0);
            hooked(&mut fake, &job, readers, |_| {
                let listed = &listed;
                move |share: &Share, file: &Listed<'_>| {
                    if file.folder.prefix != "00/" {
                        return;
                    }
                    let start = Instant::now();
                    loop {
                        let far = share.fake().listed();
                        listed.store(far, Ordering::SeqCst);
                        if far > most || start.elapsed() > MOMENT {
                            return;
                        }
                        std::thread::yield_now();
                    }
                }
            });
            let listed = listed.into_inner();
            assert!((1..=most).contains(&listed), "{readers} readers: {listed}");
        }
    });
}

/// The matches wait for the ones of the files before them, and the other files are read meanwhile.
#[test]
fn a_slow_file_keeps_the_order_and_nobody_else() {
    in_time(|| {
        const FOLDERS: usize = 20;
        let paths: Vec<String> = (0..FOLDERS).map(|at| format!("{at:02}/a.txt")).collect();
        let mut fake = Fake::of(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        let job = job(SEARCH_LIMITS);
        let (go, wait) = mpsc::channel();
        let (wait, read, told) = (Mutex::new(wait), AtomicUsize::new(0), AtomicUsize::new(9));
        hooked(&mut fake, &job, 2, |_| {
            let (job, go, wait, read, told) = (&job, go.clone(), &wait, &read, &told);
            move |_: &Share, file: &Listed<'_>| {
                if file.relative() == "00/a.txt" {
                    wait.lock().unwrap().recv_timeout(LATE).expect("the others");
                    told.store(job.batch(0).files, Ordering::SeqCst);
                } else if read.fetch_add(1, Ordering::SeqCst) + 2 == FOLDERS {
                    go.send(()).unwrap();
                }
            }
        });
        assert_eq!(
            told.into_inner(),
            0,
            "nothing is told before the first file"
        );
        let files: Vec<String> = taken(&job).into_iter().map(|(file, ..)| file).collect();
        assert_eq!(files, paths);
        assert_eq!(job.batch(0).status, Status::Complete);
    });
}

/// A folder is inspected before it opens and closed before it is inspected again, which it is once
/// it was held for its time.
#[test]
fn a_reader_lets_its_folder_go_after_a_while() {
    assert_eq!((BLOCK, HOLD_MS), (64, 50), "as the guides say");
    let mut fake = Fake::of(&["a", "b", "c", "d", "e"]);
    let (clock, time) = clock();
    let filters = Filters::default();
    let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock).expect("valid");
    hooked(&mut fake, &job, 1, |_| {
        let time = &time;
        move |_: &Share, _: &Listed<'_>| {
            time.fetch_add(HOLD_MS.div_ceil(3), Ordering::SeqCst);
        }
    });
    let folder = [r"inspect C:\p", r"list C:\p"];
    let mut expected = folder.to_vec();
    expected.push(r"inspect C:\p");
    expected.extend(folder);
    expected.extend([r"read C:\p\a", r"read C:\p\b", r"read C:\p\c"]);
    expected.extend(folder);
    expected.extend([r"read C:\p\d", r"read C:\p\e"]);
    // The project's folder, when everything was read.
    expected.push(r"inspect C:\p");
    assert_eq!(fake.asked, expected);
    assert_eq!((job.batch(0).found, job.batch(0).files), (5, 5));
}

/// While a reader holds a folder, its files are the ones that the walk listed, whatever takes the
/// place of the folder, or of one above it. Once it let it go, one inspection finds that, and the
/// files that were not read yet are skipped and counted with no more questions.
#[test]
fn a_folder_replaced_while_it_is_held_gives_its_own_files() {
    let puts: [fn(&mut Fake); 2] = [
        |fake| {
            fake.dir(r"src\in");
            for name in ["a", "b", "c", "d", "e"] {
                fake.file(&format!(r"src\in\{name}"), "outro valor");
            }
        },
        // The same folder, below another one.
        |fake| fake.taken_over("src"),
    ];
    for (which, put) in puts.into_iter().enumerate() {
        let paths = ["src/in/a", "src/in/b", "src/in/c", "src/in/d", "src/in/e"];
        let mut fake = Fake::of(&paths);
        let mut old = fake.files();
        old.sort();
        let (clock, time) = clock();
        let filters = Filters::default();
        let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock).expect("valid");
        hooked(&mut fake, &job, 1, |_| {
            let time = &time;
            move |share: &Share, file: &Listed<'_>| match file.name {
                "b" => put(&mut share.fake()),
                "c" => time.store(HOLD_MS, Ordering::SeqCst),
                _ => {}
            }
        });
        let page = job.batch(0);
        assert_eq!((page.files, page.skipped), (3, 2), "{which}");
        let how = (page.status, page.reason);
        assert_eq!(how, (Status::Partial, Some(reason::SKIPPED)), "{which}");
        assert!(page.items.iter().all(|found| found.snippet == "valor"));
        let found = taken(&job)
            .into_iter()
            .map(|(file, _, chain)| (file, chain));
        assert_eq!(found.collect::<Vec<_>>(), old[..3], "{which}");
        let last = fake
            .asked
            .iter()
            .rposition(|asked| asked.starts_with("read"));
        let after = &fake.asked[last.expect("a file was read") + 1..];
        // And the project's folder, which is asked about at the end.
        assert_eq!(after, [r"inspect C:\p\src\in", r"inspect C:\p"], "{which}");
    }
}

/// The project's own folder is asked about once everything was read, not only walked: a search that
/// ends without it has failed, and what it found stays.
#[test]
fn a_project_whose_folder_went_during_the_last_read_fails_the_search() {
    in_time(|| {
        for readers in [1, 2] {
            let mut fake = Fake::of(&["a/a", "a/b", "b/a"]);
            let job = job(SEARCH_LIMITS);
            hooked(&mut fake, &job, readers, |_| {
                move |share: &Share, file: &Listed<'_>| {
                    if file.relative() == "b/a" {
                        share.fake().broken.push(ROOT.to_owned());
                    }
                }
            });
            let page = job.batch(0);
            let how = (page.status, page.reason, page.found);
            assert_eq!(how, (Status::Failed, Some(reason::ROOT), 3), "{readers}");
        }
    });
}

/// What has the name of a listed file by the time it is read is another file, a folder or a link:
/// nothing of it is read.
#[test]
fn only_the_file_that_was_listed_is_read() {
    let puts: [fn(&mut Fake); 4] = [
        |fake| fake.file("b", "outro valor"),
        |fake| fake.dir("b"),
        |fake| fake.link("b"),
        |fake| fake.remove("b"),
    ];
    for (which, put) in puts.into_iter().enumerate() {
        let mut fake = Fake::of(&["a", "b", "c"]);
        let job = job(SEARCH_LIMITS);
        hooked(&mut fake, &job, 1, |_| {
            move |share: &Share, file: &Listed<'_>| {
                if file.name == "a" {
                    put(&mut share.fake());
                }
            }
        });
        let page = job.batch(0);
        let found: Vec<&str> = page.items.iter().map(|found| found.file.as_str()).collect();
        assert_eq!((found, page.skipped), (vec!["a", "c"], 1), "{which}");
        assert_eq!(fake.reads, [r"C:\p\a", r"C:\p\c"], "{which}");
    }
}

/// A project of `folders` folders with `each` files of one match.
fn many(folders: usize, each: usize) -> Fake {
    let mut fake = Fake::new();
    for folder in 0..folders {
        fake.dir(&format!("{folder:02}"));
        for file in 0..each {
            fake.file(&format!(r"{folder:02}\{file:03}"), "valor");
        }
    }
    fake
}

/// However a search ends before its files do, each reader ends with the file it is at, none is
/// left, and the walk does not wait for them: also while it waits for room.
#[test]
fn a_search_that_ends_early_leaves_nobody() {
    in_time(|| {
        const AT: usize = 150;
        type End = fn(&SearchJob<usize>, &AtomicU64);
        let ends: [(End, Status, Option<Msg>); 3] = [
            (
                |job, _| job.cancel(),
                Status::Canceled,
                Some(reason::CANCELED),
            ),
            (|job, _| job.revoke_all(), Status::Running, None),
            (
                |_, time| time.store(30_000, Ordering::SeqCst),
                Status::Partial,
                Some(reason::TIME),
            ),
        ];
        for readers in [1, 2, 4] {
            for (which, (end, status, why)) in ends.iter().enumerate() {
                // More blocks than wait at any moment.
                let mut fake = many(6, 3 * BLOCK);
                let (clock, time) = clock();
                let filters = Filters::default();
                let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock);
                let job = job.expect("valid");
                let read = AtomicUsize::new(0);
                hooked(&mut fake, &job, readers, |_| {
                    let (job, time, read) = (&job, &time, &read);
                    move |_: &Share, _: &Listed<'_>| match read.fetch_add(1, Ordering::SeqCst) + 1 {
                        AT => end(job, time),
                        at if at > AT => over(job),
                        _ => {}
                    }
                });
                let what = format!("end {which}, {readers} readers");
                let page = job.batch(0);
                assert_eq!((page.status, page.reason), (*status, *why), "{what}");
                // The one that ended it goes on with its file, and so does each of the others.
                let reads = fake.reads.len();
                assert!((AT..AT + readers).contains(&reads), "{what}: {reads}");
                let found = taken(&job);
                if *status == Status::Running {
                    assert!(found.is_empty(), "{what}: it was let go");
                } else {
                    assert_eq!(found.len(), reads, "{what}: all that was read stays");
                    let mut sorted = found.clone();
                    sorted.sort();
                    assert_eq!(found, sorted, "{what}");
                }
            }
        }
    });
}

/// A reader reads nothing past the last match that a search gives.
#[test]
fn a_block_ends_with_the_last_match() {
    let mut fake = many(1, 20);
    let limits = SearchLimits {
        matches: 3,
        ..SEARCH_LIMITS
    };
    let job = job(limits);
    hooked(&mut fake, &job, 1, |_| |_: &Share, _: &Listed<'_>| {});
    let page = job.batch(0);
    assert_eq!((page.found, fake.reads.len()), (3, 3));
    let how = (page.status, page.reason);
    assert_eq!(how, (Status::Partial, Some(reason::RESULTS)));
}

/// What was read after the file of a reader that failed is kept.
#[test]
fn what_the_others_read_is_kept_when_a_reader_fails() {
    in_time(|| {
        let mut fake = Fake::of(&["0/a", "1/a", "2/a"]);
        let job = job(SEARCH_LIMITS);
        let (go, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        hooked(&mut fake, &job, 2, |_| {
            let (go, wait) = (go.clone(), &wait);
            move |_: &Share, file: &Listed<'_>| match file.folder.prefix {
                "0/" => {
                    let others = wait.lock().unwrap().recv_timeout(LATE);
                    panic!("a reader of this test that fails, with {others:?}");
                }
                // The one before it was read and given.
                "2/" => go.send(()).unwrap(),
                _ => {}
            }
        });
        let files: Vec<String> = taken(&job).into_iter().map(|(file, ..)| file).collect();
        assert_eq!(files, ["1/a", "2/a"]);
        let page = job.batch(0);
        let how = (page.status, page.reason);
        assert_eq!(how, (Status::Partial, Some(reason::SKIPPED)));
    });
}

/// A reader that fails ends the search, which says that content was skipped, keeps what the others
/// read and never waits for the one that is gone. So does a search that gets no reader.
#[test]
fn a_reader_that_fails_ends_the_search() {
    in_time(|| {
        const AT: usize = 150;
        for readers in [1, 2, 4] {
            let mut fake = many(6, 3 * BLOCK);
            let job = job(SEARCH_LIMITS);
            let read = AtomicUsize::new(0);
            hooked(&mut fake, &job, readers, |_| {
                let (job, read) = (&job, &read);
                move |_: &Share, _: &Listed<'_>| match read.fetch_add(1, Ordering::SeqCst) + 1 {
                    AT => panic!("a reader of this test that fails"),
                    at if at > AT => over(job),
                    _ => {}
                }
            });
            let page = job.batch(0);
            let how = (page.status, page.reason);
            assert_eq!(how, (Status::Partial, Some(reason::SKIPPED)), "{readers}");
            let reads = fake.reads.len();
            assert!(
                (AT - 1..AT - 1 + readers).contains(&reads),
                "{readers}: {reads}"
            );
            // Nothing of the block that it was reading.
            let found = taken(&job);
            assert!(found.len() + BLOCK > reads, "{readers}: {}", found.len());
            let mut sorted = found.clone();
            sorted.sort();
            assert_eq!(found, sorted, "{readers}");
        }
        let mut fake = many(6, 3 * BLOCK);
        let job = job(SEARCH_LIMITS);
        let chain = fake.chain(ROOT);
        run(&mut fake, &job, 0, Some((ROOT, &chain)));
        let page = job.batch(0);
        let how = (page.status, page.reason, page.found);
        assert_eq!(how, (Status::Partial, Some(reason::SKIPPED), 0));
    });
}

/// Whenever the window lets a search go, nothing comes back into it.
#[test]
fn a_search_let_go_takes_nothing_back() {
    in_time(|| {
        let paths = ["a", "b/c", "b/d/e", "f", "g/h"];
        let whole = {
            let mut fake = Fake::of(&paths);
            let job = job(SEARCH_LIMITS);
            let chain = fake.chain(ROOT);
            run(&mut fake, &job, 2, Some((ROOT, &chain)));
            assert_eq!(job.batch(0).found, paths.len());
            fake.calls
        };
        for question in 0..whole {
            let mut fake = Fake::of(&paths);
            let job = std::sync::Arc::new(job(SEARCH_LIMITS));
            let window = job.clone();
            fake.before(question, move |_| window.revoke_all());
            let chain = fake.chain(ROOT);
            run(&mut fake, &job, 2, Some((ROOT, &chain)));
            assert!(job.lock().1.hits.is_empty(), "{question}");
            assert_eq!(job.progress().status, Status::Running, "expired");
        }
    });
}

/// A folder none of whose files the filters let through is not opened to read, and the filter by
/// path refuses a folder only where it refuses every file in it.
#[test]
fn a_folder_that_the_filters_refuse_is_not_opened() {
    in_time(|| {
        let paths = [
            "a.ts",
            "docs/a.ts",
            "src/a.ts",
            "src/b.md",
            "src/util/c.ts",
            "z/a.md",
        ];
        let mut fake = Fake::of(&paths);
        let filters = Filters::new("src/", "ts");
        let job = Job::search(1, "valor", false, filters, SEARCH_LIMITS, clock().0).expect("valid");
        let chain = fake.chain(ROOT);
        run(&mut fake, &job, 2, Some((ROOT, &chain)));
        assert_eq!(fake.reads.len(), 2);
        assert_eq!(job.batch(0).visited, 10, "also past the last file to read");
        let listed = |folder: &str| {
            let list = format!("list {folder}");
            fake.asked.iter().filter(|asked| **asked == list).count()
        };
        // The walk lists each once, and a reader opens the two with files to read.
        assert_eq!((listed(ROOT), listed(r"C:\p\docs")), (1, 1));
        assert_eq!((listed(r"C:\p\src"), listed(r"C:\p\src\util")), (2, 2));

        let mut dice = Dice(11);
        let paths = dice.paths(200);
        let (mut refused, mut kept) = (0, 0);
        for at in 0..paths.len() {
            let folder = paths[at].rfind('/').map_or("", |end| &paths[at][..=end]);
            for filter in ["", paths[at].as_str(), folder, "src/", "a/"] {
                let filters = Filters::new(filter, "");
                for path in &paths {
                    let folder = path.rfind('/').map_or("", |end| &path[..=end]);
                    if filters.reaches(folder) {
                        kept += 1;
                    } else {
                        assert!(!filters.includes(path), "{filter:?} {path}");
                        refused += 1;
                    }
                }
                assert!(filter != paths[at] || filters.reaches(folder));
            }
        }
        assert!(refused > kept && kept > 0, "{refused} {kept}");
    });
}
