//! What the person decides: that it is about the folder they were shown, what gives and what takes
//! away, what of it the file has, and what a plugin sees of each.

use std::sync::Condvar;
use std::thread::ThreadId;

use geppio_app_core::plugins::listed_as;
use geppio_app_core::protected::{AboutFolder, Allowed, Lasts};
use geppio_core::projects::{Chosen, PluginInstallation, Visibility};
use geppio_core::workspace::WorkspaceRecord;

use super::plugins::{Reader, one, own, reader, share_all, share_with_own, shared};
use super::*;
use crate::plugins_start::tests::known;
use crate::projects_fs::decisions::{Held, Holding, Refused, Shown};
use crate::projects_fs::list::{Giving, Listed, Row, Taking, Trusts};

/// What takes away and has the file say so, as the window of the projects does one after the other.
impl<D: Disk> Projects<D> {
    fn stop_trusting(&self, id: &ProjectId) -> Result<(), Refused> {
        self.takes(id, Taking::Trust)?;
        self.saves(id)
    }

    fn stop_sharing(&self, id: &ProjectId) -> Result<(), Refused> {
        self.takes(id, Taking::Sharing)?;
        self.saves(id)
    }

    fn remove(&self, id: &ProjectId) -> Result<(), Refused> {
        self.takes(id, Taking::Place)?;
        self.saves(id)
    }
}

const MOVED: &str = r"C:\other\app";

/// How many folders are held open, and which thread let the last one go.
#[derive(Default)]
struct Hands(Mutex<(usize, Option<ThreadId>)>, Condvar);

impl Hands {
    /// Whether all of them are let go, which each one is on a thread of its own.
    fn none_left(&self) -> bool {
        self.come_to(0)
    }

    /// Whether as many are left as `held` says, once the others are let go.
    fn come_to(&self, held: usize) -> bool {
        let hands = self.0.lock().unwrap();
        let more = |hands: &mut (usize, _)| hands.0 > held;
        let hands = self.1.wait_timeout_while(hands, BOUND, more).unwrap().0;
        hands.0 == held
    }
}

/// A folder of the table that is held open.
struct Hand {
    drives: Drives,
    path: String,
    index: u64,
    lasting: bool,
    hands: Arc<Hands>,
}

impl Hand {
    /// The folder with the number `index` at `path` of `drives`.
    fn on(
        drives: &Drives,
        (path, index): (&str, u64),
        lasting: bool,
        hands: &Arc<Hands>,
    ) -> Box<dyn Held> {
        hands.0.lock().unwrap().0 += 1;
        Box::new(Self {
            drives: drives.clone(),
            path: path.to_owned(),
            index,
            lasting,
            hands: Arc::clone(hands),
        })
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        let mut hands = self.hands.0.lock().unwrap();
        *hands = (hands.0 - 1, Some(std::thread::current().id()));
        self.hands.1.notify_all();
    }
}

impl Held for Hand {
    fn numbers_last(&self) -> bool {
        self.lasting
    }

    fn leads_here(&self) -> bool {
        let there = self.drives.at(&self.path);
        there.is_some_and(|there| there.identity.index == self.index)
    }
}

/// A run with [`APP`] in its list and closed again.
struct Decides {
    run: Run,
    /// Whether the numbers of its drive last.
    lasting: bool,
    hands: Arc<Hands>,
}

/// The table, where something is done as soon as one of its folders is asked about.
struct Meanwhile<F: FnOnce()>(Drives, Option<F>);

impl<F: FnOnce()> ExplorerFs for Meanwhile<F> {
    type Dir = ();
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        if let Some(does) = self.1.take() {
            does();
        }
        self.0.lstat(path)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.0.realpath(path)
    }
    fn open_dir(&mut self, path: &str, id: FileId) -> Result<(), ExplorerError> {
        self.0.open_dir(path, id)
    }
    fn next_entry(&mut self, dir: &mut ()) -> Option<Result<ListedName, ExplorerError>> {
        self.0.next_entry(dir)
    }
}

/// What a question about `shown` says.
fn about(shown: &Shown) -> AboutFolder {
    shown.about(Vec::new())
}

impl Decides {
    fn new(tag: &str, lasting: bool) -> Self {
        let run = Run::new(tag);
        run.drives.put(APP, 11);
        run.drives.put(SITE, 12);
        run.open(APP);
        run.window.closes();
        Self::on(run, lasting)
    }

    fn on(run: Run, lasting: bool) -> Self {
        let hands = Arc::default();
        Self {
            run,
            lasting,
            hands,
        }
    }

    /// The next run on the same disk, which has read the list.
    fn next(&self) -> Self {
        let run = self.run.another();
        run.projects.load();
        Self::on(run, self.lasting)
    }

    fn id(&self, path: &str) -> ProjectId {
        let list = self.run.projects.readable().unwrap();
        let mut projects = list.projects().iter();
        let project = projects.find(|project| project.folder().path() == path);
        project.expect("it is in the list").id().clone()
    }

    fn asks(&self) -> Result<Shown, Refused> {
        self.asks_about(&self.id(APP))
    }

    fn asks_about(&self, id: &ProjectId) -> Result<Shown, Refused> {
        let hold = |folder: &Folder| {
            let there = (folder.path(), folder.identity().index);
            let drives = &self.run.drives;
            Some(Hand::on(drives, there, self.lasting, &self.hands))
        };
        self.run
            .projects
            .ask(id, &mut self.run.drives.clone(), hold)
    }

    fn answers(&self, shown: &Shown, who: Visibility) -> Result<(), Refused> {
        self.answers_while(shown, who, || ())
    }

    /// Answered, and `does` is done while the folder is looked at.
    fn answers_while(
        &self,
        shown: &Shown,
        who: Visibility,
        does: impl FnOnce(),
    ) -> Result<(), Refused> {
        let answer = Allowed::in_a_test(&about(shown), who);
        let mut fs = Meanwhile(self.run.drives.clone(), Some(does));
        self.run.projects.allow(shown, answer, &mut fs)
    }

    /// Asked and answered.
    fn allows(&self, who: Visibility) -> Result<(), Refused> {
        self.answers(&self.asks()?, who)
    }

    fn row(&self, path: &str) -> Row {
        let Listed::Projects(rows) = self.run.projects.listed() else {
            panic!("there is a list");
        };
        let row = rows.into_iter().find(|row| row.path == path);
        row.expect("it is in the list")
    }

    fn shows(&self) -> (Trusts, Visibility) {
        let row = self.row(APP);
        (row.trusts, row.who)
    }

    /// What the file says of [`APP`].
    fn saved(&self) -> (Trust, Visibility) {
        let saved = self.run.saved();
        let project = &saved.projects()[0];
        (project.recorded_trust(), project.visibility().clone())
    }

    fn trust(&self) -> Option<Trust> {
        let now = Inspected::inspect(APP, &mut self.run.drives.clone()).unwrap();
        self.run.projects.trust(&now)
    }

    /// How often a folder is held open.
    fn holds(&self) -> usize {
        self.hands.0.lock().unwrap().0
    }

    /// "Remember project and saved tabs" is turned off.
    fn forgets(&self) {
        let profile = self.run.projects.profile.as_ref().unwrap();
        let session = profile.file_path(ProfileFile::WorkspaceSession).unwrap();
        let off = WorkspaceRecord::empty(false).serialize();
        let disk = &self.run.disk;
        disk.add_file(session.as_str(), off.as_bytes()).unwrap();
    }

    /// It is turned on again.
    fn remembers(&self) {
        let profile = self.run.projects.profile.as_ref().unwrap();
        let session = profile.file_path(ProfileFile::WorkspaceSession).unwrap();
        self.run.disk.remove_entry(session.as_str()).unwrap();
    }
}

fn plugin(n: u8) -> PluginInstallation {
    let installation = format!("{n:02x}").repeat(16);
    PluginInstallation::new("local", &format!("acme.plugin{n}"), &installation).unwrap()
}

fn chosen(plugins: &[u8]) -> Visibility {
    let plugins = plugins.iter().map(|n| plugin(*n)).collect();
    Visibility::Chosen(Chosen::new(plugins).unwrap())
}

const NOTHING: (Trusts, Visibility) = (Trusts::No, Visibility::Core);

