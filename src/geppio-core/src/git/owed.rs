//! What Git is still to be asked after the disk changed through the application: about some
//! files alone, about the whole project, or both, the files first.

use std::collections::BTreeSet;

use super::limits::{SCOPED_PATHS, SCOPED_UNITS};
use super::status::relative_name;
use geppio_fs::name as names;

/// The questions waiting for Git. The files are names from the project's root, joined by `/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owed {
    paths: BTreeSet<String>,
    everything: bool,
}

impl Owed {
    /// One more file changed. A name Git is not asked about, or more names than one question
    /// takes ([`fits`]), turn the question into one about the whole project.
    pub fn path(&mut self, name: &str) {
        self.paths.insert(name.to_owned());
        if !fits(self.paths.iter()) {
            self.paths.clear();
            self.everything = true;
        }
    }

    /// Anything may have changed.
    pub fn everything(&mut self) {
        self.everything = true;
    }

    pub fn is_nothing(&self) -> bool {
        self.paths.is_empty() && !self.everything
    }

    /// Whether a question about the whole project waits, alone or behind the files.
    pub fn owes_everything(&self) -> bool {
        self.everything
    }

    /// The files owed, to be asked about now; what else is owed stays.
    pub fn take_paths(&mut self) -> Option<Vec<String>> {
        let paths = std::mem::take(&mut self.paths);
        (!paths.is_empty()).then(|| paths.into_iter().collect())
    }

    /// Whether anything is owed, to be asked now about the whole project: the answer covers
    /// the files owed until now too.
    pub fn take_everything(&mut self) -> bool {
        !std::mem::take(self).is_nothing()
    }
}

/// Whether one question takes `paths`: each a name Git is asked about ([`relative_name`]), at
/// most [`SCOPED_PATHS`] of them, and at most [`SCOPED_UNITS`] of command line, each counted
/// with a space and two quotes.
pub fn fits<'a>(mut paths: impl Iterator<Item = &'a String> + Clone) -> bool {
    let units: usize = paths.clone().map(|path| names::units(path) + 3).sum();
    paths.clone().count() <= SCOPED_PATHS
        && units <= SCOPED_UNITS
        && paths.all(|path| relative_name(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owing(names: &[&str]) -> Owed {
        let mut owed = Owed::default();
        for name in names {
            owed.path(name);
        }
        owed
    }

    /// Files join in one question, each once; the whole project waits behind them, and its
    /// question covers the files owed when it starts.
    #[test]
    fn owed_paths_join_and_everything_waits_behind_them() {
        let mut owed = owing(&["src/b.rs", "a.txt", "src/b.rs"]);
        assert!(!owed.owes_everything(), "files alone");
        owed.everything();
        assert!(owed.owes_everything());
        assert_eq!(
            owed.take_paths(),
            Some(vec!["a.txt".to_owned(), "src/b.rs".to_owned()])
        );
        assert!(!owed.is_nothing(), "the whole project is still owed");
        assert_eq!(owed.take_paths(), None);
        owed.path("c.txt");
        assert!(owed.take_everything());
        assert!(owed.is_nothing() && !owed.take_everything());
    }

    /// A name outside the rules, one file too many and names too long for a command line ask
    /// about the whole project; up to there they do not.
    #[test]
    fn what_one_question_cannot_take_asks_for_everything() {
        for refused in [".git/config", "a/../b", "", "nul.txt", "a\\b"] {
            let mut owed = owing(&["a.txt", refused]);
            assert_eq!(owed.take_paths(), None, "{refused:?}");
            assert!(owed.take_everything(), "{refused:?}");
        }
        let many: Vec<String> = (0..=SCOPED_PATHS).map(|n| format!("f{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(owing(&many).take_paths(), None);
        let most = owing(&many[..SCOPED_PATHS]).take_paths();
        assert_eq!(most.map(|paths| paths.len()), Some(SCOPED_PATHS));
        // Names of 1,997 units and their three each: twelve of them fill the line.
        let long: Vec<String> = (10..23)
            .map(|n| format!("{n}/{}", vec!["x".repeat(181); 11].join("/"))[..1997].to_owned())
            .collect();
        let long: Vec<&str> = long.iter().map(String::as_str).collect();
        assert_eq!(names::units(long[0]), 1997);
        assert_eq!(owing(&long).take_paths(), None);
        let most = owing(&long[..SCOPED_UNITS / 2000]).take_paths();
        assert_eq!(most.map(|paths| paths.len()), Some(12));
    }
}
