//! The application in a view test: the real [`Workbench`] in a 1280×800 test window, driven
//! through GeppUI's view-test kit ([`geppui::testing`]).
//!
//! [`open`] starts without a profile, so nothing is read from or written to disk. A change
//! the application saves at once (a region shown or hidden, outside Edit) is refused
//! without a profile and rolled back; a test of such a change opens with a disposable
//! [`Profile`] instead ([`open_with_profile`]). Reduced motion is on (a test turns it off
//! with `update_appearance`). The interface language is pt-BR whatever the machine's; a test
//! in English asks for it in its options. The kit's `read` and `update` reach the
//! `Workbench` entity. The test application context takes no asset source, so the
//! application's icons and images are laid out but not drawn.
#[cfg(test)]
mod drawn;
pub(crate) mod heard;
#[cfg(windows)]
pub(crate) mod in_place;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_app_core;
#[cfg(all(test, windows))]
mod tests_arguments;
#[cfg(test)]
mod tests_contributors;
#[cfg(all(test, windows))]
mod tests_document_conflict;
#[cfg(all(test, windows))]
mod tests_document_follow;
#[cfg(all(test, windows))]
mod tests_document_follow_orders;
#[cfg(all(test, windows))]
mod tests_document_follow_refused;
#[cfg(all(test, windows))]
mod tests_document_reload;
#[cfg(all(test, windows))]
mod tests_document_said;
#[cfg(test)]
mod tests_edit_said;
#[cfg(test)]
mod tests_explorer;
#[cfg(all(test, windows))]
mod tests_explorer_follow;
#[cfg(all(test, windows))]
mod tests_explorer_follow_orders;
#[cfg(test)]
mod tests_explorer_listing;
#[cfg(test)]
mod tests_explorer_listing_work;
#[cfg(test)]
mod tests_explorer_measure;
#[cfg(test)]
mod tests_explorer_numbers;
#[cfg(test)]
mod tests_explorer_said;
#[cfg(test)]
mod tests_explorer_saved;
#[cfg(test)]
mod tests_explorer_work;
#[cfg(test)]
mod tests_focus;
#[cfg(test)]
mod tests_git;
#[cfg(test)]
mod tests_git_fit;
#[cfg(test)]
mod tests_git_follow;
#[cfg(test)]
mod tests_git_held;
#[cfg(test)]
mod tests_git_many;
#[cfg(test)]
mod tests_git_running;
#[cfg(test)]
mod tests_git_written;
#[cfg(test)]
mod tests_ignored_last;
#[cfg(test)]
mod tests_layers;
#[cfg(test)]
mod tests_missing;
#[cfg(test)]
mod tests_notifications;
#[cfg(test)]
mod tests_own_order;
#[cfg(test)]
mod tests_quick_open;
#[cfg(test)]
pub(crate) mod tests_rest;
#[cfg(test)]
mod tests_rings;
#[cfg(test)]
mod tests_said;
#[cfg(test)]
mod tests_status;
#[cfg(test)]
mod tests_surfaces;
#[cfg(test)]
mod tests_through;
#[cfg(test)]
mod tests_toast;
#[cfg(test)]
mod tests_whole_lines;
#[cfg(test)]
mod tests_whose;
#[cfg(test)]
mod turned;

use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use crate::{options::Options, workbench::Workbench};

/// The window's content size in logical pixels.
pub const SIZE: (f32, f32) = (1280.0, 800.0);

/// Launch options of a test window: no profile (no persistence), zoom 1, reduced motion, and
/// pt-BR, so that a test runs in the same language on every machine.
pub fn options() -> Options {
    Options {
        profile: None,
        zoom: 1.0,
        reduced_motion: Some(true),
        language: Some(crate::i18n::Preference::PtBr),
        ..Options::default()
    }
}

/// Opens the Workbench with [`options`] and settles it.
pub fn open(cx: &mut TestAppContext) -> ViewTest<Workbench> {
    open_with(cx, options())
}

/// Opens the Workbench with [`options`] and the disposable `profile`. It has no writer: the
/// test scheduler of the UI framework refuses wake-ups from another thread, so the profile is
/// one made for tests ([`real_profile`]) and its writes run in place.
pub fn open_with_profile(cx: &mut TestAppContext, profile: &Profile) -> ViewTest<Workbench> {
    open_with(
        cx,
        Options {
            profile: Some(real_profile(&profile.0)),
            ..options()
        },
    )
}

/// Opens the Workbench with `options` and settles it.
pub fn open_with(cx: &mut TestAppContext, options: Options) -> ViewTest<Workbench> {
    ViewTest::open_with_keymap(cx, &crate::keymap::keymap(), SIZE, move |window, cx| {
        Workbench::new(&options, window, cx)
    })
}

/// A disposable profile: an empty `geppio-test-*` folder directly under the system temp
/// folder, removed with everything in it when dropped.
pub struct Profile(pub(crate) PathBuf);

impl Profile {
    pub fn create() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let temp = temp_folder();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let name = format!(
            "geppio-test-view-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = temp.join(name);
        std::fs::create_dir(&path).expect("a new profile folder");
        Self(path)
    }
}

