//! The list by itself: what is read off its rows, what a clone keeps, and what it takes.

use std::collections::BTreeMap;
use std::time::Instant;

use super::*;
use crate::search::SEARCH_LIMITS;
use crate::search::quick_open::rank;
use crate::search::scan::tests::fake::{Dice, Fake, ROOT, clock};
use crate::search::scan::{Job, QuickJob};

fn id(index: u64) -> FileId {
    FileId {
        volume: 7,
        index,
        created: 1000,
    }
}

/// `files` files with names of 21 characters in folders of `each`, twenty of them in each folder
/// above, told in parts as the walk tells them: before each folder, and whenever a part is full.
fn list(files: usize, each: usize) -> Inventory {
    let mut list = Inventory::default();
    let mut part = Block::default();
    let mut index = 0x0001_0000_0000_0000;
    let mut identity = || {
        index += 1;
        id(index)
    };
    for file in 0..files {
        if file.is_multiple_of(each * 20) {
            list.append(&mut part);
            part.push(&format!("module{:04}/", file / each / 20), 1, identity());
        }
        if file.is_multiple_of(each) {
            list.append(&mut part);
            let folder = format!("component{:04}/", file / each % 20);
            part.push(&folder, 2, identity());
        }
        part.push(&format!("generated-{file:08}.ts"), 3, identity());
        if part.is_full() {
            list.append(&mut part);
        }
    }
    list.append(&mut part);
    list
}

/// The row from which on Git ignores what there is, is the first one that was given as such, in
/// whichever part and block it lies; a clone made before knows of none.
#[test]
fn the_ignored_part_begins_at_one_row() {
    let mut list = list(3 * BLOCK, 50);
    let (before, rows) = (list.clone(), list.rows().count() as u64);
    let mut part = Block::default();
    part.push("a.txt", 1, id(1));
    for _ in 0..2 {
        part.ignored_from_here();
        part.push("target/", 1, id(2));
        part.push("b.txt", 2, id(3));
    }
    list.append(&mut part);
    part.push("out/", 1, id(4));
    part.ignored_from_here();
    list.append(&mut part);
    assert_eq!(
        (before.ignored_from(), list.ignored_from()),
        (None, Some(rows + 1))
    );
}

/// The bytes that `list` holds.
fn held(list: &Inventory) -> usize {
    let blocks = list.blocks.iter().map(|block| {
        // The two counts of a shared block stand before it.
        let own = 16 + size_of::<Block>();
        own + block.names.capacity() + block.rows.capacity() * size_of::<Row>()
    });
    let pointers = list.blocks.capacity() * size_of::<Arc<Block>>();
    size_of::<Inventory>() + pointers + blocks.sum::<usize>()
}

/// The path and the chain of each file are those that the project gives, over trees that look
/// random; a folder's row names no file, and neither does a number past the last.
#[test]
fn a_file_is_read_off_the_folders_before_it() {
    let mut dice = Dice(11);
    for _ in 0..40 {
        let paths = dice.paths(120);
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut fake = Fake::of(&paths);
        let root = fake.chain(ROOT);
        let job: QuickJob = Job::quick(1, SEARCH_LIMITS, clock().0);
        job.run(&mut fake, Some((ROOT, &root)));
        let list = job.lock().1.list.clone();
        let mut found = BTreeMap::new();
        for (number, name, row) in list.rows() {
            let file = list.file(number, &root);
            assert_eq!(file.is_none(), row.folder, "{name}");
            found.extend(file);
        }
        assert_eq!(found.len(), list.files());
        assert_eq!(found, fake.files().into_iter().collect());
        assert_eq!(list.file(list.rows().count() as u64, &root), None);
    }
}

/// The folders that a file is in may be in other blocks than its own.
#[test]
fn a_file_is_read_off_folders_of_earlier_blocks() {
    let list = list(10_000, 10_000);
    assert!(list.blocks.len() > 2);
    let file = "module0000/component0000/generated-00009999.ts".to_owned();
    // In the order in which `list` gave them out.
    let at = |row: u64| id(0x0001_0000_0000_0000 + row);
    let chain = format!("{}/{}/{}/7:1:1", at(10_002), at(2), at(1));
    assert_eq!(list.file(10_001, "7:1:1"), Some((file, chain)));
}

