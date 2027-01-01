//! The list of projects on a disk in memory, with folders that a table names. The file is in
//! `file.rs`, what waits and the preference in `waiting.rs`, trust and copied drives in
//! `trust.rs`, what the person decides in `decisions.rs`, what the plugins see in `plugins.rs`.
//! The windows, on the real disk, are in `explorer_view/opening/tests.rs`.

mod decisions;
mod file;
pub(crate) mod plugins;
mod trust;
mod waiting;

use std::cell::Cell;
use std::collections::BTreeMap;

use geppio_core::explorer::FileId;
use geppio_core::explorer::listing::StatKind;
use geppio_core::projects::{Creator, PROJECTS, Project, Trust};
use geppio_fs::ListedName;
use geppio_fs::disk::memory::Step as DiskStep;
use geppio_fs::path::native::ancestors;

use super::*;
use crate::testkit::{MemoryDisk, memory_profile};

const NOW: u64 = 1_766_275_200_000;
/// Far more than an answer of the table takes.
const BOUND: Duration = Duration::from_secs(60);

/// The folders there are, by path; a link has [`LINK`]. Clones share them.
#[derive(Clone, Default)]
struct Drives(Arc<Mutex<BTreeMap<String, u64>>>);

const LINK: u64 = u64::MAX;

impl Drives {
    /// The folder of the index `index` is at `path`. A folder above that is not there yet gets an
    /// index of its own.
    fn put(&self, path: &str, index: u64) {
        let mut folders = self.0.lock().unwrap();
        for (above, _) in ancestors(path).skip(1) {
            let next = 1000 + folders.len() as u64;
            folders.entry(above.to_owned()).or_insert(next);
        }
        folders.insert(path.to_owned(), index);
    }

    fn remove(&self, path: &str) {
        self.0.lock().unwrap().remove(path);
    }

    /// The folder at `from`, with the index it has, is at `to`.
    fn rename(&self, from: &str, to: &str) {
        let index = self.0.lock().unwrap().remove(from).unwrap();
        self.put(to, index);
    }

    fn at(&self, path: &str) -> Option<Stat> {
        let index = *self.0.lock().unwrap().get(path)?;
        Some(Stat {
            kind: if index == LINK {
                StatKind::Link
            } else {
                StatKind::Directory
            },
            links: 1,
            identity: FileId {
                volume: 7,
                index,
                created: 1000,
            },
        })
    }

    fn chain(&self, path: &str) -> String {
        let folder = Inspected::inspect(path, &mut self.clone()).unwrap();
        folder.folder().chain().to_owned()
    }
}

impl ExplorerFs for Drives {
    type Dir = ();
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        self.at(path).ok_or(ExplorerError::Unavailable)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        Ok(path.to_owned())
    }
    fn open_dir(&mut self, _: &str, _: FileId) -> Result<(), ExplorerError> {
        Err(ExplorerError::Unavailable)
    }
    fn next_entry(&mut self, (): &mut ()) -> Option<Result<ListedName, ExplorerError>> {
        None
    }
}

/// A run of the application with one window.
struct Run {
    disk: MemoryDisk,
    drives: Drives,
    projects: Projects<MemoryDisk>,
    window: Window<MemoryDisk>,
    /// The path of the list's file.
    file: String,
    /// The moment of the last opening: each one is a second later.
    now: Cell<u64>,
}

impl Run {
    fn new(tag: &str) -> Self {
        let (disk, profile) = memory_profile(tag);
        Self::on(disk, Drives::default(), Projects::new(Some(profile), None))
    }

    fn on(disk: MemoryDisk, drives: Drives, projects: Projects<MemoryDisk>) -> Self {
        let profile = projects.profile.as_ref();
        let file = profile.map(|profile| profile.file_path(ProfileFile::Projects).unwrap());
        Self {
            disk,
            drives,
            window: projects.window(),
            projects,
            file: file.map_or_else(String::new, |file| file.as_str().to_owned()),
            now: Cell::new(NOW),
        }
    }

    /// Another run on the same disk: the next one, or a second one beside this.
    fn another(&self) -> Self {
        let projects = Projects::new(self.projects.profile.clone(), None);
        let run = Self::on(self.disk.clone(), self.drives.clone(), projects);
        run.now.set(self.now.get());
        run
    }

    /// The window opens the folder at `path` a second after the last one.
    fn opens(&self, path: &str, remember: bool) -> Registering<MemoryDisk> {
        self.now.set(self.now.get() + 1000);
        let opened = OpenedFolder {
            path: path.to_owned(),
            chain: self.drives.chain(path),
            remember,
        };
        self.window.opens(opened, self.now.get())
    }

