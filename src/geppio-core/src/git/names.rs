//! The names the index holds, as the disk compares them: whether Git, asked about one file by
//! the name the disk gives it, finds what the index says of it.
//!
//! The disk takes two spellings of a letter for one name; Git takes them for two names, or
//! joins them for ASCII letters only (`core.ignorecase`). Asked about a file by a spelling that
//! the index does not have, Git answers nothing, or answers about another name.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use super::listing::Tracked;

/// `name` in the one form all its spellings share: each character in lowercase by itself. (A
/// whole word in lowercase is not one form: a capital sigma at its end becomes another letter
/// than elsewhere.)
pub fn fold(name: &str) -> String {
    name.chars().flat_map(char::to_lowercase).collect()
}

/// What stands in the index under a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A folder on the way to an entry.
    Folder,
    /// A file or a link, in conflict or not, or a submodule in conflict.
    File,
    Submodule,
    /// More than one spelling, or a folder and an entry.
    Several,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    /// Its spelling, where it is not the folded one.
    spelled: Option<Box<str>>,
    kind: Kind,
}

/// How Git can be asked about a file that the disk has under a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// By that name: the index has it so, or has nothing there.
    AsNamed,
    /// Not at all: it is inside a submodule, whose files Git's status leaves out.
    InSubmodule,
    /// Not alone: the index spells it in another way, or has a file where the disk has a
    /// folder, or a folder or a submodule where the disk has the file.
    Otherwise,
}

/// The names of the index and of the folders on the way to them.
#[derive(Clone, Debug, Default)]
pub struct Names(HashMap<String, Held>);

impl Names {
    pub fn of(tracked: &[Tracked]) -> Self {
        let mut names = Self::default();
        // Most entries come after one of the same folder.
        let mut last = "";
        for entry in tracked {
            let folder = entry.name.rfind('/').map_or("", |at| &entry.name[..at]);
            if folder != last {
                for name in prefixes(&entry.name) {
                    names.hold(name, Kind::Folder);
                }
                last = folder;
            }
            let submodule = entry.submodule();
            names.hold(
                &entry.name,
                if submodule {
                    Kind::Submodule
                } else {
                    Kind::File
                },
            );
        }
        names
    }

    fn hold(&mut self, name: &str, kind: Kind) {
        let folded = fold(name);
        let spelled = (folded != name).then(|| name.into());
        let held = Held { spelled, kind };
        match self.0.entry(folded) {
            Entry::Vacant(place) => {
                place.insert(held);
            }
            Entry::Occupied(mut place) => {
                if *place.get() != held {
                    place.get_mut().kind = Kind::Several;
                }
            }
        }
    }

    /// What stands under `name`, and whether that is its one spelling.
    fn at(&self, name: &str) -> Option<(Kind, bool)> {
        let folded = fold(name);
        let held = self.0.get(&folded)?;
        let spelled = held.spelled.as_deref().unwrap_or(&folded);
        Some((held.kind, spelled == name))
    }

    /// How Git can be asked about the file `name`, spelled as the disk spells it.
    pub fn find(&self, name: &str) -> Found {
        for folder in prefixes(name) {
            match self.at(folder) {
                // Nor anything below it.
                None => return Found::AsNamed,
                Some((Kind::Folder, true)) => {}
                Some((Kind::Submodule, true)) => return Found::InSubmodule,
                Some(_) => return Found::Otherwise,
            }
        }
        match self.at(name) {
            None | Some((Kind::File, true)) => Found::AsNamed,
            Some(_) => Found::Otherwise,
        }
    }

    /// The index's folders that Git reads when it is asked about the file `name`, although they
    /// are not on the way to it: Git compares two names as far as the shorter one goes, so it
    /// goes into `foo` and into `foo.txt.d`, with every folder in it, to look for `foo.txt`.
    /// Each comes after the folder it is in. `None`: the index spells one of them in several
    /// ways.
    pub fn beside(&self, name: &str) -> Option<Vec<&str>> {
        let name = fold(name);
        let continues = |longer: &str, shorter: &str| longer.starts_with(shorter);
        let mut found = Vec::new();
        for (folded, held) in &self.0 {
            let on_the_way = name[..]
                .strip_prefix(&folded[..])
                .is_some_and(|rest| rest.starts_with('/'));
            if on_the_way || !(continues(folded, &name) || continues(&name, folded)) {
                continue;
            }
            match held.kind {
                Kind::Folder => found.push(held.spelled.as_deref().unwrap_or(folded)),
                Kind::Several => return None,
                Kind::File | Kind::Submodule => {}
            }
        }
        found.sort_unstable();
        Some(found)
    }
}

