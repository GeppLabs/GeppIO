//! What each installation may see of the projects on this computer: made by the application out of
//! its own list ([`Views`]), left in one place ([`ProjectViews`]), and read there by the broker as
//! it decides and answers.
//!
//! A view says three things of a project: the key this one installation knows it by, its name and
//! whether the person trusts it ([`SeenProject`]). Where the project is, who made it, who else sees
//! it and its id in the application's list are not here, so nothing past this point can tell them.
//! A project that an installation may not see is not in its view: before anything is asked, "not
//! shared" and "not there" are one and the same. While the application has no list, not read yet or
//! not readable, there are no views at all, which is told apart: a plugin that took it for an empty
//! list would throw away what it keeps about its projects.
//!
//! **The place holds the latest views, and is no message.** What waits in a queue can find it full
//! or be read after a newer one; what takes a project away from a plugin must do neither. The
//! application puts the views there and goes on: the place is held only while one of the two sides
//! takes or changes what is there, so neither ever waits for the other's work. It outlives the
//! host: one that starts after another, whatever ended that one, begins with what was put there
//! last.
//!
//! **An installation that ended sees nothing any more**, nor does one that comes back under its
//! whole identity while this process runs: the application may still make its views of what it knew
//! before.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use geppio_plugin_api::ProjectKey;

use crate::identity::Installation;

/// A project as one installation sees it.
#[derive(Clone, PartialEq, Eq)]
pub struct SeenProject {
    /// The key it knows the project by; another installation has another one.
    pub key: ProjectKey,
    /// Its name: its folder's, or the letter of a whole drive (`D:`), until the person gives it
    /// another.
    pub name: String,
    /// Whether the person trusts it, as the application's list records it. The folder may be
    /// another one by now, so what is to reach into it has the folder looked at again first.
    pub trusted: bool,
}

/// Without the name, which is the person's.
impl fmt::Debug for SeenProject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SeenProject")
            .field("key", &self.key)
            .field("trusted", &self.trusted)
            .finish_non_exhaustive()
    }
}

/// What each installation may see of the projects, in the order they were added. One that is not
/// here sees none. The default is what there is while the application has no list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Views {
    /// `None` without a list.
    of: Option<BTreeMap<Installation, Vec<SeenProject>>>,
}

impl Views {
    /// The views of a list that was read, in which nobody sees a project yet.
    pub fn of_a_list() -> Views {
        Views {
            of: Some(BTreeMap::new()),
        }
    }

    /// `installation` sees `projects` of the list and no other, whatever it saw in these before.
    pub fn give(&mut self, installation: Installation, projects: Vec<SeenProject>) {
        let of = self.of.get_or_insert_default();
        of.insert(installation, projects);
    }

    /// What `installation` sees. The whole identity counts: another publisher's plugin of that id,
    /// or another installation of the same plugin, sees nothing of it.
    pub fn of(&self, installation: &Installation) -> &[SeenProject] {
        let seen = self.of.as_ref().and_then(|of| of.get(installation));
        seen.map_or(&[], Vec::as_slice)
    }

    /// Whether the application has a list.
    pub(crate) fn listed(&self) -> bool {
        self.of.is_some()
    }

    /// Whether `installation` is told the same by these and by `others`.
    pub(crate) fn same_for(&self, others: &Views, installation: &Installation) -> bool {
        self.listed() == others.listed() && self.of(installation) == others.of(installation)
    }

    /// The project that `installation` knows by `key`, if it sees one.
    pub(crate) fn one(&self, installation: &Installation, key: ProjectKey) -> Option<&SeenProject> {
        self.of(installation).iter().find(|seen| seen.key == key)
    }
}

/// The place of the latest [`Views`]; clones share it (see the module documentation).
#[derive(Clone, Debug, Default)]
pub struct ProjectViews {
    latest: Arc<Mutex<Latest>>,
}

#[derive(Debug, Default)]
struct Latest {
    views: Arc<Views>,
    /// The installations that ended in this process: no more of them than that.
    gone: BTreeSet<Installation>,
}

impl Latest {
    /// `views` take the place, without what they have for an installation that ended. Gives back
    /// the ones before.
    fn put(&mut self, mut views: Views) -> Arc<Views> {
        if let Some(of) = &mut views.of {
            of.retain(|installation, _| !self.gone.contains(installation));
        }
        std::mem::replace(&mut self.views, Arc::new(views))
    }
}

impl ProjectViews {
    /// Puts `views` in the place of the ones before. From here on no request of a plugin is
    /// answered from those; the plugins whose own view changed are told once the host looks, so
    /// whoever puts them there also wakes it.
    pub fn set(&self, views: Views) {
        let before = self.place().put(views);
        // The ones before go here, once the place is free again.
        drop(before);
    }

