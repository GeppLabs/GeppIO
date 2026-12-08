//! A plugin's own data on disk (`DataFiles`) through the real engine: the ticker
//! (`plugins/ticker`) counts its starts in its own data, which a new host over the same data
//! folder finds, written by the background writer as the application's files are.

use std::path::Path;

use geppio_fs::disk::memory::MemoryDisk;
use geppio_fs::profile::locate;
use geppio_fs::{Profile, Writer};
use geppio_plugin_host::DataFiles;

use super::*;

const FOLDER: &str = r"C:\Temp\geppio-test-engine-data";
const APP_DATA: &str = r"C:\Users\x\AppData\Roaming";

/// A lab whose plugins keep their data in `profile`, through `writer`.
fn lab(profile: &Profile<MemoryDisk>, writer: &Writer<MemoryDisk>) -> Lab {
    let mut setup = setup(GrantStore::new());
    setup.data = Box::new(DataFiles::new(profile.clone(), Some(writer.clone())));
    Lab::with(Options {
        setup,
        ..Options::default()
    })
}

#[test]
fn a_plugins_own_data_survives_a_new_host_over_the_same_disk() {
    let lines = on_host_thread(|| {
        let disk = MemoryDisk::new();
        disk.add_folders(FOLDER).expect("a data folder");
        disk.add_folders(APP_DATA).expect("an app data folder");
        let location =
            locate::test(&disk, FOLDER, Path::new(r"C:\Temp"), Some(APP_DATA)).expect("located");
        let profile = Profile::new(disk.clone(), location).expect("a profile");
        let (writer, _failures) = Writer::start(profile.clone()).expect("the writer");
        let mut lines = Vec::new();
        for _ in 0..2 {
            let mut lab = lab(&profile, &writer);
            let ticker = lab.install(plugin!("ticker"));
            lab.start_up();
            lab.later(1_000);
            lines.extend(lab.lines(ticker));
            // Dropping the host hands its data over; the application then flushes the writer.
            drop(lab);
            assert!(writer.flush(Duration::from_secs(30)).complete);
        }
        lines
    });
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("start "))
            .collect::<Vec<_>>(),
        ["start 1 startup", "start 2 startup"]
    );
    assert!(
        lines.last().is_some_and(|line| line.starts_with("tick 2 ")),
        "{lines:?}"
    );
}
