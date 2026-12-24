//! The Explorer's grant at its two limits ([`TOTAL`], [`HELD_BYTES`]), over a volume in memory:
//! what a full one takes, and what it takes to refuse a folder. See the parent module for how
//! to run it. What the ceiling costs the interface's thread is timed on the optimised build
//! (`t-explorer-ceiling`).
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use geppio_core::explorer::limits::{HELD_BYTES, NODE_BYTES, TOTAL};
use geppio_core::explorer::{DirectoryStore, ExplorerError};

use super::{Synthetic, private_bytes};

/// Does `f` while another thread reads the process's private bytes, and returns the most it saw:
/// a listing takes the most when it commits, after its last page.
fn watched<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut most = private_bytes();
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
                most = most.max(private_bytes());
            }
            most
        });
        let out = f();
        done.store(true, Ordering::Relaxed);
        (out, watch.join().expect("the reader ends"))
    })
}

/// The grant full by its ceiling and full by its bytes (names of 255 characters, all but 21 of
/// three bytes), each listed and then listed again; and a folder refused by each limit: the
/// time, the peak and what stays. Then how long the grant full by its ceiling takes to look for a
/// saved file it does not hold, which the interface's thread waits for at a save.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_grant_at_its_limits() {
    // A character of three bytes in UTF-8 (U+4E2D).
    let three = char::from_u32(0x4e2d).unwrap_or('x');
    let mb = |bytes: u64| bytes as f64 / 1_048_576.0;
    let ms = |started: Instant| started.elapsed().as_secs_f64() * 1e3;
    let folder = r"C:\project".to_owned();
    // As many of the long names as fit, the root's own bytes left out.
    let long = (HELD_BYTES - 4096) / (21 + 3 * (255 - 21) + NODE_BYTES);
    let (limit, size) = (ExplorerError::Limit, ExplorerError::Size);
    for (what, entries, (name, glyph), refused) in [
        ("full by its ceiling", TOTAL - 1, (0, 'x'), None),
        ("twice the ceiling", 2 * TOTAL, (0, 'x'), Some(limit)),
        ("full by its bytes", long, (255, three), None),
        ("past its bytes", TOTAL - 1, (255, three), Some(size)),
    ] {
        let mut fs = Synthetic {
            folder: folder.clone(),
            entries,
            name,
            glyph,
        };
        let mut store = DirectoryStore::new();
        let root = store.select(&folder, &mut fs).expect("the folder").id;
        let before = private_bytes();
        for time in ["listed", "listed again"] {
            let started = Instant::now();
            let (listed, peak) = watched(|| store.list(root, root, &mut fs));
            let took = ms(started);
            let expected = refused.map_or(Ok(entries), Err);
            assert_eq!(listed.map(|nodes| nodes.len()), expected, "{what}");
            println!(
                "{what}, {time}: {} nodes held, {:.1} MiB counted, in {took:.0} ms; peak +{:.1} \
                 MiB, after +{:.1} MiB",
                store.retained(),
                mb(store.held_bytes() as u64),
                mb(peak.saturating_sub(before)),
                mb(private_bytes().saturating_sub(before)),
            );
        }
        if entries == TOTAL - 1 && refused.is_none() {
            let (path, chain) = store.descriptor().expect("a selected root");
            let saved = format!(r"{path}\saved.txt");
            let (old, new) = (format!("1:1:1/{chain}"), format!("1:1:2/{chain}"));
            let started = Instant::now();
            assert!(!store.file_replaced(&saved, &old, &new), "not held");
            println!("{what}: a saved file looked for in {:.2} ms", ms(started));
        }
    }
}