impl Drop for Profile {
    /// Removes the folder through its verbatim spelling, so an entry whose name the plain
    /// spelling would rewrite (a trailing dot, which a test of a refused name makes) goes too.
    fn drop(&mut self) {
        let verbatim = PathBuf::from(format!(r"\\?\{}", self.0.display()));
        if std::fs::remove_dir_all(&verbatim).is_err() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// The resolved temp folder in its plain drive spelling, under which the tests make their
/// disposable folders.
pub fn temp_folder() -> PathBuf {
    let temp = std::fs::canonicalize(std::env::temp_dir()).expect("the temp folder exists");
    let text = temp.to_str().expect("the temp folder's path is Unicode");
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
}

/// Gives the file at `path` a creation time years ago. When the file then leaves its name, the
/// system gives that time to the next file that takes the name within some seconds, so a test
/// of it never depends on two files made in the same step of the clock.
#[cfg(windows)]
pub(crate) fn set_created(path: &std::path::Path) {
    let years_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    set_created_at(path, years_ago);
}

/// Gives the file at `path` the creation time `created`.
#[cfg(windows)]
pub(crate) fn set_created_at(path: &std::path::Path, created: std::time::SystemTime) {
    use std::os::windows::fs::FileTimesExt as _;
    let file = std::fs::File::options().write(true).open(path);
    file.and_then(|file| file.set_times(std::fs::FileTimes::new().set_created(created)))
        .expect("a creation time for a file of the test");
}

/// Runs `round` until the file that took a freed name in it got the creation time of the one that
/// had it, which `round` says. The system remembers the times of the names freed last, whoever
/// freed them: on a busy disk it may have forgotten this one, and the round proves nothing.
#[cfg(all(test, windows))]
pub(crate) fn until_a_freed_name_gives_its_time(round: impl FnMut() -> bool) {
    let given = std::iter::repeat_with(round).take(20).any(|given| given);
    assert!(
        given,
        "this volume gives no freed name's creation time, so nothing is proven"
    );
}

/// Runs a command of the system's shell (`mklink`, `attrib`) on `paths` of a test.
#[cfg(all(test, windows))]
pub(crate) fn run_command(arguments: &[&str], paths: &[&std::path::Path]) {
    let mut command = std::process::Command::new("cmd");
    command.arg("/c").args(arguments).args(paths);
    let done = command.output().is_ok_and(|done| done.status.success());
    assert!(done, "{arguments:?} must succeed in the temp folder");
}

/// A file of a test that nobody may open, until this is dropped: the test's folder can be removed
/// then, also after a failure. It is dropped before the folder's own guard.
#[cfg(all(test, windows))]
pub(crate) struct Denied(PathBuf);

#[cfg(all(test, windows))]
impl Denied {
    /// Everyone loses the right to wait on the file, which any open by its path asks for.
    pub(crate) fn new(path: &std::path::Path) -> Self {
        let inside = path.strip_prefix(temp_folder()).ok();
        let folder = inside.and_then(|inside| inside.iter().next()?.to_str());
        let own = folder.is_some_and(|folder| folder.starts_with("geppio-"));
        assert!(own, "only a file of a test's own folder");
        let denied = Self(path.to_owned());
        assert!(denied.change(["/deny", "*S-1-1-0:(S)"]), "icacls");
        assert_eq!(
            crate::host_fs::status(path.to_str().expect("a Unicode path")),
            Err(geppio_core::explorer::ExplorerError::Unavailable),
            "a process that uses the right to back files up can open it"
        );
        denied
    }

    /// Changes who may do what with the file; whether the system did.
    fn change(&self, change: [&str; 2]) -> bool {
        let system = std::env::var_os("SystemRoot").expect("the system's folder");
        let icacls = PathBuf::from(system).join(r"System32\icacls.exe");
        let done = std::process::Command::new(icacls)
            .arg(&self.0)
            .args(change)
            .output();
        done.is_ok_and(|done| done.status.success())
    }
}

#[cfg(all(test, windows))]
impl Drop for Denied {
    fn drop(&mut self) {
        self.change(["/remove:d", "*S-1-1-0"]);
    }
}

/// The data folder at `path`, an existing `geppio-test-*` folder directly under
/// [`temp_folder`], on the real disk, written from any thread (tests that drive it without a
/// writer).
pub fn real_profile(path: &std::path::Path) -> geppio_fs::Profile {
    geppio_fs::Profile::unbound(geppio_fs::RealDisk, location(path)).expect("a data folder")
}

/// As [`real_profile`], written only by the writer that serves it, as the application's is.
pub fn served_profile(path: &std::path::Path) -> geppio_fs::Profile {
    geppio_fs::Profile::new(geppio_fs::RealDisk, location(path)).expect("a data folder")
}

/// Where the data folder of a test is, once it was found to be one.
fn location(path: &std::path::Path) -> geppio_fs::profile::locate::Location {
    let text = path.to_str().expect("a Unicode test folder");
    let app_data = std::env::var("APPDATA").ok();
    geppio_fs::profile::locate::test(
        &geppio_fs::RealDisk,
        text,
        &temp_folder(),
        app_data.as_deref(),
    )
    .expect("a disposable test folder")
}

/// A disk in memory for the tests.
pub type MemoryDisk = geppio_fs::disk::memory::MemoryDisk;

/// The roaming folder of the in-memory disks of [`memory_profile`].
pub const MEMORY_APP_DATA: &str = r"C:\Users\x\AppData\Roaming";

/// A data folder on a new in-memory disk: `C:\Temp\geppio-test-<tag>`, beside a roaming
/// folder ([`MEMORY_APP_DATA`]), written from any thread (tests that drive it without a
/// writer).
pub fn memory_profile(tag: &str) -> (MemoryDisk, geppio_fs::Profile<MemoryDisk>) {
    let disk = MemoryDisk::new();
    let path = format!(r"C:\Temp\geppio-test-{tag}");
    for folder in [path.as_str(), MEMORY_APP_DATA] {
        disk.add_folders(folder)
            .expect("a folder on the in-memory disk");
    }
    let temp = std::path::Path::new(r"C:\Temp");
    let location = geppio_fs::profile::locate::test(&disk, &path, temp, Some(MEMORY_APP_DATA))
        .expect("a disposable test folder");
    let profile = geppio_fs::Profile::unbound(disk.clone(), location).expect("a data folder");
    (disk, profile)
}
