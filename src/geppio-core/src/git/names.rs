//! The names the index holds, as the disk compares them: what the index has under a name the
//! disk gives, and whether Git, asked about one file by that name, finds what the index says of
//! it.
//!
//! The disk takes two spellings of a letter for one name; Git takes them for two names, or
//! joins them for ASCII letters only (`core.ignorecase`). Asked about a file by a spelling that
//! the index does not have, Git answers nothing, or answers about another name.
//!
//! An index can hold hundreds of thousands of names, and they stay in memory between two
//! statuses. So each entry's name is held once, as the index spells it, one after another in one
//! text; a folder's name is the start of the name of an entry in it.

use std::hash::{BuildHasher as _, RandomState};

use super::listing::Tracked;

/// `name` in the one form all its spellings share: each character in lowercase by itself. (A
/// whole word in lowercase is not one form: a capital sigma at its end becomes another letter
/// than elsewhere.)
pub fn fold(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    folded(name).collect()
}

fn folded(name: &str) -> impl Iterator<Item = char> {
    name.chars().flat_map(char::to_lowercase)
}

/// Whether two names are spellings of one.
fn alike(a: &str, b: &str) -> bool {
    a == b || folded(a).eq(folded(b))
}

/// What stands in the index under a name: one of these, or several.
const FOLDER: u8 = 1;
/// A file or a link, in conflict or not, or a submodule in conflict.
const FILE: u8 = 2;
const SUBMODULE: u8 = 4;
/// More than one spelling.
const SPELLINGS: u8 = 8;

/// A name of the index: where its first spelling is in the text, and what stands under it.
#[derive(Clone, Copy, Debug)]
struct Spelled {
    start: usize,
    end: usize,
    what: u8,
}

impl Spelled {
    /// Whether the index has one thing under the name, in one spelling.
    fn alone(self) -> bool {
        self.what.is_power_of_two()
    }
}

/// What the index has under a name of the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held<'a> {
    /// The number of the name among those of [`Names`], from 0 to [`Names::len`].
    pub place: usize,
    /// The first spelling the index has of it.
    pub name: &'a str,
    /// Whether it is a folder on the way to an entry, whatever else it is.
    pub folder: bool,
    /// Whether it is a submodule that is not in conflict, in one spelling, and nothing else.
    pub submodule: bool,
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
pub struct Names {
    /// The names of the entries.
    text: String,
    spelled: Vec<Spelled>,
    /// The names that are not one file or one submodule, by their place in `spelled`: few
    /// beside those of the files.
    folders: Vec<usize>,
    /// Where each name is in `spelled`, one more than its place, from the hash of its folded
    /// form on; 0 where none is. Half of it at the least stays empty.
    table: Vec<usize>,
    /// Drawn by the standard library for each table, so nobody can prepare names that meet.
    state: RandomState,
}

impl Names {
    pub fn of(tracked: &[Tracked]) -> Self {
        let mut names = Self::default();
        let text = tracked.iter().map(|e| e.name.len()).sum();
        names.text.reserve_exact(text);
        names.spelled.reserve(tracked.len());
        names.table = vec![0; (tracked.len() * 2).next_power_of_two()];
        // Most entries come after one of the same folder.
        let mut last = "";
        for entry in tracked {
            let start = names.text.len();
            names.text.push_str(&entry.name);
            let folder = entry.name.rfind('/').map_or("", |at| &entry.name[..at]);
            if folder != last {
                for name in prefixes(&entry.name) {
                    names.hold(start, name, FOLDER);
                }
                last = folder;
            }
            let submodule = entry.submodule();
            names.hold(start, &entry.name, if submodule { SUBMODULE } else { FILE });
        }
        names.spelled.shrink_to_fit();
        names.folders.shrink_to_fit();
        names
    }

    /// Whether each name is one thing in one spelling.
    pub fn plain(&self) -> bool {
        let mut folders = self.folders.iter();
        folders.all(|place| self.spelled[*place].what == FOLDER)
    }

    /// Adds `name`, whose text is at `start`.
    fn hold(&mut self, start: usize, name: &str, what: u8) {
        if self.table.len() < (self.spelled.len() + 1) * 2 {
            self.grow();
        }
        let at = self.slot(name);
        let place = match self.table[at].checked_sub(1) {
            Some(place) => place,
            None => {
                let end = start + name.len();
                self.spelled.push(Spelled { start, end, what });
                self.table[at] = self.spelled.len();
                if what == FOLDER {
                    self.folders.push(self.spelled.len() - 1);
                }
                return;
            }
        };
        let held = self.spelled[place];
        let other = if self.text(held) == name {
            0
        } else {
            SPELLINGS
        };
        let now = held.what | what | other;
        if held.alone() && held.what != FOLDER && !now.is_power_of_two() {
            self.folders.push(place);
        }
        self.spelled[place].what = now;
    }

