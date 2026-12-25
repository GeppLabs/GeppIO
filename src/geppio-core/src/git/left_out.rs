//! Which changes on the disk can change what Git's status says of the project ([`LeftOut::tells`]).
//! The watch of the project's folder goes by it: it has Git asked again, or keeps quiet.
//!
//! - In the project everything counts but what is inside a folder that Git ignores, or in a
//!   submodule's. The last status of the whole project says which those are; before it none is
//!   known. Where it found no repository, only one that comes counts.
//! - Of the metadata only what a status reads counts, and what makes it refuse the project. So a
//!   commit, a stage and another branch count; an object, a log or a lock alone says nothing.
//! - In doubt a change counts: it costs a status that finds nothing. A folder reported by its
//!   short name, or with another case of a letter outside ASCII, is no known one, so what happens
//!   in it counts.
//! - Where two folders differ in the case of ASCII letters alone, which a folder has to be made to
//!   allow, both are taken for the one that Git ignores.
use std::collections::HashSet;

/// The files of the metadata that a status reads.
const READ: [&str; 6] = [
    "head",
    "index",
    "config",
    "packed-refs",
    r"info\exclude",
    r"info\attributes",
];
/// The folders of the metadata where every file is about a reference.
const REFERENCES: [&str; 2] = ["refs", "reftable"];
/// The folders among them that every repository has: what comes and goes in one is told by its own
/// name, and a lock may be all of it.
const KINDS: [&str; 3] = [r"refs\heads", r"refs\remotes", r"refs\tags"];
/// The files of the metadata that make a status refuse the project.
const REFUSED: [&str; 6] = [
    "commondir",
    "gitdir",
    "shallow",
    r"info\grafts",
    r"objects\info\alternates",
    r"objects\info\http-alternates",
];

/// The folders of the project where Git looks at nothing, as the last status of all of it found
/// them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// Their names from the project's folder, in one letter case and joined by `\`, as the
    /// system reports what changed.
    folders: HashSet<String>,
    /// How many parts the longest path among them has. No longer one is looked for: a reported
    /// name can have thousands.
    parts: usize,
    /// There is no repository.
    all: bool,
}

impl LeftOut {
    /// The folders `names`, from the project's folder and joined by `/`.
    pub fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let folded = |name: &str| name.to_ascii_lowercase().replace('/', r"\");
        let folders: HashSet<String> = names.into_iter().map(folded).collect();
        let parts = folders.iter().map(|name| name.split('\\').count());
        Self {
            parts: parts.max().unwrap_or(0),
            folders,
            all: false,
        }
    }

    /// All of a project that has no repository.
    pub fn all() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }

    /// Whether `others` has each of them.
    pub fn within(&self, others: &Self) -> bool {
        others.all || (!self.all && self.folders.is_subset(&others.folders))
    }

    /// Whether a status can say something else after a change at `path`, from the project's
    /// folder and joined by `\`. `inside`: nothing came or went under that name; the content of
    /// the file changed, or the entries of the folder.
    pub fn tells(&self, path: &str, inside: bool) -> bool {
        let path = path.to_ascii_lowercase();
        if self.all {
            return path == ".git" && !inside;
        }
        let ends = path.match_indices('\\').map(|(at, _)| at);
        let mut start = 0;
        for (above, end) in ends.chain([path.len()]).enumerate() {
            let itself = end == path.len();
            if &path[start..end] == ".git" {
                // Another folder's is a repository of its own: Git looks at none of its files.
                return match itself {
                    true => !inside,
                    false => start == 0 && read(&path[end + 1..], inside),
                };
            }
            if above < self.parts && self.folders.contains(&path[..end]) {
                // What came under the name of the folder can be a file by now.
                return itself && !inside;
            }
            start = end + 1;
        }
        true
    }
}

