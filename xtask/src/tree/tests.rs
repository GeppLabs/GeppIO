use std::path::PathBuf;

use super::*;
use crate::inputs::library_entries;

/// A temporary folder with a repository's folder in it, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let own = format!("geppio-xtask-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(own);
        std::fs::create_dir_all(folder.join("Repository")).expect("scratch folder");
        Self(folder)
    }

    fn file(&self, path: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().expect("a file's folder")).expect("folder");
        std::fs::write(path, "").expect("file");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn paths(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.path.as_str()).collect()
}

/// The repository's own walk leaves the skipped names out; under GeppUI's libraries they are
/// listed, for `check policy` to refuse, and never entered.
#[test]
fn a_walk_lists_the_skipped_names_only_under_the_libraries() {
    let scratch = Scratch::new("tree");
    for file in [
        "GeppUI/src/geppui/.git",
        "GeppUI/src/geppui/src/lib.rs",
        "GeppUI/src/geppui/src/target/mod.rs",
        "GeppUI/target/debug/a.rs",
        "Repository/.local/a.rs",
        "Repository/src/a.rs",
        "Repository/target/debug/a.rs",
    ] {
        scratch.file(file);
    }
    let repository = scratch.0.join("Repository");
    assert_eq!(paths(&walk(&repository).unwrap()), ["src", "src/a.rs"]);
    assert_eq!(
        paths(&library_entries(&repository).unwrap()),
        [
            "../GeppUI/src/geppui",
            "../GeppUI/src/geppui/.git",
            "../GeppUI/src/geppui/src",
            "../GeppUI/src/geppui/src/lib.rs",
            "../GeppUI/src/geppui/src/target",
        ]
    );
}

#[test]
fn an_entry_is_skipped_by_its_whole_name() {
    for path in ["target", "a/.git", "../a/b/.local"] {
        assert!(is_skipped(path), "{path}");
    }
    for path in ["targets", "target/a.rs", "a/.gitignore", "a/Target", ""] {
        assert!(!is_skipped(path), "{path}");
    }
}