    fn grow(&mut self) {
        self.table = vec![0; (self.table.len() * 2).max(64)];
        for place in 0..self.spelled.len() {
            let at = self.slot(self.text(self.spelled[place]));
            self.table[at] = place + 1;
        }
    }

    /// Where `name` is in the table, or the empty place it would take.
    fn slot(&self, name: &str) -> usize {
        // The length of the table is a power of two.
        let last = self.table.len() - 1;
        let mut at = self.state.hash_one(fold(name)) as usize & last;
        while let Some(place) = self.table[at].checked_sub(1) {
            if alike(self.text(self.spelled[place]), name) {
                break;
            }
            at = (at + 1) & last;
        }
        at
    }

    fn text(&self, held: Spelled) -> &str {
        &self.text[held.start..held.end]
    }

    /// How many names there are.
    pub fn len(&self) -> usize {
        self.spelled.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spelled.is_empty()
    }

    fn at(&self, name: &str) -> Option<usize> {
        if self.table.is_empty() {
            return None;
        }
        self.table[self.slot(name)].checked_sub(1)
    }

    /// What the index has under `name`, in any spelling.
    pub fn held(&self, name: &str) -> Option<Held<'_>> {
        let place = self.at(name)?;
        let held = self.spelled[place];
        Some(Held {
            place,
            name: self.text(held),
            folder: held.what & FOLDER != 0,
            submodule: held.what == SUBMODULE,
        })
    }

    /// How Git can be asked about the file `name`, spelled as the disk spells it.
    pub fn find(&self, name: &str) -> Found {
        let standing = |name: &str| {
            let held = self.spelled[self.at(name)?];
            Some((held.what, self.text(held) == name))
        };
        for folder in prefixes(name) {
            match standing(folder) {
                // Nor anything below it.
                None => return Found::AsNamed,
                Some((FOLDER, true)) => {}
                Some((SUBMODULE, true)) => return Found::InSubmodule,
                Some(_) => return Found::Otherwise,
            }
        }
        match standing(name) {
            None | Some((FILE, true)) => Found::AsNamed,
            Some(_) => Found::Otherwise,
        }
    }

    /// The index's folders that Git reads when it is asked about the file `name`, although they
    /// are not on the way to it: Git compares two names as far as the shorter one goes, so it
    /// goes into `foo` and into `foo.txt.d`, with every folder in it, to look for `foo.txt`.
    /// Each comes after the folder it is in. `None`: the index spells one of them in several
    /// ways.
    pub fn beside(&self, name: &str) -> Option<Vec<&str>> {
        let mut found = Vec::new();
        for place in &self.folders {
            let held = self.spelled[*place];
            let text = self.text(held);
            let (mut folder, mut file) = (folded(text), folded(name));
            // How the two go on after what they share.
            let after = loop {
                match (folder.next(), file.next()) {
                    (Some(a), Some(b)) if a == b => {}
                    after => break after,
                }
            };
            match after {
                // On the way, or another name.
                (None, Some('/')) | (Some(_), Some(_)) => {}
                _ if held.what == FOLDER => found.push(text),
                _ => return None,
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

    fn entry(mode: &'static str, name: &str, stage: u8) -> Tracked {
        Tracked {
            mode,
            name: name.to_owned(),
            stage,
            skipped: false,
        }
    }

    fn files(names: &[&str]) -> Vec<Tracked> {
        let files = names.iter().map(|name| entry("100644", name, 0));
        files.collect()
    }

    /// Half of the table stays empty whatever the number of folders, so that a name that is not
    /// there ends its search soon, or at all.
    #[test]
    fn the_table_of_names_keeps_its_half_empty() {
        for count in 0..70 {
            let names: Vec<String> = (0..count).map(|n| format!("a{n}/b/c.txt")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let names = Names::of(&files(&names));
            assert_eq!(names.len(), count * 3);
            assert!(names.table.len() >= names.len() * 2, "{count}");
            assert_eq!(names.held("nada"), None);
        }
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