#[test]
fn what_is_given_counts_once_the_file_has_it() {
    let at = Decides::new("decided-given", true);
    let before = at.run.bytes();
    let shown = at.asks().unwrap();
    let asked = about(&shown);
    assert_eq!((&*asked.name, &*asked.path), ("app", APP));
    assert_eq!((asked.trusted, asked.who), (false, Visibility::Core));
    assert_eq!((asked.lasts, at.shows()), (Lasts::ForGood, NOTHING));
    at.run.fail_writes(READINGS);
    let refused = at.answers(&shown, Visibility::All);
    assert_eq!(refused, Err(Refused::NotSaved));
    assert_eq!((at.run.bytes(), at.shows()), (before, NOTHING));
    assert_eq!(
        (at.trust(), at.run.problems()),
        (Some(Trust::Restricted), vec![])
    );
    drop(shown);
    // One write that fails is tried again.
    at.run.fail_writes(1);
    let shown = at.asks().unwrap();
    assert_eq!(at.answers(&shown, Visibility::All), Ok(()));
    let given = (Trust::Trusted, Visibility::All);
    assert_eq!((at.saved(), at.trust()), (given.clone(), Some(given.0)));
    assert_eq!(at.shows(), (Trusts::Yes, Visibility::All));
    drop(shown);
    assert!(at.hands.none_left(), "the number is enough");
    let next = at.next();
    assert_eq!(next.shows(), (Trusts::Yes, Visibility::All));
    let asked = about(&next.asks().unwrap());
    assert!(asked.trusted, "and is asked who may see it");
}

/// The folder is looked at as the question opens and again as it is answered.
#[test]
fn nothing_is_given_about_another_folder_than_the_one_that_was_shown() {
    type Change = fn(&Drives);
    let changes: [(Change, Refused); 5] = [
        (|drives| drives.put(APP, 99), Refused::Changed),
        // The folder above is another one, which its own number does not say.
        (|drives| drives.put(r"C:\work", 99), Refused::Changed),
        (|drives| drives.put(APP, LINK), Refused::Changed),
        (|drives| drives.rename(APP, MOVED), Refused::Unreachable),
        (|drives| drives.remove(APP), Refused::Unreachable),
    ];
    for (n, (change, why)) in changes.into_iter().enumerate() {
        for lasting in [true, false] {
            let at = Decides::new("decided-changed", lasting);
            let before = at.run.bytes();
            let shown = at.asks().unwrap();
            change(&at.run.drives);
            assert_eq!(at.answers(&shown, Visibility::All), Err(why), "{n}");
            assert_eq!(
                (at.run.bytes(), at.shows()),
                (before.clone(), NOTHING),
                "{n}"
            );
            // Nobody is asked about it either.
            assert_eq!(at.asks().map(|_| ()), Err(why), "{n}");
        }
    }
}

/// The folder itself is the same one at the same path, and the list has it where it is by now.
#[test]
fn nothing_is_given_about_a_folder_that_came_into_another_one() {
    let at = Decides::new("decided-other-above", true);
    let shown = at.asks().unwrap();
    at.run.drives.put(r"C:\work", 99);
    at.run.open(APP);
    assert_eq!(at.answers(&shown, Visibility::All), Err(Refused::Changed));
    assert_eq!(at.shows(), NOTHING);
    assert_eq!(at.allows(Visibility::All), Ok(()), "asked as it is now");
}

/// Another program had the folder's place while nobody looked, and the folder is back.
#[test]
fn nothing_is_given_about_a_folder_that_is_not_the_held_one() {
    let at = Decides::new("decided-not-held", true);
    // The same numbers on another drive: only the folder that is held open tells.
    let (id, gone) = (at.id(APP), Drives::default());
    let hold = |_: &Folder| Some(Hand::on(&gone, (APP, 11), true, &at.hands));
    let elsewhere = at.run.projects.ask(&id, &mut at.run.drives.clone(), hold);
    let refused = at.answers(&elsewhere.unwrap(), Visibility::All);
    assert_eq!((refused, at.shows()), (Err(Refused::Changed), NOTHING));
    let nobody = |_: &Folder| None;
    let not_held = at.run.projects.ask(&id, &mut at.run.drives.clone(), nobody);
    assert_eq!(not_held.map(|_| ()), Err(Refused::Changed));
    assert_eq!(at.allows(Visibility::Core), Ok(()));
}

/// An answer to one question is none to another, about another folder or about something else.
#[test]
fn an_answer_is_good_for_its_own_question_alone() {
    let at = Decides::new("decided-own-question", true);
    at.run.open(SITE);
    at.run.window.closes();
    let before = at.run.bytes();
    let (app, site) = (at.asks().unwrap(), at.asks_about(&at.id(SITE)).unwrap());
    let mut trusted = about(&app);
    trusted.trusted = true;
    for other in [about(&site), trusted] {
        let answer = Allowed::in_a_test(&other, Visibility::All);
        let given = at
            .run
            .projects
            .allow(&app, answer, &mut at.run.drives.clone());
        assert_eq!((given, at.shows()), (Err(Refused::Changed), NOTHING));
        assert_eq!(at.run.bytes(), before);
    }
}

#[test]
fn nobody_is_asked_about_a_project_that_is_in_no_list() {
    let at = Decides::new("decided-unlisted", true);
    let (id, shown) = (at.id(APP), at.asks().unwrap());
    at.run.projects.remove(&id).unwrap();
    let not_listed = Err(Refused::NotListed);
    assert_eq!(at.asks_about(&id).map(|_| ()), not_listed);
    assert_eq!(at.answers(&shown, Visibility::All), not_listed);
    assert_eq!(at.run.projects.stop_trusting(&id), not_listed);
    // Without a list the same is said of every project.
    let at = Decides::new("decided-no-list", true);
    let (id, shown) = (at.id(APP), at.asks().unwrap());
    at.run.rewrite(b"damaged");
    assert_eq!(at.answers(&shown, Visibility::All), Err(Refused::NotSaved));
    assert_eq!(at.run.projects.listed(), Listed::Unreadable);
    assert_eq!(at.run.projects.stop_sharing(&id), not_listed);
    assert_eq!(at.run.bytes().unwrap(), b"damaged");
}

/// Trusted, and seen by every plugin.
fn allowed(tag: &str) -> Decides {
    let at = Decides::new(tag, true);
    assert_eq!(at.allows(Visibility::All), Ok(()));
    at
}

#[test]
fn stop_trusting_counts_at_once_and_the_row_says_when_it_is_not_saved() {
    let at = allowed("decided-untrusted");
    let id = at.id(APP);
    at.run.fail_writes(READINGS);
    assert_eq!(at.run.projects.stop_trusting(&id), Err(Refused::NotSaved));
    let seen = Visibility::All;
    assert_eq!(
        (at.shows(), at.trust()),
        ((Trusts::No, seen.clone()), Some(Trust::Restricted))
    );
    assert_eq!(at.saved(), (Trust::Trusted, seen.clone()));
    assert!(at.row(APP).unsaved);
    assert_eq!(at.run.problems(), [Problem::RestrictionNotSaved]);
    // Another folder is opened, and its writes fail as well.
    at.run.fail_writes(READINGS);
    at.run.open(SITE);
    assert!(at.row(APP).unsaved && !at.row(SITE).unsaved);
    assert_eq!(at.shows(), (Trusts::No, seen.clone()));
    at.run.open(SITE);
    assert_eq!(at.saved(), (Trust::Restricted, seen.clone()));
    assert_eq!(
        (at.row(APP).unsaved, at.shows()),
        (false, (Trusts::No, seen))
    );
}

#[test]
fn stop_sharing_ends_what_the_plugins_see_at_once_also_when_it_cannot_be_saved() {
    let at = allowed("decided-unshared").next();
    let mut reader = reader(&at.run);
    assert_eq!(reader.sees(), one("app", true));
    let id = at.id(APP);
    // In the list alone: nothing was read or written for it yet.
    lock(&at.run.projects.list)
        .take(&id, Taking::Sharing)
        .unwrap();
    assert_eq!(reader.sees(), Some(vec![]));
    assert_eq!(at.saved(), (Trust::Trusted, Visibility::All));
    at.run.fail_writes(READINGS);
    assert_eq!(at.run.projects.stop_sharing(&id), Err(Refused::NotSaved));
    assert_eq!(reader.sees(), Some(vec![]));
}

