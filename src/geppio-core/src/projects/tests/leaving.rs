//! What leaves the list, for whom, and what never does.

use super::*;

/// What a decision is called, and what it changes.
pub(super) type Decision = (&'static str, fn(&mut Project));

/// Each decision a person makes about a project, alone.
pub(super) fn decisions() -> [Decision; 4] {
    [
        ("trusted", |p| p.trust = Trust::Trusted),
        ("shared with all", |p| p.visibility = Visibility::All),
        ("shared by choice", |p| p.visibility = chosen(&[1])),
        ("named", |p| p.given_name = named("Mine")),
    ]
}

/// The folders `C:\p0`, `C:\p1` and so on, opened in GeppIO Code until the list is full, each
/// one after the one before it; the project of `C:\p<n>` has the id `n`.
fn full() -> Index {
    let mut index = Index::default();
    for n in 0..PROJECTS as u64 {
        let folder = folder(&format!(r"C:\p{n}"), 100 + n);
        let opened = open_at(&mut index, folder, n, NOW + n);
        assert!(opened.added && opened.dropped.is_empty(), "{n}");
    }
    index
}

#[test]
fn an_undecided_project_leaves_with_its_path() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    // Another folder is there now, in any letter case of the path.
    let new = open(&mut index, folder(r"C:\Work\APP", 21), 2);
    assert_eq!((new.added, new.dropped), (true, vec![id(1)]));
    assert_eq!(ids(&index), [id(2)]);
    // So it is when a folder of the list is found there.
    enter(&mut index, folder(r"C:\work\old", 31), 3);
    let back = open(&mut index, folder(r"C:\work\old", 21), 4);
    assert_eq!(path_before(&back), Some(r"C:\Work\APP"));
    assert_eq!((back.id, back.dropped), (id(2), vec![id(3)]));
    assert!(back.changed && !back.added);
    // Another path is another matter.
    let other = open(&mut index, folder(r"C:\work\new", 41), 5);
    assert_eq!((other.added, other.dropped), (true, vec![]));
}

#[test]
fn an_entry_with_a_decision_is_never_dropped() {
    let replace = |decide: fn(&mut Project)| {
        let mut index = Index::default();
        enter(&mut index, folder(r"C:\work\app", 11), 1);
        decide(&mut index.projects[0]);
        let dropped = open(&mut index, folder(r"C:\work\app", 21), 2).dropped;
        (dropped, ids(&index))
    };
    assert_eq!(replace(|_| {}), (vec![id(1)], vec![id(2)]), "without one");
    let by_plugin: Decision = ("a plugin's", |p| p.creator = Creator::Plugin(plugin(1)));
    let deciding = || decisions().into_iter().chain([by_plugin]);
    for (name, decide) in deciding() {
        assert_eq!(replace(decide), (vec![], vec![id(1), id(2)]), "{name}");
    }
    // A full list of them takes no other folder, and stays as it is.
    let mut index = full();
    for (project, (_, decide)) in index.projects.iter_mut().zip(deciding().cycle()) {
        decide(project);
    }
    let before = index.clone();
    let new = folder(r"C:\new", 9_000);
    let refused = index.register(new, Creator::GeppioCode, &[], id(9_000), NOW);
    assert_eq!(refused, Err(IndexError::Full));
    assert!(index == before);
}

/// The name is a decision for as long as it is given, also once the folder has the same one.
#[test]
fn a_given_name_is_a_decision_whatever_the_folder_is_called() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    index.projects[0].given_name = named("web");
    let renamed = open(&mut index, folder(r"C:\work\web", 11), 2);
    assert!(renamed.previous.is_some() && !renamed.added);
    let replaced = open(&mut index, folder(r"C:\work\web", 21), 3);
    assert_eq!((replaced.added, replaced.dropped), (true, vec![]));
    assert_eq!(ids(&index), [id(1), id(3)]);
}

#[test]
fn a_full_list_gives_the_place_of_the_one_opened_longest_ago() {
    let mut index = full();
    index.projects[0].trust = Trust::Trusted;
    index.projects[1].visibility = Visibility::All;
    // A folder of the list needs no place, and goes to the end of those that wait.
    let known = open_at(&mut index, folder(r"C:\p2", 102), 9_000, NOW + 9_000);
    assert_eq!((known.id, known.dropped), (id(2), vec![]));
    let added = open_at(&mut index, folder(r"C:\new", 9_000), 9_000, NOW + 9_001);
    assert_eq!((added.added, added.dropped), (true, vec![id(3)]));
    assert_eq!(index.projects().len(), PROJECTS);
    assert_eq!(&ids(&index)[..4], [id(0), id(1), id(2), id(4)]);
    assert_eq!(index.projects().last().map(Project::id), Some(&id(9_000)));
    // One at the same path leaves first, and then nobody gives a place.
    let replaced = open(&mut index, folder(r"C:\p200", 9_001), 9_001);
    assert_eq!(replaced.dropped, [id(200)]);
    assert_eq!(index.projects().len(), PROJECTS);
    // Of two opened at one moment, the first of the list.
    index.projects[5].opened_ms = Some(NOW);
    index.projects[7].opened_ms = Some(NOW);
    let first = index.projects[5].id.clone();
    let tie = open_at(&mut index, folder(r"C:\new2", 9_002), 9_002, NOW + 9_002);
    assert_eq!(tie.dropped, [first]);
}