/// A clone keeps the list as it was, whatever is added after it, in the same block or in others.
#[test]
fn a_clone_is_the_list_as_it_was() {
    let mut list = Inventory::default();
    let mut part = Block::default();
    let mut kept = Vec::new();
    for file in 0..3 * BLOCK {
        part.push(&format!("{file}"), 1, id(file as u64));
        if file.is_multiple_of(700) {
            list.append(&mut part);
            kept.push((file + 1, list.clone()));
        }
    }
    for (files, clone) in kept {
        assert_eq!(clone.files(), files);
        for (number, name, row) in clone.rows() {
            assert_eq!((name, row.identity), (&*number.to_string(), id(number)));
        }
        assert_eq!(clone.rows().count(), files);
        let last = clone.file(files as u64 - 1, "7:1:1");
        let expected = format!("7:{}:1000/7:1:1", files - 1);
        assert_eq!(last, Some(((files - 1).to_string(), expected)));
    }
}

/// Small parts share a block, and a full one keeps no room that it does not use: a file with a
/// name of 21 characters takes less than 60 bytes, and so does a folder.
#[test]
fn a_file_takes_one_small_row() {
    for each in [5, 50, 10_000] {
        let list = list(10_000, each);
        assert_eq!(list.files(), 10_000);
        let rows = list.rows().count();
        assert!(list.blocks.len() <= 1 + rows / BLOCK, "{each}");
        let bytes = held(&list);
        assert!(bytes < rows * 60, "{each}: {bytes} for {rows}");
    }
}

/// Run by itself, on the optimised build: see the module's name in the filter `measure_`, among the
/// tests that are ignored.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_list_at_the_ceiling() {
    let files = crate::explorer::limits::TOTAL;
    let full = list(files, 50);
    let bytes = held(&full);
    println!(
        "{files} files in {} blocks: {:.1} MB, {:.1} bytes a file",
        full.blocks.len(),
        bytes as f64 / 1e6,
        bytes as f64 / files as f64
    );
    let time = |what: &str, run: &dyn Fn() -> usize| {
        let mut times: Vec<f64> = (0..9)
            .map(|_| {
                let start = Instant::now();
                std::hint::black_box(run());
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "{what}: median {:.3} ms, worst {:.3} ms",
            times[4], times[8]
        );
    };
    time("a clone and its end", &|| full.clone().files());
    // The names that begin with it are enough; one name; every name, none at its beginning; the
    // names of folders; no name; a part of a path; letters that fold.
    for query in [
        "generated",
        "00123456",
        "ts",
        "module0014",
        "nothing at all",
        "0014/gen",
        "ação",
    ] {
        time(&format!("`{query}`"), &|| rank(&full, query).0.len());
    }
    // The same list with no order to count on: every name is read, and each that matches compared.
    let mut alike = full.clone();
    alike.alike = true;
    for query in ["generated", "ts", "nothing at all"] {
        time(&format!("`{query}`, in no order"), &|| {
            rank(&alike, query).0.len()
        });
    }
    // The same list, with the second half of it in folders that Git ignores.
    let mut halves = full.clone();
    halves.ignored = Some(full.rows().count() as u64 / 2);
    for query in ["generated", "ts", "nothing at all"] {
        time(&format!("`{query}`, half of it ignored"), &|| {
            rank(&halves, query).0.len()
        });
    }
    let last = full.rows().count() as u64 - 1;
    time("the last file's path and chain", &|| {
        full.file(last, "7:1:1").map_or(0, |(file, _)| file.len())
    });
    let mut lists: Vec<Inventory> = (0..5).map(|_| list(files, 50)).collect();
    while let Some(list) = lists.pop() {
        let start = Instant::now();
        drop(list);
        println!("let go in {:.3} ms", start.elapsed().as_secs_f64() * 1e3);
    }
}