    fn register(&self, registering: &Registering<MemoryDisk>) -> bool {
        let drives = self.drives.clone();
        let status = move |path: &str| Ok(drives.at(path));
        registering.run(&mut self.drives.clone(), status, BOUND)
    }

    fn open(&self, path: &str) {
        self.register(&self.opens(path, true));
    }

    /// The same with "Remember project and saved tabs" off.
    fn open_unremembered(&self, path: &str) {
        self.register(&self.opens(path, false));
    }

    /// The paths of this run's list.
    fn listed(&self) -> Option<Vec<String>> {
        self.projects.readable().as_ref().map(paths)
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        self.disk.file(&self.file)
    }

    /// The list that the file holds.
    fn saved(&self) -> Index {
        Index::read(&self.bytes().unwrap_or_default()).unwrap()
    }

    /// Another program puts `text` in the place of the file.
    fn rewrite(&self, text: &[u8]) {
        if self.disk.exists(&self.file) {
            self.disk.write_file(&self.file, text).unwrap();
        } else {
            self.disk.add_file(&self.file, text).unwrap();
        }
    }

    /// The file says that the person trusts every project of it, as another running copy of the
    /// application would have written it.
    fn trust_all(&self) {
        let text = String::from_utf8(self.bytes().unwrap()).unwrap();
        self.rewrite(trusting(&text).as_bytes());
        assert!(trusts(&self.saved(), 0));
    }

    /// The next `times` writes of the file fail.
    fn fail_writes(&self, times: u32) {
        let done = self.disk.count(DiskStep::Write);
        for nth in 1..=times {
            self.disk.fail(DiskStep::Write, done + nth);
        }
    }

    /// The number of the `nth` reading of the list from here on, for an opening that the file may
    /// get while nothing is written: the session's file is read before the list each time.
    fn reading(&self, nth: u32) -> u32 {
        self.disk.count(DiskStep::Read) + 2 * nth
    }

    /// The problems the person was not told yet, who is told now.
    fn problems(&self) -> Vec<Problem> {
        let next = || self.projects.take_problem();
        std::iter::from_fn(next).take(4).collect()
    }
}

fn trusting(text: &str) -> String {
    text.replace(r#""trust":"restricted""#, r#""trust":"trusted""#)
}

/// Whether the project at `at` in the list is recorded as trusted.
fn trusts(index: &Index, at: usize) -> bool {
    index.projects()[at].recorded_trust() == Trust::Trusted
}

fn paths(index: &Index) -> Vec<String> {
    let path = |project: &Project| project.folder().path().to_owned();
    index.projects().iter().map(path).collect()
}

const APP: &str = r"C:\work\app";
const SITE: &str = r"C:\work\site";

#[test]
fn a_folder_is_registered_once_by_its_identity() {
    let run = Run::new("projects-once");
    run.drives.put(APP, 11);
    run.open(APP);
    let first = run.saved();
    assert_eq!(paths(&first), [APP]);
    run.open(APP);
    let again = run.saved();
    assert_eq!(again.projects()[0].id(), first.projects()[0].id());
    assert_eq!(again.projects()[0].opened_ms(), Some(NOW + 2000));
    run.drives.rename(APP, SITE);
    run.open(SITE);
    let renamed = run.saved();
    assert_eq!(paths(&renamed), [SITE]);
    assert_eq!(renamed.projects()[0].id(), first.projects()[0].id());
    assert_eq!(renamed.projects()[0].created_ms(), NOW + 1000);
    assert_eq!(run.projects.readable(), Some(renamed));
}

/// The path is looked at again later than the window opened it.
#[test]
fn a_folder_that_took_the_path_is_not_registered_as_the_open_one() {
    let run = Run::new("projects-took");
    for index in [11, 12] {
        run.drives.put(APP, 11);
        let registering = run.opens(APP, true);
        run.drives.put(APP, index);
        // The folder above is another one, which the folder's own identity does not say.
        if index == 11 {
            run.drives.put(r"C:\work", 99);
        }
        assert!(!run.register(&registering), "nothing was read");
        assert_eq!((run.listed(), run.bytes()), (None, None), "{index}");
    }
    run.drives.remove(APP);
    run.drives.put(SITE, 12);
    let registering = run.opens(SITE, true);
    run.drives.remove(SITE);
    run.register(&registering);
    assert_eq!((run.listed(), run.bytes()), (None, None));
}

/// Whoever asks for the list, the interface among them, never waits for a drive or the disk.
#[test]
fn the_list_is_free_while_a_drive_is_asked() {
    struct Asking<'a>(&'a Run, usize);
    impl ExplorerFs for Asking<'_> {
        type Dir = ();
        fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
            assert!(self.0.projects.list.try_lock().is_ok());
            self.1 += 1;
            self.0.drives.clone().lstat(path)
        }
        fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
            assert!(self.0.projects.list.try_lock().is_ok());
            Ok(path.to_owned())
        }
        fn open_dir(&mut self, _: &str, _: FileId) -> Result<(), ExplorerError> {
            Err(ExplorerError::Unavailable)
        }
        fn next_entry(&mut self, (): &mut ()) -> Option<Result<ListedName, ExplorerError>> {
            None
        }
    }
    let run = Run::new("projects-free");
    run.drives.put(APP, 11);
    run.open(APP);
    run.trust_all();
    run.drives.rename(APP, SITE);
    let registering = run.opens(SITE, true);
    assert!(run.projects.working());
    let (list, drives) = (Arc::clone(&run.projects.list), run.drives.clone());
    let status = move |path: &str| {
        assert!(list.try_lock().is_ok());
        Ok(drives.at(path))
    };
    let mut asking = Asking(&run, 0);
    registering.run(&mut asking, status, BOUND);
    assert_eq!(asking.1, 3, "the folder and the two above it");
    // An answer that failed there would have ended the trust.
    assert!(trusts(&run.saved(), 0));
    assert!(run.projects.writing());
    drop(registering);
    assert!(!run.projects.working() && !run.projects.writing());
    let looks = run.projects.works();
    assert!(run.projects.working() && !run.projects.writing());
    drop(looks);
    assert!(!run.projects.working());
}