#[test]
fn the_row_says_that_the_end_of_a_sharing_is_not_saved_until_it_is() {
    let at = allowed("decided-unshared-row");
    let id = at.id(APP);
    at.run.fail_writes(READINGS);
    assert_eq!(at.run.projects.stop_sharing(&id), Err(Refused::NotSaved));
    assert!(at.row(APP).unsaved);
    assert_eq!(at.shows(), (Trusts::Yes, Visibility::Core));
    assert_eq!(at.run.problems(), [Problem::RestrictionNotSaved]);
    // The list as a window reads it again: the write is tried once more.
    at.run.projects.look();
    assert!(!at.row(APP).unsaved);
    assert_eq!(at.saved(), (Trust::Trusted, Visibility::Core));
}

#[test]
fn a_sharing_that_ended_does_not_come_back_with_a_reading() {
    let at = allowed("decided-unshared-stays");
    let id = at.id(APP);
    let shared = at.run.bytes().unwrap();
    assert_eq!(at.run.projects.stop_sharing(&id), Ok(()));
    let ended = (Trusts::Yes, Visibility::Core);
    at.run.rewrite(&shared);
    at.run.projects.look();
    assert_eq!(
        (at.shows(), at.saved().1),
        (ended.clone(), Visibility::Core)
    );
    at.run.rewrite(&shared);
    at.run.open(SITE);
    assert_eq!((at.shows(), at.saved().1), (ended, Visibility::Core));
}

#[test]
fn a_project_that_left_the_list_is_gone_with_what_was_decided_and_its_folder_stays() {
    let at = allowed("decided-removed").next();
    let mut reader = reader(&at.run);
    let id = at.id(APP);
    assert_eq!(reader.sees(), one("app", true));
    at.run.fail_writes(READINGS);
    assert_eq!(at.run.projects.remove(&id), Err(Refused::NotSaved));
    // It is gone here whatever the file has.
    assert_eq!(
        (reader.sees(), at.run.listed()),
        (Some(vec![]), Some(vec![]))
    );
    assert_eq!(at.saved(), (Trust::Trusted, Visibility::All));
    at.run.projects.look();
    assert_eq!(
        (at.run.listed(), paths(&at.run.saved())),
        (Some(vec![]), vec![])
    );
    assert!(at.run.drives.at(APP).is_some());
    // Opened again, it is a new project with nothing decided.
    at.run.open(APP);
    assert_eq!(at.shows(), NOTHING);
    assert_ne!(at.id(APP), id);
}

#[test]
fn a_project_that_waited_for_the_file_does_not_come_back_after_it_left() {
    let run = Run::new("decided-removed-waiting");
    run.drives.put(APP, 11);
    run.open_unremembered(APP);
    run.window.closes();
    let at = Decides::on(run, true);
    assert_eq!(at.run.projects.remove(&at.id(APP)), Ok(()));
    at.run.projects.look();
    assert_eq!(at.run.listed(), Some(vec![]));
    // Nor when the file had it by then from another running copy, under an id of its own.
    at.run.open_unremembered(APP);
    at.run.window.closes();
    let here = at.id(APP);
    at.run.another().open(APP);
    at.run.projects.look();
    assert_ne!(at.id(APP), here);
    assert_eq!(at.run.projects.remove(&at.id(APP)), Ok(()));
    at.run.projects.look();
    assert_eq!(at.run.listed(), Some(vec![]));
}

#[test]
fn a_project_that_a_window_has_open_keeps_its_place() {
    let at = allowed("decided-open");
    let id = at.id(APP);
    assert!(!at.row(APP).open);
    at.run.open(APP);
    assert!(at.row(APP).open);
    let before = at.run.bytes();
    assert_eq!(at.run.projects.remove(&id), Err(Refused::Open));
    assert_eq!((at.run.bytes(), at.shows().0), (before, Trusts::Yes));
    at.run.window.closes();
    assert_eq!(at.run.projects.remove(&id), Ok(()));
}

/// The person takes the trust back, and gives it again in the same run.
#[test]
fn what_was_taken_away_can_be_given_again_in_the_same_run() {
    let at = allowed("decided-again");
    let id = at.id(APP);
    at.run.projects.stop_trusting(&id).unwrap();
    at.run.projects.stop_sharing(&id).unwrap();
    assert_eq!(at.shows(), NOTHING);
    assert_eq!(at.allows(chosen(&[1])), Ok(()));
    let given = (Trusts::Yes, chosen(&[1]));
    assert_eq!(
        (at.shows(), at.trust()),
        (given.clone(), Some(Trust::Trusted))
    );
    // It stays given with each reading.
    at.run.open(SITE);
    at.run.projects.look();
    assert_eq!((at.shows(), at.next().shows()), (given.clone(), given));
}

/// The trust ended because the folder was found on a copied drive, or was never decided there.
#[test]
fn trust_is_given_again_where_the_folder_was_found() {
    let at = allowed("decided-found");
    let id = at.id(APP);
    lock(&at.run.projects.list).copied(id);
    assert_eq!(at.trust(), Some(Trust::Restricted));
    assert_eq!(at.allows(Visibility::Core), Ok(()));
    assert_eq!(at.trust(), Some(Trust::Trusted));

    let at = allowed("decided-moved");
    let saved = at.run.saved();
    // Inside the same folders: anywhere else its trust ends at once.
    let renamed = r"C:\work\renamed";
    at.run.drives.rename(APP, renamed);
    let there = Inspected::inspect(renamed, &mut at.run.drives.clone()).unwrap();
    let opening = Opening::new(there, new_id().unwrap(), NOW + 5000, true);
    let plan = lock(&at.run.projects.list).plan(&saved, &opening, None);
    assert!(plan.is_err(), "its old path is to be looked at");
    at.run.drives.rename(renamed, APP);
    assert_eq!(at.shows().0, Trusts::No, "nobody decided about it since");
    assert_eq!(at.allows(Visibility::Core), Ok(()));
    assert_eq!(
        (at.shows().0, at.trust()),
        (Trusts::Yes, Some(Trust::Trusted))
    );
}

/// Who may see it changes from the plugins 1 and 2 to 2 and 3, and the file refuses.
#[test]
fn who_is_not_chosen_any_more_stops_seeing_it_also_when_the_answer_is_not_saved() {
    let at = Decides::new("decided-fewer", true);
    assert_eq!(at.allows(chosen(&[1, 2])), Ok(()));
    let shown = at.asks().unwrap();
    let asked = about(&shown);
    assert_eq!((asked.trusted, asked.who), (true, chosen(&[1, 2])));
    at.run.fail_writes(READINGS);
    let refused = at.answers(&shown, chosen(&[2, 3]));
    assert_eq!(refused, Err(Refused::NotSaved));
    assert_eq!(
        at.shows(),
        (Trusts::Yes, chosen(&[2])),
        "nobody new sees it"
    );
    assert!(at.row(APP).unsaved);
    assert_eq!(at.saved().1, chosen(&[1, 2]));
    // Also when the file cannot even be read.
    assert_eq!(at.allows(chosen(&[2, 3])), Ok(()));
    let shown = at.asks().unwrap();
    let read = at.run.disk.count(DiskStep::Read);
    for nth in 1..=READINGS {
        at.run.disk.fail(DiskStep::Read, read + nth);
    }
    assert_eq!(at.answers(&shown, chosen(&[3])), Err(Refused::NotSaved));
    assert_eq!(at.shows().1, chosen(&[3]));
    assert!(at.row(APP).unsaved);
}

/// Also when nothing else comes of the answer, since the folder is another one or is gone.
#[test]
fn who_is_not_chosen_any_more_stops_seeing_it_also_when_the_folder_changed() {
    type Change = fn(&Drives);
    let changes: [(Change, Refused); 2] = [
        (|drives| drives.put(APP, 99), Refused::Changed),
        (|drives| drives.remove(APP), Refused::Unreachable),
    ];
    for (change, why) in changes {
        let at = allowed("decided-fewer-changed");
        let shown = at.asks().unwrap();
        change(&at.run.drives);
        assert_eq!(at.answers(&shown, chosen(&[2])), Err(why));
        let left = (Trusts::Yes, chosen(&[2]));
        assert_eq!((at.shows(), at.saved().1), (left.clone(), chosen(&[2])));
        assert!(!at.row(APP).unsaved);

        let at = allowed("decided-fewer-unsaved");
        let shown = at.asks().unwrap();
        change(&at.run.drives);
        at.run.fail_writes(READINGS);
        assert_eq!(at.answers(&shown, chosen(&[2])), Err(why));
        assert_eq!((at.shows(), at.saved().1), (left, Visibility::All));
        assert!(at.row(APP).unsaved);
        assert_eq!(at.run.problems(), [Problem::RestrictionNotSaved]);
        at.run.projects.look();
        assert_eq!(at.saved().1, chosen(&[2]));
    }
}

