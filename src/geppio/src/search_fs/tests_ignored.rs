//! What it gives that a search goes to the ignored folders last ([`Job::ignored_last`]), on demand
//! and over a project of this machine: Git is asked as the window asks it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use geppio_core::explorer::DirectoryStore;
use geppio_core::git::left_out::LeftOut;
use geppio_core::search::scan::{Job, SystemClock};
use geppio_core::search::{Filters, SEARCH_LIMITS};

use super::*;
use crate::git_fs::{GitStore, Request, Root, run};

/// What the readers read until now.
#[derive(Default)]
struct Read {
    files: AtomicUsize,
    /// Those in no folder that Git ignores, and when the last of them was read.
    own: Mutex<(usize, f64)>,
}

/// The host, which counts what it reads and never lists the folder `closed`.
struct Counted {
    left_out: Arc<LeftOut>,
    closed: Option<String>,
    start: Instant,
    read: Arc<Read>,
}

impl ScanFs for Counted {
    type Dir = HostDir;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        HostScanFs.inspect(path, expect)
    }
    fn open_dir(&mut self, path: &str, chain: &str) -> Result<HostDir, Halt> {
        only(self.closed.as_deref() != Some(path))?;
        HostScanFs.open_dir(path, chain)
    }
    fn next_entry(&mut self, dir: &mut HostDir) -> Option<Result<Entry, Halt>> {
        HostScanFs.next_entry(dir)
    }
    fn lstat_entry(&mut self, dir: &mut HostDir, path: &str) -> Result<Option<Stat>, Halt> {
        HostScanFs.lstat_entry(dir, path)
    }
}

impl ReadFs for Counted {
    type Witness = Witness;

    fn read(
        &mut self,
        dir: &mut HostDir,
        file: &Listed<'_>,
        most: u64,
        look: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<Witness>, Halt> {
        let read = HostScanFs.read(dir, file, most, look);
        self.read.files.fetch_add(1, Ordering::SeqCst);
        let name = file.relative();
        let mut above = name.match_indices('/').map(|(end, _)| &name[..end]);
        if !above.any(|folder| self.left_out.ignores(folder)) {
            let mut own = self.read.own.lock().unwrap_or_else(|e| e.into_inner());
            *own = (own.0 + 1, self.start.elapsed().as_secs_f64());
        }
        read
    }
}

/// Prints what a search of the application reads of the project in `GEPPIO_MEASURE_FOLDER`, by its
/// limits, with the ignored folders in their places and with them last, twice each and in turns.
/// `GEPPIO_MEASURE_WITHOUT` names a folder below it that is not to be listed.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_search_with_ignored_folders_last() {
    let Ok(folder) = std::env::var("GEPPIO_MEASURE_FOLDER") else {
        return println!("GEPPIO_MEASURE_FOLDER names no folder");
    };
    let closed = std::env::var("GEPPIO_MEASURE_WITHOUT").ok();
    let mut store = DirectoryStore::new();
    let selected = store.select(&folder, &mut HostFs);
    let id = selected.expect("a folder that can be a project").id;
    let (path, chain) = root_of(&store.root_grant(), id).expect("its folder");
    let closed = closed.map(|below| paths::join(&path, &below));
    let (mut git, start) = (GitStore::new(), Instant::now());
    let root = Root {
        id,
        path: path.clone(),
        chain: chain.clone(),
    };
    run(&mut git, Request::Status, &root, &AtomicBool::new(false)).expect("a status");
    println!("the status: {:.2} s", start.elapsed().as_secs_f64());
    for (what, last) in [("in place", false), ("last", true)].repeat(2) {
        let left_out = git.left_out();
        let clock = Box::new(SystemClock::start());
        let query = "nothing at all that is there";
        let job = Job::search(1, query, false, Filters::default(), SEARCH_LIMITS, clock);
        let order = if last {
            left_out.clone()
        } else {
            Arc::default()
        };
        let job = job.expect("a valid search").ignored_last(order);
        let read = Arc::new(Read::default());
        let start = Instant::now();
        let host = || Counted {
            left_out: left_out.clone(),
            closed: closed.clone(),
            start,
            read: read.clone(),
        };
        let readers = (0..4).map(|_| host()).collect();
        job.run(&mut host(), readers, Some((&path, &chain)));
        let (own, at) = *read.own.lock().unwrap();
        println!(
            "ignored folders {what}: {:.2} s, {:?}; {} files read, {own} of them not ignored, the last after {at:.2} s",
            start.elapsed().as_secs_f64(),
            job.progress(),
            read.files.load(Ordering::SeqCst),
        );
    }
}