/// Each registration of a run is one job of the writer, and the drive is asked outside it.
#[test]
fn the_file_is_written_on_the_writer_which_no_drive_holds() {
    let (disk, _) = memory_profile("projects-writer");
    let folder = r"C:\Temp\geppio-test-projects-writer";
    let temp = std::path::Path::new(r"C:\Temp");
    let app_data = Some(crate::testkit::MEMORY_APP_DATA);
    let place = geppio_fs::profile::locate::test(&disk, folder, temp, app_data).unwrap();
    let profile = Profile::new(disk.clone(), place).unwrap();
    let (writer, _failures) = Writer::start(profile.clone()).unwrap();
    let projects = Projects::new(Some(profile), Some(writer.clone()));
    let run = Run::on(disk, Drives::default(), projects);
    run.drives.put(APP, 11);
    run.open(APP);
    run.trust_all();
    run.drives.rename(APP, SITE);
    let registering = run.opens(SITE, true);
    // Another window opens a folder meanwhile, and is not held either.
    let third = r"C:\work\third";
    run.drives.put(third, 13);
    let opened = OpenedFolder {
        path: third.to_owned(),
        chain: run.drives.chain(third),
        remember: true,
    };
    let (projects, drives) = (run.projects.clone(), run.drives.clone());
    let idle = move |path: &str| {
        // The job that asked for the look may be giving its place back.
        assert!(writer.flush(BOUND).complete);
        if path == APP {
            let window = projects.window();
            let registering = window.opens(opened.clone(), NOW);
            registering.run(&mut drives.clone(), |_| Ok(None), BOUND);
        }
        Ok(drives.at(path))
    };
    registering.run(&mut run.drives.clone(), idle, BOUND);
    assert_eq!(paths(&run.saved()), [SITE, third]);
    assert!(trusts(&run.saved(), 0), "the writer was free");
    let writers = run.disk.writers();
    let own = |thread: &&String| **thread == geppio_fs::writer::THREAD;
    assert_eq!(
        writers.iter().filter(own).count(),
        writers.len(),
        "{writers:?}"
    );
}