/// When something is taken away, on the way of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    /// Before the answer comes to the list.
    Answered,
    /// As the folder is looked at once more.
    Looked,
}

/// The person changes their mind right after they answered: what they took away stays so, in the
/// list, in the file and for a plugin.
#[test]
fn what_is_taken_away_after_the_question_showed_is_not_given() {
    for what in [Taking::Trust, Taking::Sharing, Taking::Place] {
        for when in [When::Answered, When::Looked] {
            for (lasting, trusted) in [(true, true), (true, false), (false, true), (false, false)] {
                let case = format!("{what:?} {when:?} {lasting} {trusted}");
                let at = Decides::new("decided-mind", lasting);
                share_all(&at.run);
                if trusted {
                    at.run.trust_all();
                }
                at.run.projects.look();
                let mut reader = reader(&at.run);
                let (id, shown) = (at.id(APP), at.asks().unwrap());
                assert_eq!(about(&shown).trusted, trusted, "{case}");
                let takes = || at.run.projects.takes(&id, what).unwrap();
                let given = match when {
                    When::Answered => {
                        takes();
                        at.answers(&shown, Visibility::All)
                    }
                    When::Looked => at.answers_while(&shown, Visibility::All, takes),
                };
                let gone = what == Taking::Place;
                let why = if gone && when == When::Answered {
                    Refused::NotListed
                } else {
                    Refused::Changed
                };
                assert_eq!(given, Err(why), "{case}");
                // As the window does after each thing that is taken away.
                at.run.projects.saves(&id).unwrap();
                let left = match what {
                    Taking::Trust => (false, Visibility::All),
                    _ => (trusted, Visibility::Core),
                };
                let trust = [Trust::Restricted, Trust::Trusted][usize::from(left.0)];
                let seen = match what {
                    Taking::Trust => one("app", false),
                    _ => Some(vec![]),
                };
                assert_eq!(reader.sees(), seen, "{case}");
                if gone {
                    let lists = (at.run.listed(), paths(&at.run.saved()));
                    assert_eq!(lists, (Some(vec![]), vec![]), "{case}");
                } else {
                    let shows = [Trusts::No, Trusts::Yes][usize::from(left.0)];
                    assert_eq!(at.shows(), (shows, left.1.clone()), "{case}");
                    assert_eq!(at.saved(), (trust, left.1), "{case}");
                }
                drop(shown);
                assert!(at.hands.none_left(), "{case}");
            }
        }
    }
}

/// The same while the answer is being written, before the file has it and after.
#[test]
fn what_is_taken_away_while_the_answer_is_written_is_not_given() {
    for what in [Taking::Trust, Taking::Sharing, Taking::Place] {
        for (for_good, written) in [(true, true), (true, false), (false, true), (false, false)] {
            let case = format!("{what:?} {for_good} {written}");
            // Seen by all and trusted, but for the trust that is to be given.
            let at = allowed("decided-meanwhile");
            if what != Taking::Sharing {
                at.run.projects.stop_trusting(&at.id(APP)).unwrap();
            }
            let folder = Inspected::inspect(APP, &mut at.run.drives.clone()).unwrap();
            let (project, saved) = (at.id(APP), at.run.saved());
            let mut list = lock(&at.run.projects.list);
            let number = list.number(&project);
            let (number, fewer) = list.answers(&project, &Visibility::All, number).unwrap();
            assert!(!fewer);
            let giving = Giving {
                project,
                number,
                folder,
                trusted: what == Taking::Sharing,
                who: Visibility::All,
                fewer,
                held: Holding::of(Hand::on(&at.run.drives, (APP, 11), true, &at.hands)),
                for_good,
            };
            if !written {
                list.take(&giving.project, what).unwrap();
                let renewed = list.renew(&saved, true, Some(&giving));
                assert_eq!(renewed.err(), Some(Refused::Changed), "{case}");
            } else {
                let renewed = list.renew(&saved, true, Some(&giving)).unwrap();
                list.take(&giving.project, what).unwrap();
                let text = renewed.file.serialize().unwrap();
                at.run.rewrite(text.as_bytes());
                let done = list.renewed(renewed, Some(&giving), true);
                assert_eq!(done, Err(Refused::Changed), "{case}");
                // The file may have more than it has to, until the next write.
                let rows = list.listed();
                let unsaved =
                    matches!(rows, Listed::Projects(rows) if rows.iter().any(|row| row.unsaved));
                assert_eq!(unsaved, for_good && what != Taking::Place, "{case}");
            }
            drop(list);
            at.run.projects.look();
            if what == Taking::Place {
                let lists = (at.run.listed(), paths(&at.run.saved()));
                assert_eq!(lists, (Some(vec![]), vec![]), "{case}");
            } else {
                let (shows, trust, who) = match what {
                    Taking::Trust => (Trusts::No, Trust::Restricted, Visibility::All),
                    _ => (Trusts::Yes, Trust::Trusted, Visibility::Core),
                };
                assert_eq!(at.shows(), (shows, who.clone()), "{case}");
                assert_eq!(at.saved(), (trust, who), "{case}");
                assert!(!at.row(APP).unsaved, "{case}");
            }
            drop(giving);
            assert!(at.hands.none_left(), "{case}");
        }
    }
}

/// The person was asked again before the first answer was written: only the last one counts.
#[test]
fn an_answer_that_another_one_overtook_gives_nothing() {
    let at = Decides::new("decided-overtaken", true);
    let first = at.asks().unwrap();
    let other = || assert_eq!(at.allows(chosen(&[1])), Ok(()));
    let refused = at.answers_while(&first, Visibility::All, other);
    assert_eq!(refused, Err(Refused::Changed));
    let given = (Trusts::Yes, chosen(&[1]));
    assert_eq!((at.shows(), at.saved().1), (given, chosen(&[1])));
}

/// The trust ended, in this run or in another copy of the application, while the person chose who
/// sees the project: they were not asked about the trust, so that gives none.
#[test]
fn an_answer_about_who_sees_it_gives_no_trust_back() {
    for known in [true, false] {
        for remembered in [true, false] {
            let at = allowed("decided-no-trust-back");
            if !remembered {
                at.forgets();
            }
            let other = at.next();
            let shown = at.asks().unwrap();
            assert!(about(&shown).trusted);
            assert_eq!(other.run.projects.stop_trusting(&other.id(APP)), Ok(()));
            if known {
                at.run.projects.look();
            }
            assert_eq!(at.answers(&shown, Visibility::All), Err(Refused::Changed));
            assert_eq!(
                (at.shows().0, at.saved().0),
                (Trusts::No, Trust::Restricted)
            );
            assert_eq!(at.trust(), Some(Trust::Restricted));
        }
        // By a copied drive, which this copy finds.
        let at = allowed("decided-no-trust-copied");
        let shown = at.asks().unwrap();
        let id = at.id(APP);
        lock(&at.run.projects.list).copied(id);
        if known {
            at.run.projects.look();
        }
        assert_eq!(at.answers(&shown, Visibility::All), Err(Refused::Changed));
        assert_eq!(
            (at.shows().0, at.saved().0),
            (Trusts::No, Trust::Restricted)
        );
    }
}

/// Nor when they chose for this run who sees it, and the folder is held: the trust is the file's.
#[test]
fn an_answer_for_the_run_gives_no_trust_back_that_was_the_files() {
    for known in [true, false] {
        let at = allowed("decided-no-trust-held");
        at.forgets();
        assert_eq!(at.allows(chosen(&[1])), Ok(()));
        let other = at.next();
        let shown = at.asks().unwrap();
        assert!(about(&shown).trusted);
        assert_eq!(other.run.projects.stop_trusting(&other.id(APP)), Ok(()));
        if known {
            at.run.projects.look();
        }
        assert_eq!(at.answers(&shown, Visibility::All), Err(Refused::Changed));
        assert_eq!(
            (at.shows().0, at.saved().0),
            (Trusts::No, Trust::Restricted)
        );
        assert_eq!(at.trust(), Some(Trust::Restricted));
    }
}

