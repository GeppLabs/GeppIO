//! What another program changed, found without the grant ([`DirectoryStore::look`]): a question
//! made from what the grant holds, an answer from the volume, and the grant taking it only while
//! it holds that still.

use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_core::explorer::listing::Stat;
use geppio_core::explorer::names::NAMES;
use geppio_core::explorer::shown::Rows;
use geppio_core::explorer::store::{DirectoryStore, ExplorerFs, Flow};
use geppio_core::explorer::{
    Adopted, Changed, ExplorerError, FileId, Found, Listed, Mutation, Names, NodeId, Refusal,
    Relisted, SameAs,
};
use geppio_fs::name::ListedName;

use super::fake::{FakeFs, FakeKind, units};
use super::held::{Frozen, PROJECT, Watched};
use super::in_place::{FOLDER, alone, project, write};

const ROOT: &str = r"C:\p";
const FILE: &str = r"C:\p\a\one.txt";
const INNER: &str = r"C:\p\a\inner";

/// The volume as a look asks it. The paths it asks about are noted, and `at_end` happens when it
/// read the last entry.
struct Asked<'a> {
    fs: &'a mut FakeFs,
    paths: Vec<String>,
    at_end: Option<&'a mut dyn FnMut(&mut FakeFs)>,
}

impl ExplorerFs for Asked<'_> {
    type Dir = <FakeFs as ExplorerFs>::Dir;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        self.paths.push(path.to_owned());
        self.fs.lstat(path)
    }
    fn lstat_entry(
        &mut self,
        dir: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        self.paths.push(path.to_owned());
        self.fs.lstat_entry(dir, path)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.paths.push(path.to_owned());
        self.fs.realpath(path)
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        self.paths.push(path.to_owned());
        self.fs.open_dir(path, expected)
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        self.fs.next_entry(dir)
    }
    fn page(&mut self, listed: usize) -> Flow {
        if let Some(at_end) = self.at_end.as_mut() {
            at_end(self.fs);
        }
        self.fs.page(listed)
    }
    fn changed(&mut self, folder: &str) -> Option<Changed> {
        self.paths.push(folder.to_owned());
        self.fs.changed(folder)
    }
}

/// An answer, and what the folder held when it was read.
struct Answer {
    found: Found,
    on_disk: BTreeMap<String, Frozen>,
}

/// A look at the folder at `path`, `names` heard about it, not yet taken.
fn answer(watched: &mut Watched, path: &str, names: &Names) -> Answer {
    let folder = watched.id(path);
    let look = watched.store.look(watched.root, folder).expect("a folder");
    let on_disk = watched.on_disk(folder, path);
    let found = look.answer(names, &mut watched.fs);
    Answer { found, on_disk }
}

/// The grant takes `answer`, and the test's own table follows.
fn take(watched: &mut Watched, answer: Answer) -> Adopted {
    let adopted = watched.store.adopt(answer.found);
    if let Adopted::Listed(relisted) = &adopted {
        watched.holds(relisted.folder, &relisted.listing, &answer.on_disk);
    }
    watched.check();
    adopted
}

fn look(watched: &mut Watched, path: &str, names: &Names) -> Adopted {
    let answer = answer(watched, path, names);
    take(watched, answer)
}

fn relisted(adopted: Adopted) -> Relisted {
    match adopted {
        Adopted::Listed(relisted) => relisted,
        other => panic!("another listing: {other:?}"),
    }
}

fn refusal(adopted: Adopted) -> Refusal {
    match adopted {
        Adopted::Refused(refused) => refused.refusal,
        other => panic!("a refusal: {other:?}"),
    }
}

fn heard(said: &[(&str, bool)]) -> Names {
    let mut names = Names::default();
    for (name, there) in said {
        names.hear(name, *there);
    }
    names
}

