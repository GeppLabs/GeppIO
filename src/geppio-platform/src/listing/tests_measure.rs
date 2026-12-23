//! Measurements of the ways to list a folder, run on demand and never in the checks: they
//! write tens of thousands of files, print numbers, and remove what they made. The numbers mean
//! something only on the optimised build, on a machine at rest.
//!
//! ```sh
//! cargo test --locked --release -p geppio-platform measure_ -- --ignored --nocapture --test-threads=1
//! ```
//!
//! - `measure_the_ways_of_listing`: 20,000 files, then 2,000 folders, each listed in four ways.
//! - `measure_what_this_drive_answers`: whether a small folder lists by its handle on this
//!   drive, how many of its entries are opened, and whether every status is the one an open
//!   gives.
//!
//! Both work in the temporary folder; set `TMP` to a folder on another drive to run them there.
use std::time::{Duration, Instant};

use super::*;
use crate::identity::{DIRECTORY, file_identity, file_status};
use crate::tests::Scratch;

/// Each run lists in all four ways, one after the other; the first run is not counted.
const RUNS: usize = 5;
const WAYS: [&str; 4] = [
    "a  the standard library's names, one open per entry",
    "b  names and indexes in batches, no status",
    "c  batches, then a status by name for each entry: list_folder",
    "d  batches, then a status by name for each file",
];

fn identity(path: &str) -> Identity {
    file_identity(path).expect("the measured folder")
}

/// One open per entry; how many entries.
fn one_open_each(folder: &str) -> usize {
    let mut count = 0;
    for entry in std::fs::read_dir(folder).expect("a folder") {
        let name = entry.expect("an entry").file_name();
        let path = format!("{folder}\\{}", name.to_str().expect("Unicode"));
        file_status(&path).expect("a status").expect("an entry");
        count += 1;
    }
    count
}

/// By the folder's handle, with the status of the entries `asked` accepts by their attributes;
/// how many entries, and how many of them were opened.
fn by_handle(folder: &str, asked: fn(u32) -> bool) -> (usize, usize) {
    let mut listing = list_folder(folder, identity(folder)).expect("a listing by its handle");
    let mut count = 0;
    while let Some(name) = listing.next_name() {
        name.expect("a name");
        if asked(listing.inner.attributes) {
            listing.status().expect("a status").expect("an entry");
        }
        count += 1;
    }
    (count, listing.opened())
}

fn list(way: usize, folder: &str) -> (usize, usize) {
    match way {
        0 => (one_open_each(folder), 0),
        1 => by_handle(folder, |_| false),
        2 => by_handle(folder, |_| true),
        _ => by_handle(folder, |attributes| attributes & DIRECTORY == 0),
    }
}

/// The median time of each way for the `count` entries of `folder`.
fn medians(folder: &str, count: usize) -> [Duration; 4] {
    let mut times: [Vec<Duration>; 4] = Default::default();
    for run in 0..=RUNS {
        for (way, times) in times.iter_mut().enumerate() {
            let started = Instant::now();
            let (listed, opened) = list(way, folder);
            let took = started.elapsed();
            assert_eq!(listed, count);
            // Otherwise the numbers would be of another way than the one they stand for.
            assert!(
                opened <= 1,
                "this drive's answers by name are not an open's"
            );
            if run > 0 {
                times.push(took);
            }
        }
    }
    times.map(|mut times| {
        times.sort_unstable();
        times[times.len() / 2]
    })
}

#[test]
#[ignore = "a measurement: writes 20,000 files and 2,000 folders and prints numbers"]
fn measure_the_ways_of_listing() {
    let scratch = Scratch::new("measure");
    for (what, count) in [("files", 20_000), ("folders", 2_000)] {
        let folder = scratch.path(what);
        std::fs::create_dir(&folder).expect("a measured folder");
        for i in 0..count {
            let path = format!("{folder}\\e{i:06}.txt");
            if what == "files" {
                std::fs::File::create(path).expect("a measured file");
            } else {
                std::fs::create_dir(path).expect("a measured folder");
            }
        }
        let medians = medians(&folder, count);
        let times = |way: usize| medians[0].as_secs_f64() / medians[way].as_secs_f64();
        println!("{count} {what}, the median of {RUNS} runs:");
        for (way, name) in WAYS.iter().enumerate() {
            let took = medians[way].as_secs_f64();
            println!(
                "  {name:<65} {:>9.2} ms {:>7.2} us per entry {:>7.1} times as fast as a",
                took * 1e3,
                took * 1e6 / count as f64,
                times(way),
            );
        }
    }
}

#[test]
#[ignore = "a measurement: says how a folder lists on the drive of the temporary folder"]
fn measure_what_this_drive_answers() {
    const FILES: usize = 20;
    let scratch = Scratch::new("drive");
    let folder = scratch.folder();
    for i in 0..FILES {
        std::fs::write(scratch.path(&format!("f{i:02}.txt")), "text").expect("a file");
    }
    std::fs::create_dir(scratch.path("folder")).expect("a folder");
    let linked = std::fs::hard_link(scratch.path("f01.txt"), scratch.path("linked.txt")).is_ok();
    let entries = FILES + 1 + usize::from(linked);
    let mut listing = match list_folder(&folder, identity(&folder)) {
        Ok(listing) => listing,
        Err(refusal) => {
            println!("not by its handle ({refusal:?}): the standard library lists it");
            return;
        }
    };
    let (mut count, mut equal) = (0, 0);
    while let Some(name) = listing.next_name() {
        let name = String::from_utf16(name.expect("a name")).expect("Unicode");
        let status = listing.status().expect("a status");
        count += 1;
        equal += usize::from(Ok(status) == file_status(&scratch.path(&name)));
    }
    println!(
        "by its handle: {count} of {entries} entries, {} opened, {equal} with the status an \
         open gives; hard links: {linked}",
        listing.opened()
    );
    assert_eq!((count, equal), (entries, entries));
}