/// Also of a folder that was not trusted: the person was shown one that was found to be a copy since.
#[test]
fn a_trust_that_ends_overtakes_every_question_about_the_folder() {
    let at = Decides::new("decided-ends-overtakes", true);
    let (id, shown) = (at.id(APP), at.asks().unwrap());
    assert!(!about(&shown).trusted);
    lock(&at.run.projects.list).copied(id);
    let refused = at.answers(&shown, Visibility::All);
    assert_eq!((refused, at.shows()), (Err(Refused::Changed), NOTHING));
}

/// What the file had is the file's, also when the person chose something else for this run, and the
/// folder is let go with it; what no file had goes on, which is the limit of an answer for this run.
#[test]
fn a_trust_that_the_file_had_ends_with_it_there() {
    let at = allowed("decided-ends-there");
    at.forgets();
    assert_eq!(at.allows(chosen(&[1])), Ok(()));
    let other = at.next();
    assert!(at.hands.come_to(1));
    assert_eq!(other.run.projects.stop_trusting(&other.id(APP)), Ok(()));
    at.run.projects.look();
    assert_eq!(at.shows(), (Trusts::No, chosen(&[1])));
    assert_eq!(at.trust(), Some(Trust::Restricted));
    assert!(at.hands.none_left(), "the row could not let it go");
    // It is trusted here again as soon as the file says so.
    other.remembers();
    assert_eq!(other.allows(Visibility::All), Ok(()));
    at.run.projects.look();
    assert_eq!(at.shows(), (Trusts::Yes, chosen(&[1])));
    assert_eq!(at.trust(), Some(Trust::Trusted));
    at.forgets();
    assert_eq!(other.run.projects.stop_trusting(&other.id(APP)), Ok(()));
    at.run.projects.look();
    // It was never in the file.
    assert_eq!(at.allows(chosen(&[1])), Ok(()));
    assert_eq!(other.run.projects.stop_trusting(&other.id(APP)), Ok(()));
    at.run.projects.look();
    assert_eq!(at.shows(), (Trusts::ForNow, chosen(&[1])));
    assert!(at.hands.come_to(1));
    // Out of the list there it is out of this one, with what was given for it.
    assert_eq!(other.run.projects.remove(&other.id(APP)), Ok(()));
    at.run.projects.look();
    assert_eq!(at.run.listed(), Some(vec![]));
    assert!(at.hands.none_left());
}

/// "Remember project and saved tabs" was off when the person trusted the folder, and is on again:
/// what ends with the run becomes a trust for good only when they are asked about the trust.
#[test]
fn a_trust_for_the_run_is_for_good_only_once_that_is_asked() {
    let at = Decides::new("decided-for-good", true);
    let before = at.run.bytes();
    at.forgets();
    assert_eq!(at.allows(chosen(&[1])), Ok(()));
    let off = at.asks().unwrap();
    assert!(about(&off).trusted, "and it lasts as long as before");
    at.remembers();
    let shown = at.asks().unwrap();
    let asked = about(&shown);
    assert_eq!((asked.trusted, asked.lasts), (false, Lasts::ForGood));
    let now = (Trusts::ForNow, chosen(&[1]));
    assert_eq!((at.shows(), at.run.bytes()), (now, before.clone()));
    // The answer to the question of before is for this run still.
    assert_eq!(at.answers(&off, chosen(&[2])), Ok(()));
    let now = (Trusts::ForNow, chosen(&[2]));
    assert_eq!((at.shows(), at.run.bytes()), (now, before));
    drop((off, shown));
    assert_eq!(at.allows(chosen(&[3])), Ok(()));
    let given = (Trusts::Yes, chosen(&[3]));
    assert_eq!((at.shows(), at.saved().0), (given, Trust::Trusted));
    assert!(at.hands.none_left(), "the file has it");
    // One that the file has is for good already, also when who sees it was chosen for the run.
    at.forgets();
    assert_eq!(at.allows(chosen(&[1])), Ok(()));
    at.remembers();
    assert!(about(&at.asks().unwrap()).trusted);
}

/// The writer ended before it said what came of a write that it had done.
#[test]
fn what_a_writer_that_ended_may_have_written_is_not_given() {
    for for_good in [true, false] {
        let at = Decides::new("decided-not-told", true);
        let folder = Inspected::inspect(APP, &mut at.run.drives.clone()).unwrap();
        let (project, saved) = (at.id(APP), at.run.saved());
        let mut list = lock(&at.run.projects.list);
        let number = list.number(&project);
        let (number, fewer) = list.answers(&project, &Visibility::All, number).unwrap();
        let giving = Giving {
            project,
            number,
            folder,
            trusted: false,
            who: Visibility::All,
            fewer,
            held: Holding::of(Hand::on(&at.run.drives, (APP, 11), true, &at.hands)),
            for_good,
        };
        let renewed = list.renew(&saved, true, Some(&giving)).unwrap();
        let text = renewed.file.serialize().unwrap();
        at.run.rewrite(text.as_bytes());
        list.not_told(Some(&giving), None);
        drop(list);
        assert_eq!((at.shows(), at.row(APP).unsaved), (NOTHING, for_good));
        at.run.projects.look();
        assert_eq!(at.shows(), NOTHING);
        assert_eq!(at.saved(), (Trust::Restricted, Visibility::Core));
    }
}

/// The last write may have been done, and readings fail around it: "Nothing new was allowed" is true
/// all the same, and so is that something was.
#[test]
fn what_is_said_of_an_answer_is_true_when_a_write_may_have_been_done() {
    let wide = chosen(&[1, 2]);
    // Refused though the file had it, given, and refused without it.
    let mut seen = [false; 3];
    for trusts in [Trusts::No, Trusts::Yes, Trusts::ForNow] {
        for (nth, failing) in (1..=16).flat_map(|nth| [(nth, 1), (nth, 2), (nth, 3)]) {
            let case = format!("{trusts:?} {nth} {failing}");
            let at = Decides::new("decided-in-doubt", true);
            if trusts == Trusts::ForNow {
                at.forgets();
            }
            if trusts != Trusts::No {
                assert_eq!(at.allows(chosen(&[1])), Ok(()));
            }
            if trusts == Trusts::ForNow {
                at.remembers();
            }
            assert_eq!(at.shows().0, trusts, "{case}");
            let (before, shown) = (at.shows(), at.asks().unwrap());
            at.run.fail_writes(READINGS - 1);
            let read = at.run.disk.count(DiskStep::Read);
            for next in 0..failing {
                at.run.disk.fail(DiskStep::Read, read + nth + next);
            }
            let given = at.answers(&shown, wide.clone());
            let has = at.saved() == (Trust::Trusted, wide.clone());
            if given == Ok(()) && !has {
                // Whether it may be remembered could not be read either: it is for this run.
                assert_eq!(at.shows().1, wide, "{case}");
                let lasts = trusts == Trusts::Yes;
                assert!(lasts || at.shows().0 == Trusts::ForNow, "{case}");
                continue;
            }
            assert_eq!(
                at.shows() == (Trusts::Yes, wide.clone()),
                given.is_ok(),
                "{case}"
            );
            assert_eq!(at.shows() == before, given.is_err(), "{case}");
            assert_eq!(at.row(APP).unsaved, has && given.is_err(), "{case}");
            // One reading that fails is followed by one that says what the file has.
            assert!(failing > 1 || !has || given.is_ok(), "{case}");
            seen[match (&given, has) {
                (Ok(()), _) => 1,
                (Err(why), has) => {
                    assert_eq!(*why, Refused::NotSaved, "{case}");
                    if has { 0 } else { 2 }
                }
            }] = true;
            // Until no reading is left that fails.
            for _ in 0..12 {
                at.run.projects.look();
            }
            let (trusts, who) = at.shows();
            // The file has nothing of what is for this run alone.
            let saved = match trusts {
                Trusts::No => (Trust::Restricted, who),
                Trusts::Yes => (Trust::Trusted, who),
                Trusts::ForNow => (Trust::Restricted, Visibility::Core),
            };
            assert_eq!(at.saved(), saved, "{case}");
            assert_eq!(at.shows() == before, given.is_err(), "{case}");
            assert!(!at.row(APP).unsaved, "{case}");
        }
    }
    assert_eq!(seen, [true; 3]);
}