/// With the list full, what a window has open stays, and what it closed may leave.
#[test]
fn a_project_open_in_a_window_never_leaves_the_list() {
    let path = |n: usize| format!(r"C:\work\{n}");
    let run = Run::new("projects-full");
    for n in 0..=PROJECTS + 1 {
        run.drives.put(&path(n), 5000 + n as u64);
    }
    // The first folder stays open in a second window.
    let second = run.projects.window();
    let first = OpenedFolder {
        path: path(0),
        chain: run.drives.chain(&path(0)),
        remember: true,
    };
    run.register(&second.opens(first, NOW));
    let mut full = run.saved();
    for n in 1..PROJECTS {
        let folder = Inspected::inspect(&path(n), &mut run.drives.clone()).unwrap();
        let (by, id) = (Creator::GeppioCode, new_id().unwrap());
        let added = full.register(folder, by, &[], id, NOW + n as u64);
        assert!(added.is_ok_and(|added| added.added));
    }
    run.rewrite(full.serialize().unwrap().as_bytes());
    run.open(&path(PROJECTS));
    let listed = run.listed().unwrap();
    assert_eq!(listed.len(), PROJECTS);
    assert!(listed.contains(&path(0)) && !listed.contains(&path(1)));
    // Without a place in the list the folder is open and works, and nobody has to be told.
    run.trust_all();
    let full = run.bytes();
    run.drives.put(SITE, 12);
    run.open(SITE);
    assert_eq!((run.bytes(), run.problems()), (full, vec![]));
    assert!(!run.listed().unwrap().contains(&SITE.to_owned()));
    let text = String::from_utf8(run.bytes().unwrap()).unwrap();
    run.rewrite(
        text.replace(r#""trust":"trusted""#, r#""trust":"restricted""#)
            .as_bytes(),
    );
    // Its window closes.
    drop(second);
    run.open(&path(PROJECTS + 1));
    let listed = run.listed().unwrap();
    assert!(!listed.contains(&path(0)) && listed.contains(&path(2)));
}

/// A window that opened another folder, or closed its own, has no project of an earlier opening.
#[test]
fn a_late_registration_gives_the_window_no_project() {
    let run = Run::new("projects-late");
    run.drives.put(APP, 11);
    run.drives.put(SITE, 12);
    let open = || run.projects.open();
    let first = run.opens(APP, true);
    let second = run.opens(SITE, true);
    run.register(&second);
    let site = run.saved().projects()[0].id().clone();
    assert_eq!(open(), std::slice::from_ref(&site));
    run.register(&first);
    assert_eq!(paths(&run.saved()), [SITE, APP], "both were opened");
    assert_eq!(open(), [site]);
    run.window.closes();
    assert!(open().is_empty());
    let third = run.opens(APP, true);
    run.window.closes();
    run.register(&third);
    assert!(open().is_empty());
}

/// The window closes while its folder is on its way to the list.
#[test]
fn a_window_that_closed_meanwhile_holds_no_project() {
    let Run {
        drives, projects, ..
    } = &Run::new("projects-window");
    drives.put(APP, 11);
    let opened = OpenedFolder {
        path: APP.to_owned(),
        chain: drives.chain(APP),
        remember: true,
    };
    let window = projects.window();
    let registering = window.opens(opened, NOW);
    drop(window);
    registering.run(&mut drives.clone(), |_| Ok(None), BOUND);
    assert_eq!(projects.readable().as_ref().map(paths).unwrap(), [APP]);
    assert!(projects.open().is_empty());
}

/// The bounds that the documents and the texts say.
#[test]
fn the_bounds_of_one_registration() {
    assert_eq!((READINGS, LOOKS), (4, 2));
    assert_eq!(LOOK, Duration::from_secs(15));
    assert_eq!(FILE, ProfileFile::Projects.name());
    for (error, failed) in [
        (FsError::Link, Failed::ForGood),
        (FsError::Kind, Failed::ForGood),
        (FsError::HardLinked, Failed::ForGood),
        (FsError::TooLarge, Failed::ForGood),
        (FsError::Changed, Failed::ForNow),
        (FsError::Refused, Failed::ForNow),
        (FsError::Unconfirmed, Failed::ForNow),
        (FsError::Io, Failed::ForNow),
    ] {
        assert_eq!(Failed::from(error), failed);
    }
}

#[test]
fn no_debug_form_holds_a_path_or_an_identity() {
    let run = Run::new("projects-debug");
    run.drives.put(r"C:\secret\client", 1234567);
    let registering = run.opens(r"C:\secret\client", false);
    run.register(&registering);
    run.rewrite(b"damaged");
    run.open(r"C:\secret\client");
    assert_eq!(run.listed(), None);
    let forms = [
        format!("{:?} {:?}", run.projects, registering.opened),
        format!("{:?}", run.projects.take_problem()),
    ];
    for form in forms {
        let form = form.to_lowercase();
        for piece in ["secret", "client", "1234567"] {
            assert!(!form.contains(piece), "{form}");
        }
    }
}

#[test]
fn a_new_id_is_one_of_the_list_and_never_the_same() {
    let ids: std::collections::BTreeSet<_> = (0..100).map(|_| new_id().unwrap()).collect();
    assert_eq!(ids.len(), 100);
}
