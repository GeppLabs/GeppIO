//! A path below a watched folder, and whether a path that the watch reported is that one. The
//! system compares names whatever their letter case, and a program that goes by the short names
//! of files and folders has them reported.

use geppio_platform::watch::same_path;

/// The longest name the system gives a file besides its own (`EXAMPL~1.TXT`).
const SHORT_NAME: usize = 12;

/// The length of `path` in the system's units: letter case never changes it, so most paths are
/// told apart by it alone.
fn units(path: &str) -> usize {
    path.encode_utf16().count()
}

/// A path below the watched folder; empty for that folder itself.
#[derive(Clone, PartialEq)]
pub(super) struct Below {
    pub(super) path: String,
    pub(super) units: usize,
}

impl Below {
    pub(super) fn new(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            units: units(path),
        }
    }

    /// Whether `reported` is this path or, by short names, can be.
    pub(super) fn is(&self, reported: &Reported<'_>) -> bool {
        if reported.is_short {
            by_short_names(reported.path, &self.path)
        } else {
            reported.units == self.units && same_path(reported.path, &self.path)
        }
    }
}

/// A path as the watch reported it.
pub(super) struct Reported<'a> {
    path: &'a str,
    pub(super) units: usize,
    /// A part of it can be the short name of another one, so it may be several paths.
    pub(super) is_short: bool,
}

impl<'a> Reported<'a> {
    pub(super) fn new(path: &'a str) -> Self {
        Self {
            path,
            units: units(path),
            is_short: path.split('\\').any(is_short),
        }
    }
}

/// Whether `part` can be the short name of another one.
fn is_short(part: &str) -> bool {
    let number = |(_, after): (&str, &str)| after.starts_with(|c: char| c.is_ascii_digit());
    part.chars().count() <= SHORT_NAME && part.rsplit_once('~').is_some_and(number)
}

/// Whether the reported `path`, which has short names, can be `own`. Only the names of what is
/// followed are known here, so a short name may be any of them, and a wrong guess costs one look.
/// The watched folder has no name here, so none is short for it.
fn by_short_names(path: &str, own: &str) -> bool {
    let mut parts = own.split('\\');
    let fits = path.split('\\').all(|path| {
        let own = parts.next().filter(|own| !own.is_empty());
        own.is_some_and(|own| is_short(path) || same_path(path, own))
    });
    fits && parts.next().is_none()
}