/// A window has the project: it stays, whatever else would leave.
#[test]
fn an_open_project_never_leaves() {
    let person = Creator::GeppioCode;
    let mut index = full();
    let in_use = [id(0), id(1)];
    let new = folder(r"C:\new", 9_000);
    let added = index.register(new, person.clone(), &in_use, id(9_000), NOW);
    assert_eq!(added.map(|added| added.dropped), Ok(vec![id(2)]));
    // Another folder at its path does not take it out either.
    let there = folder(r"C:\p0", 9_001);
    let added = index.register(there, person.clone(), &in_use, id(9_001), NOW);
    assert_eq!(added.map(|added| added.dropped), Ok(vec![id(9_000)]));
    // With all of them open there is no place, and nothing changes.
    let all = ids(&index);
    let before = index.clone();
    let new = folder(r"C:\newer", 9_002);
    let refused = index.register(new, person, &all, id(9_002), NOW);
    assert_eq!(refused, Err(IndexError::Full));
    assert!(index == before);
}

#[test]
fn a_plugins_registration_takes_nothing_out() {
    // At the path of an undecided project: both stay.
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    let asked = ask(&mut index, folder(r"C:\work\app", 21), 2).unwrap();
    assert_eq!((asked.added, asked.dropped), (true, vec![]));
    enter(&mut index, folder(r"C:\work\old", 31), 3);
    // Nor does a folder of the list that the plugin finds there.
    let found = ask(&mut index, folder(r"C:\work\old", 21), 4).unwrap();
    assert_eq!(path_before(&found), Some(r"C:\work\app"));
    assert_eq!((found.id, found.dropped), (id(2), vec![]));
    assert_eq!(ids(&index), [id(1), id(2), id(3)]);
    // In a full list, with 256 projects that would leave for a folder the person opens.
    let mut index = full();
    let before = index.clone();
    let refused = ask(&mut index, folder(r"C:\new", 9_000), 9_000);
    assert_eq!(refused, Err(IndexError::Full));
    assert!(index == before);
    // A folder of the list needs no place.
    assert!(ask(&mut index, folder(r"C:\p7", 107), 9_000).is_ok_and(|asked| !asked.added));
}

#[test]
fn plugins_create_at_most_half_of_the_projects() {
    let mut index = Index::default();
    let place = |n: u64| folder(&format!(r"C:\p{n}"), 100 + n);
    let half = PLUGIN_PROJECTS as u64;
    // What the person opened does not count.
    enter(&mut index, place(1_000), 1_000);
    for n in 0..half {
        // All installations together, two of them here.
        let by = Creator::Plugin(plugin(1 + n % 2));
        let asked = index.register(place(n), by, &[], id(n), NOW);
        assert!(asked.is_ok_and(|asked| asked.added), "{n}");
    }
    let before = index.clone();
    let refused = ask(&mut index, place(half), half);
    assert_eq!(refused, Err(IndexError::Full), "with 127 places free");
    assert!(index == before);
    // The other half is the person's, and what a plugin created gives no place to more.
    for n in half..2 * half - 1 {
        enter(&mut index, place(n), n);
    }
    assert_eq!(index.projects().len(), PROJECTS);
    let next = open(&mut index, place(1_001), 1_001);
    assert_eq!(next.dropped, [id(1_000)]);
}

/// A refusal comes before anything leaves.
#[test]
fn a_refused_folder_takes_nothing_out() {
    let mut index = Index::default();
    enter(&mut index, folder(r"C:\work\app", 11), 1);
    enter(&mut index, folder(r"C:\work\web", 12), 2);
    let before = index.clone();
    let there = folder(r"C:\work\app", 21);
    let taken = index.register(there.clone(), Creator::GeppioCode, &[], id(2), NOW);
    assert_eq!(taken, Err(IndexError::Invalid(Invalid::DuplicateId)));
    assert!(index == before);
    let added = open(&mut index, there, 3);
    assert_eq!(added.dropped, [id(1)], "and with an id of its own it does");
}