/// The file trusts the project still, and the answer that would have made that right is not saved.
#[test]
fn a_row_says_not_saved_also_after_an_answer_that_was_not() {
    let at = Decides::new("decided-takes", true);
    at.run.open(SITE);
    at.run.window.closes();
    assert_eq!(at.allows(Visibility::Core), Ok(()));
    let (app, site) = (at.id(APP), at.id(SITE));
    at.run.fail_writes(READINGS);
    assert_eq!(at.run.projects.stop_trusting(&app), Err(Refused::NotSaved));
    at.run.fail_writes(READINGS);
    assert_eq!(at.run.projects.remove(&site), Err(Refused::NotSaved));
    let shown = at.asks().unwrap();
    at.run.fail_writes(READINGS);
    let refused = at.answers(&shown, Visibility::Core);
    assert_eq!((refused, at.shows()), (Err(Refused::NotSaved), NOTHING));
    assert_eq!(at.saved().0, Trust::Trusted);
    assert!(at.row(APP).unsaved);
}

/// It asks its drive, which neither the interface nor whoever has the list waits for.
#[test]
fn a_folder_is_let_go_on_a_thread_of_its_own() {
    let at = Decides::new("decided-thread", false);
    let here = Some(std::thread::current().id());
    drop(at.asks().unwrap());
    assert!(at.hands.none_left());
    assert_ne!(
        at.hands.0.lock().unwrap().1,
        here,
        "a question that was not answered"
    );
    assert_eq!(at.allows(Visibility::Core), Ok(()));
    assert_eq!(at.holds(), 1);
    // As the interface does it.
    at.run.projects.takes(&at.id(APP), Taking::Trust).unwrap();
    assert!(at.hands.none_left());
    assert_ne!(at.hands.0.lock().unwrap().1, here);
}

#[test]
fn on_a_drive_without_lasting_numbers_an_answer_goes_to_no_file_and_ends_with_the_run() {
    let at = Decides::new("decided-drive", false);
    let before = at.run.bytes();
    let shown = at.asks().unwrap();
    assert_eq!(about(&shown).lasts, Lasts::OnThisDrive);
    assert_eq!(at.answers(&shown, Visibility::All), Ok(()));
    drop(shown);
    let for_now = (Trusts::ForNow, Visibility::All);
    assert_eq!(
        (at.shows(), at.trust()),
        (for_now.clone(), Some(Trust::Trusted))
    );
    assert_eq!((at.run.bytes(), at.holds()), (before, 1));
    // It is over each reading of the file, which has none of it.
    at.run.open(SITE);
    at.run.projects.look();
    assert_eq!((at.shows(), at.saved().0), (for_now, Trust::Restricted));
    assert_eq!(at.next().shows(), NOTHING);
    let Decides { run, hands, .. } = at;
    drop(run);
    assert!(hands.none_left(), "let go with the run");
}

#[test]
fn a_folder_that_was_held_is_let_go_when_its_trust_ends_or_it_leaves_the_list() {
    type End = fn(&Projects<MemoryDisk>, &ProjectId) -> Result<(), Refused>;
    let ends: [(End, bool); 3] = [
        (Projects::stop_trusting, true),
        (Projects::remove, true),
        (Projects::stop_sharing, false),
    ];
    for (n, (end, lets_go)) in ends.into_iter().enumerate() {
        let at = Decides::new("decided-let-go", false);
        assert_eq!(at.allows(Visibility::All), Ok(()));
        assert_eq!(at.holds(), 1);
        assert_eq!(end(&at.run.projects, &at.id(APP)), Ok(()));
        let holds = if lets_go {
            !at.hands.none_left()
        } else {
            at.holds() == 1
        };
        assert_eq!(holds, !lets_go, "{n}");
        assert_eq!(at.trust() == Some(Trust::Trusted), !lets_go, "{n}");
        // What it shared for this run follows the same rule as for good.
        if n == 0 {
            assert_eq!(at.shows(), (Trusts::No, Visibility::All));
        } else if n == 2 {
            assert_eq!(at.shows(), (Trusts::ForNow, Visibility::Core));
        }
    }
}

/// Another drive has the letter, and its folder has the same numbers.
#[test]
fn a_trust_for_the_run_ends_when_the_folder_is_not_the_held_one_any_more() {
    let at = Decides::new("decided-swapped", false);
    let elsewhere = Drives::default();
    elsewhere.put(APP, 11);
    let hold = |_: &Folder| Some(Hand::on(&elsewhere, (APP, 11), false, &at.hands));
    let shown = at
        .run
        .projects
        .ask(&at.id(APP), &mut at.run.drives.clone(), hold);
    assert_eq!(at.answers(&shown.unwrap(), Visibility::All), Ok(()));
    assert_eq!(at.trust(), Some(Trust::Trusted));
    elsewhere.remove(APP);
    assert_eq!(at.trust(), Some(Trust::Restricted));
    assert_eq!(at.shows().0, Trusts::No);
    // The drive is back, and the person is asked again all the same.
    elsewhere.put(APP, 11);
    assert_eq!(at.trust(), Some(Trust::Restricted));
}

#[test]
fn a_folder_that_was_given_another_name_is_let_go_as_it_is_opened() {
    let at = Decides::new("decided-renamed", false);
    assert_eq!(at.allows(Visibility::All), Ok(()));
    at.run.drives.rename(APP, MOVED);
    at.run.drives.put(r"C:\other", 1000);
    at.run.open(MOVED);
    let row = at.row(MOVED);
    assert_eq!((row.trusts, row.who), NOTHING);
    assert!(at.hands.none_left());
}

#[test]
fn with_remember_off_an_answer_lasts_for_the_run() {
    let at = Decides::new("decided-off", true);
    let before = at.run.bytes();
    // Turned off while the question is open, and before the next one.
    let mut shown = at.asks().unwrap();
    at.forgets();
    for _ in 0..2 {
        assert_eq!(at.answers(&shown, Visibility::All), Ok(()));
        assert_eq!(at.shows(), (Trusts::ForNow, Visibility::All));
        assert_eq!(at.run.bytes(), before);
        at.run.projects.stop_trusting(&at.id(APP)).unwrap();
        shown = at.asks().unwrap();
        assert_eq!(about(&shown).lasts, Lasts::NotRemembered);
    }
}

/// The trust is in the file from before: what is answered for this run does not make it shorter.
#[test]
fn with_remember_off_a_trust_that_the_file_has_is_not_shown_as_one_for_the_run() {
    let at = allowed("decided-off-trusted");
    at.forgets();
    let id = at.id(APP);
    for who in [Visibility::Core, Visibility::All] {
        let shown = at.asks().unwrap();
        let asked = about(&shown);
        assert_eq!((asked.trusted, asked.lasts), (true, Lasts::NotRemembered));
        assert_eq!(at.answers(&shown, who.clone()), Ok(()));
        assert_eq!(at.shows(), (Trusts::Yes, who));
        assert_eq!(at.saved().0, Trust::Trusted);
    }
    // One that ended is given for the run alone.
    at.run.projects.stop_trusting(&id).unwrap();
    assert_eq!(at.allows(Visibility::Core), Ok(()));
    assert_eq!(
        (at.shows().0, at.saved().0),
        (Trusts::ForNow, Trust::Restricted)
    );
}

/// The preference holds back what gives, and nothing that takes away.
#[test]
fn with_remember_off_what_is_taken_away_is_written() {
    for what in [Taking::Trust, Taking::Sharing, Taking::Place] {
        let at = allowed("decided-off-taken");
        at.forgets();
        let (id, projects) = (at.id(APP), &at.run.projects);
        let done = match what {
            Taking::Trust => projects.stop_trusting(&id),
            Taking::Sharing => projects.stop_sharing(&id),
            Taking::Place => projects.remove(&id),
        };
        assert_eq!(done, Ok(()));
        match what {
            Taking::Trust => assert_eq!(at.saved().0, Trust::Restricted),
            Taking::Sharing => assert_eq!(at.saved().1, Visibility::Core),
            Taking::Place => assert_eq!(paths(&at.run.saved()), [""; 0]),
        }
    }
}

/// A project that is seen by nobody, opened while nothing is remembered: it is in no file.
#[test]
fn a_project_of_this_run_alone_can_be_trusted_for_it() {
    let run = Run::new("decided-run-alone");
    run.drives.put(APP, 11);
    run.open_unremembered(APP);
    let at = Decides::on(run, true);
    at.forgets();
    assert_eq!(at.allows(Visibility::All), Ok(()));
    assert_eq!(at.shows(), (Trusts::ForNow, Visibility::All));
    at.run.projects.look();
    assert_eq!(at.trust(), Some(Trust::Trusted));
    assert_eq!(at.run.bytes(), None);
}

