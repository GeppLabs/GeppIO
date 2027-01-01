//! What the file does not get: an opening whose write failed, and one with "Remember project and
//! saved tabs" off.

use super::*;

const THIRD: &str = r"C:\work\third";

/// The three folders are there.
fn run(tag: &str) -> Run {
    let run = Run::new(tag);
    for (path, index) in [(APP, 11), (SITE, 12), (THIRD, 13)] {
        run.drives.put(path, index);
    }
    run
}

#[test]
fn a_failed_write_is_tried_again() {
    let run = run("projects-failed");
    run.open(APP);
    let old = run.bytes();
    // One failure passes within the registration.
    run.fail_writes(1);
    run.open(APP);
    assert_ne!(run.bytes(), old);
    let old = run.bytes();
    run.fail_writes(READINGS);
    run.open(SITE);
    assert_eq!(run.bytes(), old);
    assert_eq!(
        run.listed().unwrap(),
        [APP, SITE],
        "the run goes on with it"
    );
    assert_eq!(run.problems(), [], "nothing the person has to know");
    let id = run.projects.readable().unwrap().projects()[1].id().clone();
    run.open(THIRD);
    let saved = run.saved();
    assert_eq!(paths(&saved), [APP, SITE, THIRD]);
    assert_eq!(saved.projects()[1].id(), &id);
    assert_eq!(saved.projects()[1].opened_ms(), Some(NOW + 3000));
    // It waits no more: the file goes on without what another program takes out.
    run.disk.remove_entry(&run.file).unwrap();
    run.open(THIRD);
    assert_eq!(paths(&run.saved()), [THIRD]);
}

/// The folder that waited is opened again, or another one is at its path by then.
#[test]
fn a_later_opening_takes_the_place_of_the_one_that_waited() {
    let run = run("projects-replaced");
    run.fail_writes(READINGS);
    run.open(APP);
    let id = run.projects.readable().unwrap().projects()[0].id().clone();
    run.fail_writes(READINGS);
    run.open(APP);
    run.open(APP);
    let saved = run.saved();
    assert_eq!(saved.projects().len(), 1);
    assert_eq!(saved.projects()[0].id(), &id, "the id it had in this run");
    run.fail_writes(READINGS);
    run.open(SITE);
    run.drives.put(SITE, 14);
    run.open(SITE);
    assert_eq!(paths(&run.saved()), [APP, SITE]);
    assert_eq!(run.listed().unwrap(), [APP, SITE]);
    let folder = run.saved().projects()[1].folder().identity();
    assert_eq!(folder.index, 14);
}

/// Another copy of the application registered later what waits here: its word stays.
#[test]
fn what_waited_undoes_nothing_later_in_the_file() {
    let run = run("projects-overtaken");
    let other = run.another();
    run.fail_writes(READINGS);
    run.open(APP);
    run.fail_writes(READINGS);
    run.open(SITE);
    other.now.set(run.now.get());
    // One folder was renamed, and another one is where the second was.
    let web = r"C:\work\web";
    run.drives.rename(APP, web);
    other.open(web);
    run.drives.put(SITE, 14);
    other.open(SITE);
    run.now.set(other.now.get());
    run.open(THIRD);
    let saved = run.saved();
    assert_eq!(paths(&saved), [web, SITE, THIRD]);
    assert_eq!(saved.projects()[1].folder().identity().index, 14);
    assert_eq!(run.projects.readable(), Some(saved));
}

#[test]
fn with_remember_off_the_path_is_not_written() {
    let run = run("projects-off");
    run.open_unremembered(APP);
    assert_eq!(run.listed().unwrap(), [APP], "the run knows it");
    assert_eq!(run.bytes(), None);
    let id = run.projects.readable().unwrap().projects()[0].id().clone();
    run.open(SITE);
    assert_eq!(paths(&run.saved()), [SITE]);
    let listed = run.projects.readable().unwrap();
    assert_eq!(paths(&listed), [SITE, APP]);
    assert_eq!(listed.projects()[1].id(), &id);
    // A folder of the file: neither the new path nor the moment goes there.
    let saved = run.bytes();
    let web = r"C:\work\web";
    run.drives.rename(SITE, web);
    run.open_unremembered(web);
    assert_eq!(run.bytes(), saved);
    let listed = run.projects.readable().unwrap();
    assert_eq!(paths(&listed), [web, APP]);
    assert_eq!(listed.projects()[0].opened_ms(), Some(NOW + 3000));
}

#[test]
fn turning_it_on_writes_the_open_project_at_its_next_opening() {
    let run = run("projects-on");
    run.open_unremembered(APP);
    let id = run.projects.readable().unwrap().projects()[0].id().clone();
    run.open(APP);
    let saved = run.saved();
    assert_eq!(paths(&saved), [APP]);
    assert_eq!(saved.projects()[0].id(), &id);
    assert_eq!(run.projects.readable(), Some(saved));
    // The opening that was known for the run alone is over.
    run.disk.remove_entry(&run.file).unwrap();
    run.open(SITE);
    assert_eq!(run.listed().unwrap(), [SITE]);
}

/// An opening with the preference off writes nothing, what waited included.
#[test]
fn with_remember_off_what_waited_goes_on_waiting() {
    let run = run("projects-off-waits");
    run.fail_writes(READINGS);
    run.open(APP);
    run.open_unremembered(SITE);
    assert_eq!(run.bytes(), None);
    assert_eq!(run.listed().unwrap(), [APP, SITE]);
    run.open(THIRD);
    assert_eq!(paths(&run.saved()), [APP, THIRD]);
    assert_eq!(run.listed().unwrap(), [APP, THIRD, SITE]);
}

/// What waits is bounded, and what is left out is the oldest.
#[test]
fn no_more_openings_wait_than_a_list_has_projects() {
    let run = Run::new("projects-many");
    let path = |n: usize| format!(r"C:\work\{n}");
    for n in 0..=PROJECTS {
        run.drives.put(&path(n), 5000 + n as u64);
        let registering = run.opens(&path(n), false);
        let opening = registering.inspected(&mut run.drives.clone()).unwrap();
        lock(&run.projects.list).unreadable(&opening, registering.seat);
    }
    run.drives.put(SITE, 12);
    run.open(SITE);
    let form = format!("{:?}", run.projects);
    assert!(form.contains(&format!("waiting: {PROJECTS},")), "{form}");
    let listed = run.listed().unwrap();
    assert!(!listed.contains(&path(0)) && listed.contains(&path(PROJECTS)));
    assert_eq!(paths(&run.saved()), [SITE]);
}
