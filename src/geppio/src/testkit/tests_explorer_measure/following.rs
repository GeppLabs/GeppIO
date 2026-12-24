//! What a thousand unfolded folders cost: the set of the folders that are followed, which the
//! interface's thread builds again each time one folds or unfolds, the look at every one of them
//! once a watch has lost its names, and the changes of a program that writes in all of them, as the
//! watch's thread compares them. See the parent module for how to run it. What a change costs is
//! timed on the optimised build (`t-explorer-follow`).
use std::time::{Duration, Instant};

use geppio_core::explorer::NodeKind;
use geppio_platform::watch::What;
use gpui::TestAppContext;

use super::super::tests_document_follow::{reports, watched};
use super::super::tests_explorer::open_project;
use super::super::tests_explorer_follow::{GATHERED, work};

const FOLDERS: usize = 1_000;
const FILES: usize = 10;
/// The files that another program writes, one in each folder in turn.
const WRITTEN: usize = 10_000;

#[gpui::test]
#[ignore = "a measurement: writes 10,000 files and prints numbers"]
fn measure_many_unfolded_folders(cx: &mut TestAppContext) {
    let mut opened = open_project(cx);
    let (app, project) = opened.parts();
    for folder in 0..FOLDERS {
        let folder = project.join(format!("d{folder:04}"));
        std::fs::create_dir(&folder).expect("a measured folder");
        for file in 0..FILES {
            std::fs::write(folder.join(format!("f{file}.txt")), "").expect("a measured file");
        }
    }
    app.click("explorer-refresh");
    let folders: Vec<_> = app.read(|wb, _| {
        let session = wb.explorer.session();
        let root = session.root().expect("the project").id;
        let entries = session.children(root).expect("its listing").iter();
        let folders = entries.filter(|node| node.kind == NodeKind::Directory);
        folders.map(|node| node.id).collect()
    });
    for id in &folders {
        app.update(|wb, _, cx| wb.explorer_toggle(*id, NodeKind::Directory, cx));
    }
    watched(app);
    app.advance(Duration::from_secs(60));
    let ms = |time: Duration| time.as_secs_f64() * 1e3;
    let build = |_| {
        app.update(|wb, _, _| {
            let started = Instant::now();
            wb.tree_follow(true, 0);
            started.elapsed()
        })
    };
    let mut built: Vec<Duration> = (0..21).map(build).collect();
    built.sort_unstable();
    println!(
        "{} unfolded folders of {FILES} files: the folders to follow told in {:.2} ms, at most \
         {:.2} ms",
        folders.len(),
        ms(built[10]),
        ms(built[20])
    );
    let (looks, changes) = work(app);
    app.update(|wb, _, _| wb.project_watch().expect("it is followed").loses());
    let started = Instant::now();
    app.advance(GATHERED);
    let took = started.elapsed();
    let (looked, changed) = work(app);
    assert_eq!(changed, changes, "the tree stays");
    println!("{} folders looked at in {:.1} ms", looked - looks, ms(took));
    let written = (0..WRITTEN).map(|n| format!(r"d{:04}\{n}.txt", n % FOLDERS));
    let written: Vec<String> = written.collect();
    let changes: Vec<_> = written.iter().map(|path| (What::Added, &**path)).collect();
    let started = Instant::now();
    reports(app, &changes);
    let took = started.elapsed();
    println!("{WRITTEN} changes compared and heard in {:.1} ms", ms(took));
}