/// Makes `change` in the moment of the last one: its folder keeps the time it has.
fn in_the_same_moment(watched: &mut Watched, change: impl FnOnce(&mut Watched)) {
    let times = |watched: &mut Watched, frozen| {
        watched.fs.times.as_mut().expect("times").frozen = frozen;
    };
    times(watched, true);
    change(watched);
    times(watched, false);
}

fn held(watched: &Watched, path: &str) -> Arc<Listed> {
    let listing = watched.store.listing(watched.root, watched.id(path));
    listing.expect("listed")
}

/// The volume keeps times and `C:\p`, `a` and `a\inner` are listed.
fn opened() -> Watched {
    let mut watched = project();
    watched.list(INNER);
    watched
}

/// What a person points at, after each thing another program can do in a folder. Every entry that
/// is the same object under the same name keeps its id ([`Watched::holds`]).
#[test]
fn what_another_program_did_is_found_and_says_what_stands_where_an_entry_was() {
    type Change = fn(&mut Watched);
    /// What happened, what stands for the file by then, and whether one row went and where one
    /// came, when that says it all.
    type Case = (
        &'static str,
        Change,
        Option<(&'static str, SameAs)>,
        Option<(bool, Option<usize>)>,
    );
    let same_name = Some(("one.txt", SameAs::Name));
    let same_row = |name| Some((name, SameAs::Row));
    let one = |gone: bool, come: Option<usize>| (gone, come);
    let changes: [Case; 9] = [
        (
            "another file came",
            |w| w.change("file", r"C:\p\a\made.txt"),
            None,
            Some(one(false, Some(1))),
        ),
        (
            "deleted",
            |w| w.change("remove", FILE),
            None,
            Some(one(true, None)),
        ),
        (
            "renamed",
            |w| w.fs.rename(FILE, "zebra.txt"),
            same_row("zebra.txt"),
            Some(one(true, Some(1))),
        ),
        (
            "renamed, its case alone",
            |w| w.fs.rename(FILE, "ONE.txt"),
            same_row("ONE.txt"),
            Some(one(true, Some(1))),
        ),
        (
            "replaced",
            |w| w.change("replace", FILE),
            same_name,
            Some(one(true, Some(1))),
        ),
        (
            "renamed away, and another took its name",
            |w| {
                w.fs.rename(FILE, "one.bak");
                w.change("file", FILE);
            },
            same_name,
            None,
        ),
        (
            "a folder took its name",
            |w| {
                w.change("remove", FILE);
                w.change("dir", FILE);
            },
            same_row("one.txt"),
            Some(one(true, Some(1))),
        ),
        (
            "the system gives no access to it any more",
            |w| {
                w.fs.refused.insert(units(FILE));
                w.fs.rest();
                w.change("file", r"C:\p\a\x.txt");
            },
            same_row("one.txt"),
            None,
        ),
        (
            "linked from elsewhere",
            |w| {
                let entry = w.fs.entries.get_mut(&units(FILE));
                entry.expect("the file").links = 2;
                w.change("file", r"C:\p\a\x.txt");
            },
            same_row("one.txt"),
            None,
        ),
    ];
    for (why, change, expected, rows) in changes {
        let mut watched = opened();
        let file = watched.id(FILE);
        let before = Arc::downgrade(&held(&watched, FOLDER));
        change(&mut watched);
        watched.fs.rest();
        let opened = watched.fs.opened;
        let found = relisted(look(&mut watched, FOLDER, &Names::default()));
        assert_eq!(watched.fs.opened, opened + 1, "{why}: one folder, once");
        assert_eq!(found.folder, watched.id(FOLDER), "{why}");
        // What it replaced is freed where the answer is let go, and nowhere before.
        assert!(before.upgrade().is_some(), "{why}");
        let now = found.now(file);
        let entry = now.map(|(id, same)| {
            let at = found.listing.position(id).expect("listed");
            (found.listing[at].name.as_str(), same)
        });
        assert_eq!(entry, expected, "{why}");
        assert_eq!(found.now(watched.id(INNER)), None, "{why}: it stayed");
        if let Some((gone, come)) = rows {
            let gone = gone.then_some(file);
            assert_eq!(found.rows, Rows::One { gone, come }, "{why}");
        }
        drop(found);
        assert!(before.upgrade().is_none(), "{why}");
        // The time it found is known: the next look lists nothing.
        let again = look(&mut watched, FOLDER, &Names::default());
        assert!(matches!(again, Adopted::Same(_)), "{why}: {again:?}");
        assert_eq!(watched.fs.opened, opened + 1, "{why}");
    }
}

/// Two files of a volume that numbers none are not one because of that: the one that came does not
/// stand for the one that went, whose name nothing has.
#[test]
fn a_file_without_a_number_stands_for_no_other() {
    let other = r"C:\p\a\other.txt";
    for (number, expected) in [(0, None), (77, Some(SameAs::Row))] {
        let mut watched = project();
        let numbered = |watched: &mut Watched, path: &str| {
            let entry = watched.fs.entries.get_mut(&units(path));
            entry.expect("a file").renumber(number);
        };
        numbered(&mut watched, FILE);
        for folder in [FOLDER, INNER] {
            watched.list(folder);
        }
        let file = watched.id(FILE);
        watched.change("remove", FILE);
        watched.change("file", other);
        numbered(&mut watched, other);
        watched.fs.rest();
        let found = relisted(look(&mut watched, FOLDER, &Names::default()));
        assert_eq!(found.now(file).map(|(_, same)| same), expected, "{number}");
    }
}

/// The folder has the time that its listing is known as of, the names agree: nothing is listed,
/// whatever the application itself wrote there.
#[test]
fn the_applications_own_creation_and_rename_list_nothing() {
    let mut watched = opened();
    for (asked, names) in [
        (
            (Mutation::CreateFile, FOLDER, "new.txt"),
            heard(&[("new.txt", true)]),
        ),
        (
            (Mutation::RenameFile, FILE, "two.txt"),
            heard(&[("one.txt", false), ("two.txt", true)]),
        ),
        (
            (Mutation::CreateDirectory, FOLDER, "Docs"),
            heard(&[("Docs", true)]),
        ),
    ] {
        assert!(matches!(write(&mut watched, asked, alone), Ok(Some(_))));
        let (listing, opened) = (held(&watched, FOLDER), watched.fs.opened);
        for names in [&names, &Names::default(), &heard(&[("NEW.TXT", true)])] {
            let adopted = look(&mut watched, FOLDER, names);
            assert!(matches!(adopted, Adopted::Same(_)), "{adopted:?}");
        }
        assert_eq!(watched.fs.opened, opened, "nothing is listed");
        assert!(Arc::ptr_eq(&listing, &held(&watched, FOLDER)));
    }
}

/// Another program's change in the very moment of an own write leaves the time that write left.
/// Its name tells it, and without a name nothing does.
#[test]
fn a_change_in_the_moment_of_an_own_write_is_listed_for_its_name() {
    type Change = (
        &'static str,
        fn(&mut Watched),
        &'static [(&'static str, bool)],
    );
    let changes: [Change; 2] = [
        (
            "made",
            |w| w.change("file", r"C:\p\a\x.txt"),
            &[("x.txt", true)],
        ),
        (
            "removed",
            |w| w.change("remove", FILE),
            &[("one.txt", false)],
        ),
    ];
    for (why, change, names) in changes {
        let mut watched = opened();
        let asked = (Mutation::CreateFile, FOLDER, "new.txt");
        assert!(matches!(write(&mut watched, asked, alone), Ok(Some(_))));
        in_the_same_moment(&mut watched, change);
        watched.fs.rest();
        let unnamed = look(&mut watched, FOLDER, &Names::default());
        assert!(matches!(unnamed, Adopted::Same(_)), "{why}: {unnamed:?}");
        relisted(look(&mut watched, FOLDER, &heard(names)));
    }
}