/// Each copy of the application reads the file before it writes a decision.
#[test]
fn a_decision_loses_nothing_that_another_copy_decided() {
    let at = Decides::new("decided-copies", true);
    at.run.open(SITE);
    at.run.window.closes();
    let other = at.next();
    let site = other.asks_about(&other.id(SITE)).unwrap();
    assert_eq!(other.answers(&site, chosen(&[2])), Ok(()));
    assert_eq!(at.allows(Visibility::All), Ok(()));
    let saved = at.run.saved();
    let who: Vec<_> = saved
        .projects()
        .iter()
        .map(|one| one.visibility().clone())
        .collect();
    assert_eq!(who, [Visibility::All, chosen(&[2])]);
    // What the other one takes back is seen with the next reading here.
    assert_eq!(other.run.projects.stop_sharing(&other.id(SITE)), Ok(()));
    assert_eq!(at.row(SITE).who, chosen(&[2]));
    at.run.projects.look();
    assert_eq!(at.row(SITE).who, Visibility::Core);
    // It took the project out of the list, so nothing can be given to it.
    let shown = at.asks().unwrap();
    assert_eq!(other.run.projects.remove(&other.id(APP)), Ok(()));
    assert_eq!(at.answers(&shown, Visibility::All), Err(Refused::Changed));
}

#[test]
fn the_list_shows_the_project_that_was_opened_last_first() {
    let at = Decides::new("decided-order", true);
    let shown = |at: &Decides| match at.run.projects.listed() {
        Listed::Projects(rows) => rows.into_iter().map(|row| row.path).collect::<Vec<_>>(),
        other => panic!("there is a list: {other:?}"),
    };
    at.run.open(SITE);
    assert_eq!(shown(&at), [SITE, APP]);
    at.run.open(APP);
    assert_eq!(shown(&at), [APP, SITE]);
    assert_eq!(at.run.another().projects.listed(), Listed::Unread);
}

fn aside(run: &Run) -> Vec<Vec<u8>> {
    let profile = run.projects.profile.as_ref().unwrap();
    let names = run.disk.names(profile.path().as_str()).into_iter();
    let kept =
        names.filter(|name| name.starts_with("projects.unrecognized-") && name.ends_with(".json"));
    kept.filter_map(|name| run.disk.file(&format!(r"{}\{name}", profile.path())))
        .collect()
}

#[test]
fn a_new_list_keeps_the_whole_file_that_could_not_be_read() {
    let big = vec![b' '; limits::PROJECTS + 10];
    for damaged in [b"damaged".to_vec(), big] {
        let at = allowed("decided-new-list");
        at.run.rewrite(&damaged);
        // A folder that is opened meanwhile waits for the new list.
        at.run.open(SITE);
        assert_eq!(at.run.projects.listed(), Listed::Unreadable);
        assert_eq!(at.run.projects.start_again(), Ok(()));
        assert_eq!(aside(&at.run), [damaged]);
        assert_eq!(paths(&at.run.saved()), [SITE]);
        assert_eq!(at.row(SITE).trusts, Trusts::No);
        // The new list is one like any other.
        let shown = at.asks_about(&at.id(SITE)).unwrap();
        assert_eq!(at.answers(&shown, Visibility::Core), Ok(()));
    }
}

/// A window that opened its folder while there was no list has it open in the new one, and one that
/// closed it meanwhile has not.
#[test]
fn a_folder_that_waited_for_a_list_is_open_in_its_window() {
    for closed in [false, true] {
        let at = allowed("decided-new-open");
        at.run.rewrite(b"damaged");
        at.run.open(SITE);
        if closed {
            at.run.window.closes();
        }
        assert_eq!(at.run.projects.start_again(), Ok(()));
        let id = at.id(SITE);
        assert_eq!(at.row(SITE).open, !closed);
        assert_eq!(at.run.window.id(), (!closed).then(|| id.clone()));
        let removed = if closed { Ok(()) } else { Err(Refused::Open) };
        assert_eq!(at.run.projects.remove(&id), removed);
    }
    // So it is when the file can be read again, for each window with the folder.
    let at = allowed("decided-read-open");
    let before = at.run.bytes().unwrap();
    at.run.rewrite(b"damaged");
    at.run.open(SITE);
    let other = at.run.projects.window();
    let opened = OpenedFolder {
        path: SITE.to_owned(),
        chain: at.run.drives.chain(SITE),
        remember: true,
    };
    at.run.register(&other.opens(opened, NOW + 9000));
    at.run.rewrite(&before);
    assert!(at.run.projects.look());
    let id = at.id(SITE);
    assert_eq!(
        (at.run.window.id(), other.id()),
        (Some(id.clone()), Some(id.clone()))
    );
    at.run.window.closes();
    assert_eq!(
        at.run.projects.remove(&id),
        Err(Refused::Open),
        "of the other window"
    );
    other.closes();
    assert_eq!(at.run.projects.remove(&id), Ok(()));
}

/// Nor when it was registered before its list was gone: the next one has it as another project.
#[test]
fn a_folder_that_was_open_before_its_list_was_gone_is_open_in_the_next_one() {
    for by_a_window in [false, true] {
        let at = allowed("decided-gone-open");
        let projects = &at.run.projects;
        at.run.open(SITE);
        let before = at.run.window.id();
        let other = projects.window();
        let opens = |path: &str| {
            let opened = OpenedFolder {
                path: path.to_owned(),
                chain: at.run.drives.chain(path),
                remember: true,
            };
            at.run.register(&other.opens(opened, NOW + 9000))
        };
        at.run.rewrite(b"damaged");
        if by_a_window {
            opens(APP);
        } else {
            assert!(!projects.look());
        }
        assert_eq!(projects.listed(), Listed::Unreadable);
        assert_eq!(projects.start_again(), Ok(()));
        opens(SITE);
        let id = at.id(SITE);
        assert_ne!(Some(&id), before.as_ref(), "{by_a_window}");
        other.closes();
        assert_eq!(at.run.window.id().as_ref(), Some(&id), "{by_a_window}");
        assert!(at.row(SITE).open);
        assert_eq!(projects.remove(&id), Err(Refused::Open));
        at.run.window.closes();
        assert_eq!(projects.remove(&id), Ok(()));
    }
}

/// What a window that closes asks: a write that hangs is not one that was done, and a folder that is
/// being registered is no loss.
#[test]
fn what_is_taken_away_is_not_saved_until_the_file_has_it() {
    let at = allowed("decided-on-its-way");
    let projects = &at.run.projects;
    let id = at.id(APP);
    assert!(projects.is_saved());
    let registering = at.run.opens(SITE, true);
    assert!(projects.writing() && projects.is_saved());
    drop(registering);
    for what in [Taking::Sharing, Taking::Trust] {
        assert_eq!(projects.takes(&id, what), Ok(()));
        assert!(!projects.is_saved(), "{what:?}");
        assert!(!at.row(APP).unsaved, "nothing went wrong yet");
        if what == Taking::Trust {
            // The next folder that opens brings it to the file as well.
            at.run.open(SITE);
        } else {
            assert_eq!(projects.saves(&id), Ok(()));
        }
        assert!(projects.is_saved(), "{what:?}");
    }
    // An answer takes it from somebody, and waits for the folder's drive.
    assert_eq!(at.allows(Visibility::All), Ok(()));
    let shown = at.asks().unwrap();
    let asked = at.answers_while(&shown, Visibility::Core, || {
        assert!(!projects.is_saved());
    });
    assert_eq!((asked, projects.is_saved()), (Ok(()), true));
    at.run.fail_writes(READINGS);
    assert_eq!(projects.remove(&id), Err(Refused::NotSaved));
    assert!(!projects.is_saved());
    assert!(projects.look() && projects.is_saved());
    // No file has what is trusted for this run alone.
    let at = Decides::new("decided-on-its-way-run", false);
    assert_eq!(at.allows(Visibility::All), Ok(()));
    let taken = at.run.projects.takes(&at.id(APP), Taking::Trust);
    assert_eq!((taken, at.run.projects.is_saved()), (Ok(()), true));
}

