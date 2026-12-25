//! What a plugin's trees cost the host, printed on demand (`docs/development/testing.md`,
//! "Measurements on demand"): the private bytes one takes while it is held, the time to read it
//! from its file, and what a file of nothing but nested members takes for a moment before it is
//! refused. The host is to hold the latest tree of each surface.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use geppio_plugin_api::{ApiError, ApiLevel, Tree, limits};

/// Trees held at once: one takes its share of the private bytes they add.
const HELD: usize = 32;

/// The node of these `members` with these children.
pub(super) fn node(members: &str, children: &[String]) -> String {
    let children = children.join(",");
    format!(r#"{{{members},"children":[{children}]}}"#)
}

/// The view file of the node of these `members` with these children.
fn file(members: &str, children: &[String]) -> String {
    let view = node(members, children);
    format!(r#"{{"kind":"geppio-plugin-view","version":1,"view":{view}}}"#)
}

/// As many texts as `bytes` hold, each with every argument, a string of its own: close to the most
/// memory that a tree of this length asks for.
pub(super) fn with_arguments(bytes: usize) -> Vec<String> {
    let text = r#"{"kind":"text","text":{"text":"a","args":["0","1","2","3","4","5","6","7"]}}"#;
    vec![text.to_owned(); bytes / (text.len() + 1)]
}

/// The members of a long list, and its 200 rows of five nodes each.
pub(super) fn long_list() -> (&'static str, Vec<String>) {
    let row = |index: usize| {
        let parts = [
            r#"{"kind":"text","text":{"data":"Fix the build"}}"#,
            r#"{"kind":"badge","text":{"text":"state.working"},"color":"accent"}"#,
            r#"{"kind":"button","key":"open","label":{"text":"open"},"icon":"chevron-right"}"#,
        ];
        let parts = parts.join(",");
        format!(
            r#"{{"kind":"listItem","key":"c{index}","name":{{"data":"Fix the build"}},"children":[{{"kind":"row","children":[{parts}]}}]}}"#
        )
    };
    let list = r#""kind":"list","key":"chats","label":{"text":"chats"}"#;
    (list, (0..200).map(row).collect())
}

/// Trees at the limits, and one as large as a long list of a plugin's.
fn files() -> [(&'static str, String); 3] {
    let column = r#""kind":"column""#;
    let divider = String::from(r#"{"kind":"divider"}"#);
    let crowd = vec![divider; limits::TREE_NODES - 1];
    // The members of the file and of its column fit in the hundred bytes left.
    let texts = with_arguments(limits::VIEW_BYTES - 100);
    let (list, rows) = long_list();
    [
        ("the most nodes", file(column, &crowd)),
        ("texts with every argument", file(column, &texts)),
        ("a list of 200 rows", file(list, &rows)),
    ]
}

/// A file of as many maps as fit, each inside another: they become values before the first node
/// is looked at.
fn nested_maps() -> String {
    const LEVELS: usize = 60;
    let child = format!("{}{{}}{}", r#"{"":"#.repeat(LEVELS), "}".repeat(LEVELS));
    let count = (limits::VIEW_BYTES - 200) / (child.len() + 1);
    let children = vec![child; count];
    file(r#""kind":"column""#, &children)
}

pub(super) fn private_bytes() -> u64 {
    geppio_platform::process_memory().map_or(0, |memory| memory.private_bytes)
}

/// The most private bytes while `work` runs, above those of before.
fn peak(work: impl FnOnce()) -> u64 {
    let before = private_bytes();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut most = 0;
            while !done.load(Ordering::Acquire) {
                most = private_bytes().max(most);
            }
            most
        });
        work();
        done.store(true, Ordering::Release);
        watch.join().expect("it ends").saturating_sub(before)
    })
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_largest_trees() {
    on_host_thread(|| {
        // Every shape stays until the last was measured: what one gave back, the next would take.
        let mut kept = Vec::new();
        for (name, file) in files() {
            let read = || Tree::parse_file(file.as_bytes(), ApiLevel::CURRENT).expect("it reads");
            let nodes = read().nodes().count();
            let mut times = Vec::with_capacity(HELD);
            let before = private_bytes();
            let held: Vec<Tree> = (0..HELD)
                .map(|_| {
                    let start = Instant::now();
                    let tree = read();
                    times.push(start.elapsed());
                    tree
                })
                .collect();
            let each = private_bytes().saturating_sub(before) / held.len() as u64;
            assert!(each > 0, "the private bytes are read");
            times.sort_unstable();
            println!(
                "{name}: {} bytes of JSON, {nodes} nodes; {each} private bytes a tree; read in \
                 {:?}, at most {:?}",
                file.len(),
                times[HELD / 2],
                times[HELD - 1]
            );
            kept.push(held);
        }
        let file = nested_maps();
        let read = || Tree::parse_file(file.as_bytes(), ApiLevel::CURRENT);
        let Err(ApiError::View { path, .. }) = read() else {
            panic!("a map without a kind is no node");
        };
        assert_eq!(
            path.as_str(),
            "/view/children/0/kind",
            "all of it was read before"
        );
        let most = peak(|| {
            for _ in 0..HELD {
                drop(read());
            }
        });
        assert!(most > 0, "the private bytes are read");
        println!(
            "nested maps, refused: {} bytes of JSON; at most {most} private bytes while it is read",
            file.len()
        );
    });
}