/// The folders on the way to `name`, from the first one down.
fn prefixes(name: &str) -> impl Iterator<Item = &str> {
    name.match_indices('/').map(|(at, _)| &name[..at])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(mode: &str, name: &str, stage: u8) -> Tracked {
        Tracked {
            mode: mode.to_owned(),
            name: name.to_owned(),
            stage,
            skipped: false,
        }
    }

    fn files(names: &[&str]) -> Vec<Tracked> {
        let files = names.iter().map(|name| entry("100644", name, 0));
        files.collect()
    }

    /// A name is found under its own spelling, or nowhere; another spelling of the file or of
    /// a folder on its way is told apart, in any script, and so is an index with two.
    #[test]
    fn names_find_another_spelling() {
        let accented = "\u{c9}cole/a.txt";
        let sigma = "docs/a\u{3a3}";
        let names = Names::of(&files(&["App/main.rs", "Read.txt", sigma, accented]));
        for (name, found) in [
            ("App/main.rs", Found::AsNamed),
            ("App/new.rs", Found::AsNamed),
            ("new/app/main.rs", Found::AsNamed),
            ("app/main.rs", Found::Otherwise),
            ("app/new.rs", Found::Otherwise),
            ("App/Main.rs", Found::Otherwise),
            ("read.txt", Found::Otherwise),
            (accented, Found::AsNamed),
            ("\u{e9}cole/a.txt", Found::Otherwise),
            (sigma, Found::AsNamed),
            // The two small forms of the letter: one word's end writes the second.
            ("docs/a\u{3c3}", Found::Otherwise),
        ] {
            assert_eq!(names.find(name), found, "{name}");
        }
        let both = Names::of(&files(&["App/a.txt", "app/b.txt", "x.txt"]));
        assert_eq!(both.find("App/a.txt"), Found::Otherwise);
        assert_eq!(both.find("x.txt"), Found::AsNamed);
    }

    /// A file inside a submodule is one only under the submodule's own name; an entry where the
    /// disk has a folder, a folder or a submodule where it has the file, and a submodule in
    /// conflict are not asked about alone.
    #[test]
    fn names_find_a_submodule_and_what_changed_its_kind() {
        let mut tracked = vec![entry("160000", "Mod", 0)];
        tracked.extend([1, 2, 3].map(|stage| entry("160000", "broken", stage)));
        tracked.extend(files(&["dir/a.txt", "file"]));
        let names = Names::of(&tracked);
        for (name, found) in [
            ("Mod/a.txt", Found::InSubmodule),
            ("Mod/deep/a.txt", Found::InSubmodule),
            ("mod/a.txt", Found::Otherwise),
            ("Mod", Found::Otherwise),
            ("broken/a.txt", Found::Otherwise),
            ("file/a.txt", Found::Otherwise),
            ("dir", Found::Otherwise),
            ("dir/a.txt", Found::AsNamed),
        ] {
            assert_eq!(names.find(name), found, "{name}");
        }
    }

    /// Lowercasing by character joins what lowercasing the word keeps apart.
    #[test]
    fn each_character_folds_by_itself() {
        let (capital, small, last) = ("a\u{3a3}", "a\u{3c3}", "a\u{3c2}");
        assert_eq!(capital.to_lowercase(), last, "the control");
        assert_eq!(fold(capital), small);
        assert_eq!(fold("Src/MAIN.rs"), "src/main.rs");
    }

    /// The folders that Git reads beside the way to a file: those whose name continues the
    /// file's or that the file's continues, at any depth and in any letter case, but none on the
    /// way, no file and no submodule. One spelled in several ways cannot be told.
    #[test]
    fn names_find_the_folders_beside_a_file() {
        let index = Names::of(&files(&[
            "foo/a.txt",
            "Foo.txt.d/b/a.txt",
            "foo.txt.d2",
            "f/a.txt",
            "fo2/a.txt",
            "src/a.rs",
            "src/ma/a.rs",
            "s/a.rs",
        ]));
        let beside = ["Foo.txt.d", "Foo.txt.d/b", "f", "foo"];
        assert_eq!(index.beside("foo.txt"), Some(beside.to_vec()));
        assert_eq!(index.beside("src/main.rs"), Some(vec!["s", "src/ma"]));
        assert_eq!(index.beside("src/a.rs"), Some(vec!["s"]));
        assert_eq!(index.beside("outro.txt"), Some(Vec::new()));
        let both = Names::of(&files(&["foo/a", "Foo/b"]));
        assert_eq!(both.beside("foo.txt"), None);
    }
}