/// A time that was just set does not tell that nothing changes after it in the same moment. What
/// a look lists then is not known as of that time, so the next look lists again, and finds the
/// rest with no name to tell it.
#[test]
fn a_time_just_set_is_not_trusted() {
    let mut watched = opened();
    watched.change("file", r"C:\p\a\x.txt");
    relisted(look(&mut watched, FOLDER, &Names::default()));
    in_the_same_moment(&mut watched, |w| w.change("file", r"C:\p\a\y.txt"));
    watched.fs.rest();
    let found = relisted(look(&mut watched, FOLDER, &Names::default()));
    let names: Vec<&str> = found.listing.iter().map(|node| &*node.name).collect();
    assert_eq!(names, ["inner", "one.txt", "x.txt", "y.txt"]);
}

/// A notice names what it likes: the paths asked about are those of the folder, of the ones above
/// it and of its own entries, and what the grant holds is what the folder holds.
#[test]
fn a_notice_that_lies_changes_nothing() {
    let mut watched = opened();
    let listing = held(&watched, FOLDER);
    let lies: [&[(&str, bool)]; 6] = [
        &[("never.txt", true)],
        &[("one.txt", false), ("inner", false)],
        &[("..", true), (r"..\b\two.txt", true), (r"C:\p\c.txt", true)],
        &[("ONE.TXT", true), ("Inner", true)],
        &[("", true)],
        &[(".git", true), ("CON", true)],
    ];
    for names in lies {
        let folder = watched.id(FOLDER);
        let question = watched.store.look(watched.root, folder).expect("a folder");
        let mut asked = Asked {
            fs: &mut watched.fs,
            paths: Vec::new(),
            at_end: None,
        };
        let found = question.answer(&heard(names), &mut asked);
        for path in &asked.paths {
            let own = [r"C:\", ROOT, FOLDER, FILE, INNER];
            assert!(own.contains(&path.as_str()), "{names:?}: {path}");
        }
        let adopted = watched.store.adopt(found);
        assert!(
            matches!(adopted, Adopted::Same(_)),
            "{names:?}: {adopted:?}"
        );
        assert!(Arc::ptr_eq(&listing, &held(&watched, FOLDER)));
        watched.check();
    }
}

/// Up to a few names are kept; past them the folder is listed whatever its time says. The last
/// thing said of a name is what counts.
#[test]
fn more_names_than_are_kept_ask_for_a_listing() {
    let mut watched = opened();
    let mut names = Names::default();
    let mut opened = watched.fs.opened;
    for n in 0..NAMES {
        let name = format!("temporary-{n}");
        names.hear(&name, true);
        names.hear(&name, false);
    }
    look(&mut watched, FOLDER, &names);
    assert_eq!(watched.fs.opened, opened, "as many as are kept, all gone");
    let mut later = Names::default();
    later.hear("temporary-0", true);
    let mut both = names.clone();
    both.extend(later);
    let mut more = names.clone();
    more.hear("one more", false);
    let mut many = names;
    many.extend(more.clone());
    for (why, names) in [("one is there", both), ("many", more), ("then many", many)] {
        let adopted = look(&mut watched, FOLDER, &names);
        assert!(matches!(adopted, Adopted::Same(_)), "{why}: {adopted:?}");
        opened += 1;
        assert_eq!(watched.fs.opened, opened, "{why}: listed, and the same");
    }
}

/// A volume that keeps no times: each look lists, and an unchanged folder keeps its listing.
#[test]
fn without_a_change_time_every_look_lists() {
    let mut watched = Watched::new(&PROJECT);
    watched.list(ROOT);
    let listing = held(&watched, ROOT);
    for looks in 1..3 {
        let adopted = look(&mut watched, ROOT, &Names::default());
        assert!(matches!(adopted, Adopted::Same(_)), "{adopted:?}");
        assert_eq!(watched.fs.opened, 1 + looks);
        assert!(Arc::ptr_eq(&listing, &held(&watched, ROOT)));
    }
}

/// Something else is in the folder's place, or in the place of one above it, and the folder has
/// the time it had. It is neither read nor taken for unchanged.
#[test]
fn a_folder_is_not_read_when_the_way_to_it_changed() {
    type Change = (&'static str, fn(&mut FakeFs), ExplorerError);
    fn links(fs: &mut FakeFs, path: &str) {
        fs.entries.get_mut(&units(path)).expect("it").kind = FakeKind::Link;
    }
    let changes: [Change; 4] = [
        (
            "another one above",
            |fs| fs.renumber(ROOT),
            ExplorerError::Stale,
        ),
        (
            "a junction above",
            |fs| links(fs, ROOT),
            ExplorerError::Unsupported,
        ),
        (
            "another folder",
            |fs| fs.renumber(FOLDER),
            ExplorerError::Stale,
        ),
        (
            "a junction",
            |fs| links(fs, FOLDER),
            ExplorerError::Unsupported,
        ),
    ];
    for (why, change, error) in changes {
        for names in [Names::default(), heard(&[("x.txt", true)])] {
            let mut watched = opened();
            change(&mut watched.fs);
            let opened = watched.fs.opened;
            let answer = answer_alone(&mut watched, FOLDER, &names);
            let passing = true;
            assert_eq!(
                refusal(watched.store.adopt(answer)),
                Refusal { error, passing },
                "{why}, {names:?}"
            );
            assert_eq!(watched.fs.opened, opened, "{why}, {names:?}");
            watched.check();
        }
    }
}

/// Whatever takes the folder's place while it is read, or takes the place of one above it, the
/// grant changes nothing. The folder above tells what it is now.
#[test]
fn a_folder_replaced_during_its_listing_gives_nothing() {
    type Change = (&'static str, fn(&mut FakeFs), ExplorerError);
    let changes: [Change; 4] = [
        (
            "another folder",
            |fs| fs.renumber(FOLDER),
            ExplorerError::Stale,
        ),
        (
            "another one above",
            |fs| fs.renumber(ROOT),
            ExplorerError::Stale,
        ),
        (
            "a junction",
            |fs| fs.entries.get_mut(&units(FOLDER)).expect("it").kind = FakeKind::Link,
            ExplorerError::Unsupported,
        ),
        (
            "renamed",
            |fs| fs.rename(FOLDER, "elsewhere"),
            ExplorerError::Unavailable,
        ),
    ];
    for (why, mut change, error) in changes {
        let mut watched = opened();
        watched.change("file", r"C:\p\a\made.txt");
        let (listing, folder) = (held(&watched, FOLDER), watched.id(FOLDER));
        let question = watched.store.look(watched.root, folder).expect("a folder");
        let mut asked = Asked {
            fs: &mut watched.fs,
            paths: Vec::new(),
            at_end: Some(&mut change),
        };
        let found = question.answer(&Names::default(), &mut asked);
        let passing = true;
        assert_eq!(
            refusal(watched.store.adopt(found)),
            Refusal { error, passing },
            "{why}"
        );
        assert!(Arc::ptr_eq(&listing, &held(&watched, FOLDER)), "{why}");
        watched.check();
    }
}

/// An answer is of the listing its question was made from: whatever gave the folder another one,
/// other identities or another time since then, or another project, it is dropped.
#[test]
fn an_answer_for_what_the_grant_no_longer_holds_is_dropped() {
    type Meanwhile = fn(&mut Watched);
    let meanwhile: [(&str, Meanwhile); 7] = [
        ("listed again", |w| {
            w.list(FOLDER);
        }),
        ("listed again as it was", |w| {
            w.change("remove", r"C:\p\a\made.txt");
            w.fs.rest();
            w.list(FOLDER);
        }),
        ("a file made here", |w| {
            let asked = (Mutation::CreateFile, FOLDER, "new.txt");
            assert!(matches!(write(w, asked, alone), Ok(Some(_))));
        }),
        ("a file saved here", |w| {
            let id = w.id(FILE);
            let before = w.table[&id].chain.clone();
            w.change("replace", FILE);
            let above = w.table[&w.id(FOLDER)].chain.clone();
            let after = format!("{}/{above}", w.identity(FILE));
            assert!(w.store.file_replaced(FILE, &before, &after));
            w.table.get_mut(&id).expect("held").chain = after;
        }),
        ("the folder went", |w| {
            w.change("remove", FOLDER);
            w.list(ROOT);
        }),
        ("the project was closed", |w| w.store.revoke()),
        ("the same project was opened again", |w| {
            w.store.select(ROOT, &mut w.fs).expect("the root");
        }),
    ];
    for (why, change) in meanwhile {
        let mut watched = opened();
        let folder = watched.id(FOLDER);
        watched.change("file", r"C:\p\a\made.txt");
        watched.fs.rest();
        let answer = answer(&mut watched, FOLDER, &Names::default());
        change(&mut watched);
        let (nodes, bytes) = (watched.store.retained(), watched.store.held_bytes());
        let adopted = watched.store.adopt(answer.found);
        assert!(
            matches!(adopted, Adopted::Again(it) if it.folder() == folder),
            "{why}"
        );
        assert_eq!(watched.store.retained(), nodes, "{why}");
        assert_eq!(watched.store.held_bytes(), bytes, "{why}");
        assert_eq!(watched.store.counts_agree(), Ok(()), "{why}");
    }
}

/// A volume that keeps no times. An operation listed the folder since the question and found it as
/// it is held: what the older answer says of it is no longer so.
#[test]
fn an_answer_from_before_a_listing_that_changed_nothing_is_dropped() {
    let mut watched = Watched::new(&PROJECT);
    for path in [ROOT, FOLDER] {
        watched.list(path);
    }
    watched.change("file", r"C:\p\a\made.txt");
    let answer = answer(&mut watched, FOLDER, &Names::default());
    watched.change("remove", r"C:\p\a\made.txt");
    let listing = held(&watched, FOLDER);
    assert!(Arc::ptr_eq(&listing, &watched.list(FOLDER)), "as it was");
    let adopted = watched.store.adopt(answer.found);
    assert!(matches!(adopted, Adopted::Again(_)), "{adopted:?}");
    assert!(Arc::ptr_eq(&listing, &held(&watched, FOLDER)));
    watched.check();
}

/// A folder whose first listing was refused has no rows to compare. Once it can be read, a look
/// gives it the listing it never had.
#[test]
fn a_look_gives_a_folder_its_first_listing() {
    const OTHER: &str = r"C:\p\b";
    let mut watched = opened();
    watched.change("unreadable", OTHER);
    assert!(watched.try_list(OTHER).is_err());
    let answer = answer_alone(&mut watched, OTHER, &Names::default());
    let (error, passing) = (ExplorerError::Unavailable, true);
    assert_eq!(
        refusal(watched.store.adopt(answer)),
        Refusal { error, passing }
    );
    watched.fs.unreadable.clear();
    let found = relisted(look(&mut watched, OTHER, &heard(&[("x.txt", true)])));
    assert_eq!(found.rows, Rows::Many);
    let names: Vec<&str> = found.listing.iter().map(|node| &*node.name).collect();
    assert_eq!(names, ["two.txt"]);
    assert!(Arc::ptr_eq(&found.listing, &held(&watched, OTHER)));
    let opened = watched.fs.opened;
    let again = look(&mut watched, OTHER, &Names::default());
    assert!(matches!(again, Adopted::Same(_)), "{again:?}");
    assert_eq!(watched.fs.opened, opened, "it is known from then on");
}

/// Another grant issues the same ids. The answer about a folder that was not listed has no
/// listing to be known by, and is of no use to it all the same.
#[test]
fn an_answer_for_another_project_with_the_same_ids_is_dropped() {
    let first = || {
        let mut watched = Watched::new(&PROJECT);
        watched.list(ROOT);
        watched
    };
    let mut one = first();
    let answer = answer(&mut one, r"C:\p\b", &Names::default());
    // Its `b` is the same id, in the same place, and another folder.
    let mut other = first();
    let id = other.id(r"C:\p\b");
    assert_eq!(id, one.id(r"C:\p\b"));
    other.change("replace", r"C:\p\b");
    let mut store = DirectoryStore::new();
    let root = store.select(ROOT, &mut other.fs).expect("the root").id;
    store.list(root, root, &mut other.fs).expect("listed");
    let adopted = store.adopt(answer.found);
    assert!(
        matches!(&adopted, Adopted::Again(it) if it.folder() == id),
        "{adopted:?}"
    );
    assert_eq!(store.listing(root, id), None);
}

/// The very same folder, by a grant that issued fewer ids than the one that was asked: the ids of
/// the answer say nothing there.
#[test]
fn an_answer_from_a_grant_that_issued_more_ids_is_dropped() {
    let mut watched = Watched::new(&PROJECT);
    for path in [ROOT, FOLDER] {
        watched.list(path);
    }
    let answer = answer(&mut watched, r"C:\p\b", &Names::default());
    let mut store = DirectoryStore::new();
    let root = store.select(ROOT, &mut watched.fs).expect("the root").id;
    let listing = store.list(root, root, &mut watched.fs).expect("listed");
    let same = listing.iter().find(|node| node.name == "b").expect("it");
    assert_eq!(same.id, answer.found.folder(), "the same id");
    let adopted = store.adopt(answer.found);
    assert!(matches!(adopted, Adopted::Again(_)), "{adopted:?}");
    assert_eq!(store.counts_agree(), Ok(()));
}

/// The grant takes an answer by going through what went and what came, whatever stays in the
/// folder and whatever ids it issued since the question.
#[test]
fn what_is_taken_costs_what_went_and_came() {
    let visited = |others: usize| {
        let mut watched = opened();
        for n in 0..others {
            for folder in [FOLDER, INNER] {
                let path = units(&format!(r"{folder}\f{n:04}"));
                watched.fs.create(path, FakeKind::File, 1);
            }
        }
        watched.fs.rest();
        watched.list(FOLDER);
        watched.list(INNER);
        let changes: [fn(&mut Watched); 2] = [
            |w| w.change("file", r"C:\p\a\made.txt"),
            |w| w.change("remove", INNER),
        ];
        changes.map(|change| {
            change(&mut watched);
            watched.fs.rest();
            let answer = answer(&mut watched, FOLDER, &Names::default());
            // The ids that the look gave to what came are another folder's by now.
            watched.list(r"C:\p\b");
            watched.store.take_visited();
            relisted(take(&mut watched, answer));
            watched.store.take_visited()
        })
    };
    assert_eq!(visited(0), [1, 1], "the file; the folder and no file in it");
    assert_eq!(visited(1_000), visited(0));
}

/// A folder that could not be listed keeps what it had. What the system does not answer may pass;
/// what the folder holds does not.
#[test]
fn a_folder_that_cannot_be_listed_keeps_its_rows() {
    let passes = |error| Refusal {
        error,
        passing: true,
    };
    let lasts = |error| Refusal {
        error,
        passing: false,
    };
    type Change = fn(&mut Watched);
    let refused: [(&str, Change, Refusal); 6] = [
        (
            "unreadable",
            |w| w.change("unreadable", FOLDER),
            passes(ExplorerError::Unavailable),
        ),
        (
            "gone",
            |w| w.change("remove", FOLDER),
            passes(ExplorerError::Unavailable),
        ),
        (
            "another one",
            |w| w.change("replace", FOLDER),
            passes(ExplorerError::Stale),
        ),
        (
            "a name that is not shown",
            |w| w.change("file", r"C:\p\a\nul"),
            lasts(ExplorerError::Unsupported),
        ),
        (
            "one entry named twice",
            |w| {
                let folder = w.fs.entries.get_mut(&units(FOLDER)).expect("it");
                folder.children.push(units("one.txt"));
            },
            lasts(ExplorerError::Unsupported),
        ),
        (
            "more than the grant may hold",
            |w| {
                for n in 0..40 {
                    w.change("file", &format!(r"C:\p\a\more-{n}.txt"));
                }
            },
            lasts(ExplorerError::Limit),
        ),
    ];
    for (why, change, expected) in refused {
        let mut watched = opened();
        let room = watched.store.retained() + 20;
        watched.store = watched.store.clone().with_ceiling(room);
        watched.change("file", r"C:\p\a\made.txt");
        change(&mut watched);
        let listing = held(&watched, FOLDER);
        let answer = answer_alone(&mut watched, FOLDER, &Names::default());
        assert_eq!(refusal(watched.store.adopt(answer)), expected, "{why}");
        assert!(Arc::ptr_eq(&listing, &held(&watched, FOLDER)), "{why}");
        watched.check();
    }
    // A listing that is stopped says nothing of the folder.
    let mut watched = opened();
    watched.change("file", r"C:\p\a\made.txt");
    watched.fs.stop_at = Some(watched.fs.pages.len() + 1);
    let answer = answer_alone(&mut watched, FOLDER, &Names::default());
    assert!(matches!(watched.store.adopt(answer), Adopted::Again(_)));
}

/// An answer about a folder whose entries the test does not read.
fn answer_alone(watched: &mut Watched, path: &str, names: &Names) -> Found {
    let look = watched.store.look(watched.root, watched.id(path));
    let look = look.expect("a folder");
    look.answer(names, &mut watched.fs)
}

/// The limit is what the grant holds when it takes the answer, not when the question was made.
#[test]
fn what_no_longer_fits_when_it_is_taken_changes_nothing() {
    let mut watched = opened();
    let room = watched.store.retained() + 2;
    watched.store = watched.store.clone().with_ceiling(room);
    for name in ["x.txt", "y.txt"] {
        watched.change("file", &format!(r"C:\p\a\{name}"));
    }
    watched.fs.rest();
    let fits = answer(&mut watched, FOLDER, &Names::default());
    watched.list(r"C:\p\b");
    let adopted = refusal(take(&mut watched, fits));
    assert_eq!(adopted.error, ExplorerError::Limit);
    // Nothing of it stayed: with the room back, the same look is taken.
    watched.change("remove", r"C:\p\b\two.txt");
    watched.fs.rest();
    relisted(look(&mut watched, r"C:\p\b", &Names::default()));
    relisted(look(&mut watched, FOLDER, &Names::default()));
}

/// A question is about a folder of the project that can be listed.
#[test]
fn only_a_held_folder_is_looked_at() {
    let mut watched = opened();
    let root = watched.root;
    assert!(watched.store.look(root, root).is_some(), "the root itself");
    for (why, root, id) in [
        ("a file", root, watched.id(FILE)),
        ("not held", root, NodeId(999)),
        ("another root", watched.id(FOLDER), watched.id(FOLDER)),
    ] {
        assert!(watched.store.look(root, id).is_none(), "{why}");
    }
    // The deepest folder that is held is never listed, and has nothing to be looked at.
    let mut path = ROOT.to_owned();
    for level in 0..32 {
        path = format!(r"{path}\d{level}");
        watched.change("dir", &path);
        watched.list(path.rsplit_once('\\').expect("its folder").0);
    }
    let deepest = watched.id(&path);
    assert!(watched.store.look(root, deepest).is_none(), "too deep");
    let above = watched.id(path.rsplit_once('\\').expect("its folder").0);
    assert!(watched.store.look(root, above).is_some());
}