/// Of a file that it did not read, the list is the one that was known before.
#[test]
fn a_look_says_whether_the_file_was_read() {
    let at = allowed("decided-look");
    let (before, read) = (at.shows(), at.run.disk.count(DiskStep::Read));
    for nth in 1..=READINGS {
        at.run.disk.fail(DiskStep::Read, read + nth);
    }
    assert!(!at.run.projects.look());
    assert_eq!((at.shows(), at.run.problems()), (before, vec![]));
    assert!(at.run.projects.look());
    // One that is read and cannot be written was looked at, and the row says the rest.
    assert_eq!(at.run.projects.takes(&at.id(APP), Taking::Trust), Ok(()));
    at.run.fail_writes(READINGS);
    assert!(at.run.projects.look() && at.row(APP).unsaved);
    assert!(!at.run.projects.is_saved());
    at.run.rewrite(b"damaged");
    assert!(!at.run.projects.look());
    assert_eq!(at.run.projects.listed(), Listed::Unreadable);
}

/// The project is in no file, so the new list has it with the id that it had.
#[test]
fn a_new_list_begins_without_what_was_given_for_the_run() {
    let run = Run::new("decided-new-run");
    run.drives.put(APP, 11);
    run.open_unremembered(APP);
    run.window.closes();
    let at = Decides::on(run, true);
    at.forgets();
    assert_eq!(at.allows(Visibility::All), Ok(()));
    let id = at.id(APP);
    at.run.rewrite(b"damaged");
    at.run.projects.look();
    assert_eq!(at.run.projects.listed(), Listed::Unreadable);
    assert_eq!(at.run.projects.start_again(), Ok(()));
    assert_eq!((at.id(APP), at.shows()), (id, NOTHING));
    assert_eq!(at.trust(), Some(Trust::Restricted));
    assert!(at.hands.none_left());
}

#[test]
fn a_file_that_can_be_read_or_is_not_the_lists_own_is_never_put_aside() {
    let at = allowed("decided-kept-list");
    let before = at.run.bytes();
    assert_eq!(at.run.projects.start_again(), Ok(()));
    assert_eq!((at.run.bytes(), aside(&at.run)), (before, vec![]));
    assert_eq!(at.shows().0, Trusts::Yes);
    // What was given for this run goes on over a list that is not a new one, whose file has less.
    assert_eq!(at.allows(chosen(&[1])), Ok(()));
    at.forgets();
    assert_eq!(at.allows(Visibility::All), Ok(()));
    assert_eq!(at.run.projects.start_again(), Ok(()));
    assert_eq!(at.shows(), (Trusts::Yes, Visibility::All));
    assert_eq!(at.saved().1, chosen(&[1]));
    at.run.disk.remove_entry(&at.run.file).unwrap();
    at.run
        .disk
        .add_link(&at.run.file, r"C:\elsewhere.json")
        .unwrap();
    assert_eq!(at.run.projects.start_again(), Err(Refused::NotSaved));
    assert!(aside(&at.run).is_empty() && at.run.disk.exists(&at.run.file));
}

/// A plugin sees what is given when the person answered, and not before.
#[test]
fn a_plugin_sees_a_project_once_the_person_shared_it() {
    let at = Decides::new("decided-seen", true);
    share_all(&at.run);
    at.run.projects.look();
    let mut reader = reader(&at.run);
    assert_eq!(reader.sees(), one("app", false));
    assert_eq!(at.run.projects.stop_sharing(&at.id(APP)), Ok(()));
    let shown = at.asks().unwrap();
    assert_eq!(reader.sees(), Some(vec![]));
    at.run.fail_writes(READINGS);
    assert_eq!(at.answers(&shown, Visibility::All), Err(Refused::NotSaved));
    assert_eq!(reader.sees(), Some(vec![]));
    assert_eq!(at.allows(Visibility::All), Ok(()));
    assert_eq!(reader.sees(), one("app", true));
    assert_eq!(at.run.projects.stop_trusting(&at.id(APP)), Ok(()));
    assert_eq!(
        reader.sees(),
        one("app", false),
        "it still sees that it is there"
    );
}

#[test]
fn no_debug_form_of_a_decision_holds_the_path_or_the_name() {
    let at = allowed("decided-debug");
    let forms = [
        format!("{:?}", at.asks().unwrap()),
        format!(
            "{:?}",
            Allowed::in_a_test(&about(&at.asks().unwrap()), Visibility::All)
        ),
        format!("{:?}", at.run.projects.listed()),
        format!("{:?}", at.row(APP)),
    ];
    for form in forms {
        assert!(!form.contains("app") && !form.contains("work"), "{form}");
    }
}

/// The list shares its project with one that was uninstalled, whose number and id the plugin has
/// that is new at this start: nobody can choose the new one before the file has nothing of the
/// other, and what is shared with it then stays.
#[test]
fn a_new_plugin_is_chosen_only_after_the_list_forgot_the_one_before_it() {
    let before = shared("projects-chosen-new");
    share_with_own(&before);
    let (own, plugins) = (own(), Plugins::default());
    let named = listed_as(&own).unwrap();
    let at = Decides::on(before.another(), true);
    let viewers = Viewers::new([&own], &known([]));
    at.run.projects.show_to(plugins.clone(), viewers);
    at.run.fail_writes(READINGS);
    at.run.projects.load();
    assert!(!at.run.projects.may_share_with(&named), "the file has it");
    at.run.projects.load();
    assert!(at.run.projects.may_share_with(&named));
    let mut new = Reader::on(&plugins, &own);
    assert_eq!(new.sees(), Some(vec![]));

    let who = Visibility::Chosen(Chosen::new(vec![named]).unwrap());
    assert_eq!(at.allows(who.clone()), Ok(()));
    assert_eq!(new.sees(), one("app", true));
    at.run.open(SITE);
    assert_eq!(new.sees(), one("app", true));
    assert_eq!(at.saved().1, who);
}

/// The file could not be written as it was read for the plugins, and was with the next folder.
#[test]
fn a_new_plugin_can_be_chosen_as_soon_as_a_write_left_nothing_of_the_one_before_it() {
    let before = shared("projects-chosen-later");
    share_with_own(&before);
    let (own, plugins) = (own(), Plugins::default());
    let named = listed_as(&own).unwrap();
    let at = Decides::on(before.another(), true);
    let viewers = Viewers::new([&own], &known([]));
    at.run.projects.show_to(plugins.clone(), viewers);
    at.run.fail_writes(READINGS);
    at.run.projects.load();
    assert!(!at.run.projects.may_share_with(&named));
    at.run.open(SITE);
    assert!(at.run.projects.may_share_with(&named));
    let mut new = Reader::on(&plugins, &own);
    assert_eq!(new.sees(), Some(vec![]), "nothing of what the other saw");
}

/// The plugins start anew without one that a project was shared with, or while the person is asked.
#[test]
fn what_was_given_for_the_run_goes_with_the_plugin_that_had_it() {
    let own = own();
    let named = listed_as(&own).unwrap();
    let who = Visibility::Chosen(Chosen::new(vec![named, plugin(2)]).unwrap());
    let there = || Viewers::new([&own], &known([&own]));
    let gone = || Viewers::new([], &known([]));

    let at = Decides::new("projects-gone-given", false);
    assert_eq!(
        at.allows(who.clone()),
        Ok(()),
        "while nobody knows which there are"
    );
    assert_eq!(at.shows(), (Trusts::ForNow, who));
    at.run.projects.show_to(Plugins::default(), there());
    let only = Visibility::Chosen(Chosen::new(vec![listed_as(&own).unwrap()]).unwrap());
    assert_eq!(at.shows(), (Trusts::ForNow, only.clone()));
    at.run.projects.show_to(Plugins::default(), gone());
    at.run.projects.look();
    assert_eq!(at.shows(), (Trusts::ForNow, Visibility::Core));

    let at = Decides::new("projects-gone-asked", true);
    at.run.projects.show_to(Plugins::default(), there());
    let shown = at.asks().unwrap();
    at.run.projects.show_to(Plugins::default(), gone());
    let refused = at.answers(&shown, only.clone());
    assert_eq!((refused, at.shows()), (Err(Refused::Changed), NOTHING));
    at.run.projects.show_to(Plugins::default(), there());
    assert_eq!(at.allows(only.clone()), Ok(()));
    assert_eq!(at.shows(), (Trusts::Yes, only));
}