/// [`LeftOut::tells`] of `name`, from the metadata folder.
fn read(name: &str, inside: bool) -> bool {
    let is_in = |name: &str, folder: &str| {
        let rest = name.strip_prefix(folder);
        rest.is_some_and(|rest| rest.starts_with('\\'))
    };
    if REFERENCES.iter().any(|folder| is_in(name, folder)) {
        // A lock is written first, and then takes the name of the file.
        return !name.ends_with(".lock") && !(inside && KINDS.contains(&name));
    }
    // What is in a folder is not named when the folder comes or goes as a whole.
    let with_it = |file: &str| !inside && is_in(file, name);
    let mut files = READ.iter().chain(&REFUSED);
    files.any(|file| *file == name || with_it(file)) || (!inside && REFERENCES.contains(&name))
}

/// Whether the file at `path`, from the project's folder and joined by `/` or `\`, says what Git
/// ignores: a project that was too large for a status may not be any more once it changed.
pub fn rules(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.eq_ignore_ascii_case(".gitignore") || path.eq_ignore_ascii_case(r".git\info\exclude")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project where Git ignores `target`, `node_modules` in one folder, and `Saída`.
    fn project() -> LeftOut {
        LeftOut::of(["target", "web/node_modules", "web/Saída"])
    }

    /// Whether what happens at `path` counts: when it comes or goes, and when it changes inside.
    fn counts(path: &str) -> (bool, bool) {
        let left_out = project();
        (left_out.tells(path, false), left_out.tells(path, true))
    }

    const ALWAYS: (bool, bool) = (true, true);
    const NEVER: (bool, bool) = (false, false);
    /// The folder's own name counts; that something in it came or went is told by its name.
    const COMES: (bool, bool) = (true, false);

    #[test]
    fn everything_counts_but_what_is_in_an_ignored_folder() {
        for (path, expected) in [
            ("notes.txt", ALWAYS),
            (r"src\main.rs", ALWAYS),
            // A file of the project that has the ending of a lock.
            ("Cargo.lock", ALWAYS),
            (".gitignore", ALWAYS),
            ("target", COMES),
            (r"target\debug", NEVER),
            (r"target\debug\main.o", NEVER),
            (r"target\.gitignore", NEVER),
            (r"TARGET\Debug\main.o", NEVER),
            (r"web\node_modules", COMES),
            (r"web\node_modules\a\index.js", NEVER),
            (r"WEB\Saída\app.js", NEVER),
            // Another case of a letter outside ASCII can be another folder.
            (r"web\SAÍDA\app.js", ALWAYS),
            // Names that begin alike, the same name in another folder, and a short name.
            ("targets", ALWAYS),
            (r"target.old\main.o", ALWAYS),
            (r"src\target\main.o", ALWAYS),
            (r"node_modules\a\index.js", ALWAYS),
            (r"web\NODE_M~1\a\index.js", ALWAYS),
        ] {
            assert_eq!(counts(path), expected, "{path}");
        }
        let unknown = LeftOut::default();
        assert!(unknown.tells(r"target\debug\main.o", true));
    }

    /// Of a path of many parts only its beginning can be a known folder, and its end still says
    /// whether it is in a repository of its own.
    #[test]
    fn a_path_of_thousands_of_parts_is_read_once() {
        let long = r"a\".repeat(16_000);
        assert_eq!(counts(&format!("{long}b")), ALWAYS);
        assert_eq!(counts(&format!(r"target\{long}b")), NEVER);
        assert_eq!(counts(&format!(r"web\node_modules\{long}b")), NEVER);
        assert_eq!(counts(&format!(r"{long}.git\HEAD")), NEVER);
        let deep = LeftOut::of(["a/b/c", "d"]);
        for (path, expected) in [
            (r"a\b\c\x", false),
            (r"a\b\x", true),
            (r"d\x", false),
            (r"a\b\d\x", true),
        ] {
            assert_eq!(deep.tells(path, false), expected, "{path}");
        }
    }

    #[test]
    fn of_the_metadata_what_a_status_reads_counts() {
        for (path, expected) in [
            (".git", COMES),
            (r".git\HEAD", ALWAYS),
            (r".git\index", ALWAYS),
            (r".git\config", ALWAYS),
            (r".git\packed-refs", ALWAYS),
            (r".git\info\exclude", ALWAYS),
            (r".git\info\attributes", ALWAYS),
            (r".GIT\Index", ALWAYS),
            (r".git\refs", COMES),
            (r".git\refs\heads", COMES),
            (r".git\refs\remotes", COMES),
            (r".git\refs\tags", COMES),
            (r".git\refs\heads\main", ALWAYS),
            (r".git\refs\heads\topic\one", ALWAYS),
            (r".git\refs\stash", ALWAYS),
            (r".git\reftable\tables.list", ALWAYS),
            (r".git\shallow", ALWAYS),
            (r".git\commondir", ALWAYS),
            (r".git\gitdir", ALWAYS),
            (r".git\info\grafts", ALWAYS),
            (r".git\objects\info\alternates", ALWAYS),
            (r".git\objects\info\http-alternates", ALWAYS),
            // The folders that these are in.
            (r".git\info", COMES),
            (r".git\objects", COMES),
            (r".git\objects\info", COMES),
        ] {
            assert_eq!(counts(path), expected, "{path}");
        }
    }

    #[test]
    fn the_rest_of_the_metadata_says_nothing() {
        for path in [
            r".git\index.lock",
            r".git\HEAD.lock",
            r".git\config.lock",
            r".git\packed-refs.lock",
            r".git\packed-refs.new",
            r".git\refs\heads\main.lock",
            r".git\refs\heads\topic\one.lock",
            r".git\reftable\tables.list.lock",
            r".git\objects\ab",
            r".git\objects\ab\tmp_obj_x1",
            r".git\objects\pack\tmp_pack_x1",
            r".git\objects\info\packs",
            r".git\logs\HEAD",
            r".git\logs\refs\heads\main",
            r".git\COMMIT_EDITMSG",
            r".git\ORIG_HEAD",
            r".git\FETCH_HEAD",
            r".git\hooks\pre-commit",
            r".git\modules\lib\HEAD",
            r".git\worktrees\other\index",
            r".git\heads",
            r".git\refs.old\heads\main",
        ] {
            assert_eq!(counts(path), NEVER, "{path}");
        }
    }

    /// A repository inside the project makes a status refuse it, or is a submodule, which a
    /// status leaves out: when it comes and goes counts, what happens in it does not.
    #[test]
    fn a_repository_in_the_project_counts_when_it_comes_and_goes() {
        assert_eq!(counts(r"lib\.git"), COMES);
        for name in ["HEAD", "index", r"refs\heads\main", r"objects\ab\cd"] {
            let path = format!(r"lib\.git\{name}");
            assert_eq!(counts(&path), NEVER, "{path}");
        }
        assert_eq!(counts(r"target\lib\.git"), NEVER);
        assert_eq!(counts(r"lib\main.c"), ALWAYS);
    }

    /// Where there is no repository, only one that comes counts.
    #[test]
    fn without_a_repository_only_one_that_comes_counts() {
        let all = LeftOut::all();
        assert!(all.tells(".git", false) && all.tells(".GIT", false));
        assert!(!all.tells(".git", true));
        for path in ["notes.txt", ".gitignore", r".git\HEAD", r"lib\.git"] {
            assert!(!all.tells(path, false), "{path}");
        }
        assert!(project().within(&all) && all.within(&LeftOut::all()));
        assert!(!all.within(&project()) && !all.within(&LeftOut::default()));
    }

    #[test]
    fn a_set_is_within_another_that_has_all_of_it() {
        let (some, more) = (project(), ["Target", "web/node_modules", "web/Saída", "x"]);
        let more = LeftOut::of(more);
        assert!(some.within(&more) && some.within(&some));
        assert!(!more.within(&some));
        assert!(LeftOut::default().within(&some) && !some.within(&LeftOut::default()));
    }

    #[test]
    fn rules_are_known_by_their_name() {
        for path in [
            ".gitignore",
            "src/.gitignore",
            r"src\.GitIgnore",
            r".git\info\exclude",
        ] {
            assert!(rules(path), "{path}");
        }
        for path in ["gitignore", "a.gitignore", r"src\exclude", ".gitignore/x"] {
            assert!(!rules(path), "{path}");
        }
    }
}
