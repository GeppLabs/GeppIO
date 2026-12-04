//! The application in a view test: the real [`Workbench`] in a 1280×800 test window, driven
//! through GeppUI's view-test kit ([`geppui::testing`]).
//!
//! [`open`] starts without a profile, so nothing is read from or written to disk. A change
//! the application saves at once (a region shown or hidden, outside Edit) is refused
//! without a profile and rolled back; a test of such a change opens with a disposable
//! [`Profile`] instead ([`open_with_profile`]). Reduced motion is on (a test turns it off
//! with `update_appearance`). The kit's `read` and `update` reach the `Workbench` entity.
//! The test application context takes no asset source, so the application's icons and
//! images are laid out but not drawn.
mod tests;

use std::{
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

use geppui::testing::ViewTest;
use gpui::TestAppContext;

use crate::{options::Options, workbench::Workbench};

/// The window's content size in logical pixels.
pub const SIZE: (f32, f32) = (1280.0, 800.0);

/// Launch options of a test window: no profile (no persistence), zoom 1, reduced motion.
pub fn options() -> Options {
    Options {
        profile: None,
        zoom: 1.0,
        reduced_motion: Some(true),
        ..Options::default()
    }
}

/// Opens the Workbench with [`options`] and settles it.
pub fn open(cx: &mut TestAppContext) -> ViewTest<Workbench> {
    open_with(cx, options())
}

/// Opens the Workbench with [`options`] and the disposable `profile`.
pub fn open_with_profile(cx: &mut TestAppContext, profile: &Profile) -> ViewTest<Workbench> {
    open_with(
        cx,
        Options {
            profile: Some(profile.0.clone()),
            ..options()
        },
    )
}

fn open_with(cx: &mut TestAppContext, options: Options) -> ViewTest<Workbench> {
    ViewTest::open(cx, SIZE, move |window, cx| {
        Workbench::new(&options, window, cx)
    })
}

/// A disposable profile: an empty `geppio-test-*` folder directly under the system temp
/// folder, removed with everything in it when dropped.
pub struct Profile(PathBuf);

impl Profile {
    pub fn create() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let temp = std::fs::canonicalize(std::env::temp_dir()).expect("the temp folder exists");
        let text = temp.to_str().expect("the temp folder's path is Unicode");
        let temp = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text));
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
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