    /// `installation` ended. Whatever these or later views have for it is shown to nobody while
    /// this process runs: it was shared with the one that ended, and one that is installed under
    /// the same identity is not that one.
    pub(crate) fn forget(&self, installation: &Installation) {
        let mut latest = self.place();
        latest.gone.insert(installation.clone());
        if !latest.views.of(installation).is_empty() {
            let views = Views::clone(&latest.views);
            latest.put(views);
        }
    }

    /// The views as they are now.
    pub(crate) fn latest(&self) -> Arc<Views> {
        Arc::clone(&self.place().views)
    }

    /// Whether these are not `views` any more.
    pub(crate) fn newer_than(&self, views: &Arc<Views>) -> bool {
        !Arc::ptr_eq(&self.place().views, views)
    }

    /// A thread that panicked while it held the place left it whole: each change there is one
    /// step.
    fn place(&self) -> MutexGuard<'_, Latest> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;
    use crate::fixtures::{OTHER, READER, installation};

    fn seen(n: u8, name: &str) -> SeenProject {
        SeenProject {
            key: ProjectKey::from_bytes([n; 16]),
            name: name.to_owned(),
            trusted: true,
        }
    }

    /// The same id with another number, and the same number with another id, see nothing.
    #[test]
    fn a_view_is_one_whole_installations() {
        let reader = installation(READER, 1);
        let mut views = Views::default();
        views.give(reader.clone(), vec![seen(1, "Notes"), seen(2, "Site")]);
        assert_eq!(views.of(&reader), [seen(1, "Notes"), seen(2, "Site")]);
        for other in [installation(READER, 2), installation(OTHER, 1)] {
            assert_eq!(views.of(&other), [], "{other:?}");
            assert_eq!(views.one(&other, seen(1, "").key), None, "{other:?}");
        }
        assert_eq!(views.one(&reader, seen(2, "").key), Some(&seen(2, "Site")));
        assert_eq!(views.one(&reader, seen(3, "").key), None);
        views.give(reader.clone(), vec![seen(3, "Site")]);
        assert_eq!(views.of(&reader), [seen(3, "Site")]);
        // A list in which it sees nothing is not the same as no list.
        let (empty, none) = (Views::of_a_list(), Views::default());
        assert_eq!((empty.of(&reader), none.of(&reader)), (&[][..], &[][..]));
        assert!(!empty.same_for(&none, &reader));
        assert!(empty.same_for(&views, &installation(READER, 2)));
    }

    /// A name is what the person called their work: no diagnostics has it, by whatever they print.
    #[test]
    fn no_debug_form_has_the_name_of_a_project() {
        let place = ProjectViews::default();
        let mut views = Views::default();
        views.give(installation(READER, 1), vec![seen(1, "Payroll")]);
        place.set(views.clone());
        let printed = format!("{:?} {views:?} {place:?}", seen(1, "Payroll"));
        assert!(!printed.contains("Payroll") && printed.contains("trusted"));
    }

    /// What the application goes on giving to one that ended reaches nobody, also not one that has
    /// its number and its id again; another installation of the plugin keeps its own.
    #[test]
    fn an_installation_that_ended_has_no_view_any_more() {
        let (reader, second) = (installation(READER, 1), installation(READER, 2));
        let place = ProjectViews::default();
        let mut views = Views::default();
        for one in [&reader, &second] {
            views.give(one.clone(), vec![seen(1, "Notes")]);
        }
        place.set(views.clone());
        let read = place.latest();
        place.forget(&reader);
        assert!(place.newer_than(&read));
        for _ in 0..2 {
            let latest = place.latest();
            assert_eq!((latest.of(&reader), latest.of(&second).len()), (&[][..], 1));
            assert!(latest.listed());
            place.set(views.clone());
        }
        // One that sees nothing leaves the views as they are, so nobody looks at them again.
        let read = place.latest();
        place.forget(&installation(OTHER, 1));
        assert!(!place.newer_than(&read));
    }

    /// A side that panics while it holds the place takes nothing back: neither what was put there,
    /// nor the way to put something else.
    #[test]
    fn a_panic_at_the_place_loses_nothing() {
        let reader = installation(READER, 1);
        let place = ProjectViews::default();
        let mut views = Views::default();
        views.give(reader.clone(), vec![seen(1, "Notes")]);
        place.set(views);
        let read = place.latest();

        let died = catch_unwind(AssertUnwindSafe(|| {
            let _held = place.place();
            panic!("as it held the place");
        }));
        assert!(died.is_err() && place.latest.is_poisoned());

        assert_eq!(place.latest().of(&reader), [seen(1, "Notes")]);
        assert!(!place.newer_than(&read));
        place.set(Views::default());
        assert!(place.newer_than(&read));
        assert_eq!(place.latest().of(&reader), []);
        assert_eq!(read.of(&reader).len(), 1, "what was read is as it was read");
    }
}
