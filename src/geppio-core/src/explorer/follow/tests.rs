use super::*;
use crate::explorer::ExplorerError;

const A: NodeId = NodeId(2);
const B: NodeId = NodeId(3);
const C: NodeId = NodeId(4);

fn shown(ids: &[NodeId]) -> HashMap<NodeId, ()> {
    ids.iter().map(|id| (*id, ())).collect()
}

/// `ids` show, and were looked at in no time at 0.
fn following(ids: &[NodeId]) -> Follow {
    let mut follow = Follow::default();
    follow.show(&shown(ids), Some(0));
    for (id, _) in follow.begin(0) {
        assert!(!follow.looked(id, 0, None, 0));
    }
    assert!(!follow.is_busy(), "at rest nothing is due");
    assert_eq!(follow.due(), None);
    follow
}

fn heard(name: &str) -> Names {
    let mut names = Names::default();
    names.hear(name, true);
    names
}

fn begun(follow: &mut Follow, now: Millis) -> Vec<NodeId> {
    follow.begin(now).into_iter().map(|(id, _)| id).collect()
}

const PASSING: Refusal = Refusal {
    error: ExplorerError::Unavailable,
    passing: true,
};
const LASTING: Refusal = Refusal {
    error: ExplorerError::Limit,
    passing: false,
};

#[test]
fn a_folder_is_due_when_it_starts_to_show_and_forgotten_when_it_does_not() {
    let mut follow = following(&[A]);
    follow.show(&shown(&[A, B]), Some(700));
    assert_eq!(follow.due(), Some(700), "the one that is new, alone");
    assert_eq!(begun(&mut follow, 699), []);
    assert_eq!(begun(&mut follow, 700), [B]);
    assert!(follow.is_busy(), "it is being looked at");
    assert_eq!(follow.due(), None, "nothing else is");
    follow.hear(A, Names::default(), 750);
    assert!(follow.is_looking());
    follow.show(&shown(&[A]), Some(800));
    assert!(
        !follow.is_looking() && follow.is_busy(),
        "the other one is due"
    );
    assert_eq!(begun(&mut follow, 900), [A]);
    assert!(!follow.looked(A, 0, None, 900));
    assert!(!follow.is_busy());
    // What comes of its look by then changes nothing, and neither does a notice.
    assert!(!follow.looked(B, 5, Some(LASTING), 810));
    follow.again(B, 810);
    follow.hear(B, heard("x"), 810);
    assert_eq!(follow.due(), None);
    // One that will be heard of anyway is not due until then.
    follow.show(&shown(&[A, B]), None);
    assert_eq!(follow.due(), None);
    follow.hear(B, Names::default(), 900);
    assert_eq!(follow.due(), Some(900 + GATHER));
}

#[test]
fn one_folder_is_looked_at_or_all_of_them() {
    let mut follow = following(&[A, B]);
    follow.look(Some(B), 50);
    assert_eq!(begun(&mut follow, 50), [B]);
    assert!(!follow.looked(B, 0, None, 50));
    follow.look(None, 60);
    assert_eq!(begun(&mut follow, 60), [A, B]);
}

/// Notices are gathered from the first one on, so those that keep coming do not put it off.
#[test]
fn a_notice_waits_a_moment_and_no_more() {
    let mut follow = following(&[A, B]);
    let first = 1_000;
    for now in (first..first + GATHER).step_by(10) {
        follow.hear(A, heard("x"), now);
        assert_eq!(follow.due(), Some(first + GATHER));
        assert_eq!(begun(&mut follow, now), []);
    }
    assert_eq!(follow.begin(first + GATHER), [(A, heard("x"))]);
    // What is heard during the look makes it due again, after it.
    follow.hear(A, heard("y"), 1_200);
    assert_eq!(begun(&mut follow, 9_000), []);
    assert!(!follow.looked(A, 0, None, 9_000));
    assert_eq!(follow.begin(9_000), [(A, heard("y"))]);
}

/// The names of a look that came to nothing are heard again, before the ones that came since.
#[test]
fn a_look_that_came_to_nothing_is_made_again_for_the_same_names() {
    let mut follow = following(&[A]);
    let mut names = heard("x");
    names.hear("y", false);
    follow.hear(A, names, 0);
    assert_eq!(begun(&mut follow, GATHER), [A]);
    let mut later = Names::default();
    later.hear("x", false);
    follow.hear(A, later, 200);
    follow.again(A, 210);
    let mut all = Names::default();
    all.hear("x", false);
    all.hear("y", false);
    assert_eq!(follow.begin(210), [(A, all)], "at once");
}

/// A listing's rest is its own folder's, and a change of the tree is every folder's; each is in
/// proportion to what was spent. After a quiet time there is none.
#[test]
fn a_rest_follows_what_was_spent() {
    let mut follow = following(&[A, B]);
    follow.hear(A, Names::default(), 0);
    assert_eq!(begun(&mut follow, 150), [A]);
    follow.looked(A, 90, None, 240);
    follow.hear(A, Names::default(), 250);
    follow.hear(B, Names::default(), 250);
    assert_eq!(
        begun(&mut follow, 400),
        [B],
        "the other one waits for nothing"
    );
    assert_eq!(follow.due(), Some(240 + 90 * SHARE));
    follow.looked(B, 0, None, 400);
    assert_eq!(begun(&mut follow, 240 + 900), [A]);
    follow.looked(A, 0, None, 1_200);
    // The tree changed in no time, then in 40 ms.
    for (took, rest) in [(0, APART), (40, 40 * SHARE)] {
        let now = 10_000 * (took + 1);
        follow.changed(took, now);
        follow.hear(B, Names::default(), now);
        assert_eq!(follow.due(), Some(now + rest));
        assert_eq!(begun(&mut follow, now + rest - 1), []);
        assert_eq!(begun(&mut follow, now + rest), [B]);
        follow.looked(B, 0, None, now + rest);
    }
    // The first change after a quiet time waits only to be gathered.
    follow.hear(A, Names::default(), 900_000);
    assert_eq!(follow.due(), Some(900_000 + GATHER));
}

/// However many folders are looked at in one go, all of them rest as long as that took: a program
/// that writes in every folder that shows has half of a processor at most.
#[test]
fn looks_in_one_go_are_followed_by_a_rest_of_every_folder() {
    let ids: Vec<NodeId> = (2..202).map(NodeId).collect();
    let mut follow = following(&ids);
    let (mut now, mut worked) = (0, 0);
    while now < 60_000 {
        for id in &ids {
            follow.hear(*id, heard("x"), now);
        }
        now = follow.due().expect("heard of");
        assert!(worked * 2 <= now, "{worked} of {now} ms");
        let begun = begun(&mut follow, now);
        // One millisecond each.
        let took = begun.len() as Millis;
        now += took;
        worked += took;
        for id in begun {
            follow.looked(id, 1, None, now);
        }
        follow.worked(took, now);
    }
    assert!(worked > 20_000, "it goes on: {worked} ms");
    // A folder that was not among them rests no longer, and a change of the tree has its own.
    let mut follow = following(&[A, B]);
    follow.worked(80, 100);
    follow.hear(B, Names::default(), 0);
    assert_eq!(follow.due(), Some(180));
    follow.changed(1, 100);
    assert_eq!(follow.due(), Some(100 + APART));
    follow.worked(600, 100);
    follow.changed(1, 100);
    assert_eq!(follow.due(), Some(700), "the longer one counts");
}

/// The machine slept in the middle of a listing, or of a change of the tree. The folder that was
/// listed rests, and the others go on much sooner: so they do after the listing of a very large
/// folder.
#[test]
fn no_rest_is_longer_than_the_longest() {
    let mut follow = following(&[A, B]);
    let hours = 9 * 3_600_000;
    follow.hear(A, Names::default(), 0);
    assert_eq!(begun(&mut follow, 150), [A]);
    follow.looked(A, hours, None, hours);
    follow.worked(hours, hours);
    follow.look(None, hours);
    assert_eq!(follow.due(), Some(hours + PAUSE));
    assert_eq!(begun(&mut follow, hours + PAUSE), [B]);
    assert_eq!(follow.due(), Some(hours + LONGEST));
    follow.changed(Millis::MAX, hours);
    assert_eq!(follow.due(), Some(hours + LONGEST));
}

/// More folders are ready each time than a go looks at. The ones it passes by come first in the
/// next one, and those passed by twice before those passed by once.
#[test]
fn a_folder_that_was_passed_by_comes_first() {
    let mut follow = following(&[A, B, C]);
    let mut looked = Vec::new();
    for go in 0..6 {
        let now = go * 1_000;
        for id in [A, B, C] {
            follow.hear(id, Names::default(), now);
        }
        let begun = begun(&mut follow, now + GATHER);
        assert_eq!(begun.len(), 3);
        looked.push((begun[0], follow.passed(begun[0])));
        follow.looked(begun[0], 0, None, now + GATHER);
        for id in &begun[1..] {
            follow.again(*id, now + GATHER);
        }
    }
    let expected = [(A, 0), (B, 1), (C, 2), (A, 2), (B, 2), (C, 2)];
    assert_eq!(looked, expected);
}

/// One go is about so many folders at most, and the next one about those that are left.
#[test]
fn a_go_is_about_so_many_folders_at_most() {
    let ids: Vec<NodeId> = (1..).take(2 * MOST + 1).map(NodeId).collect();
    let mut follow = Follow::default();
    follow.show(&shown(&ids), Some(0));
    let mut looked = Vec::new();
    for (passed, size) in [(0, MOST), (1, MOST), (2, 1)] {
        let begun = begun(&mut follow, 0);
        assert_eq!(begun.len(), size);
        for id in begun {
            assert_eq!(follow.passed(id), passed);
            follow.looked(id, 0, None, 0);
            looked.push(id);
        }
    }
    assert_eq!(looked, ids);
    assert!(!follow.is_busy());
}

#[test]
fn a_refusal_that_may_pass_is_told_when_it_is_found_again_later() {
    let mut follow = following(&[A]);
    follow.look(None, 0);
    assert_eq!(begun(&mut follow, 0), [A]);
    assert!(!follow.looked(A, 0, Some(PASSING), 5));
    assert_eq!(
        follow.due(),
        Some(5 + PROVE),
        "looked at once more, unasked"
    );
    // A notice brings that look forward, and it proves nothing yet.
    follow.hear(A, Names::default(), 100);
    assert_eq!(begun(&mut follow, 250), [A]);
    assert!(!follow.looked(A, 0, Some(PASSING), 260));
    assert_eq!(follow.due(), Some(5 + PROVE));
    assert_eq!(begun(&mut follow, 5 + PROVE), [A]);
    assert!(follow.looked(A, 0, Some(PASSING), 5 + PROVE));
    assert_eq!(follow.due(), None, "there is no poll");
    // Found well once, it is to be refused twice again.
    for refusal in [None, Some(PASSING)] {
        follow.look(None, 3_000);
        assert_eq!(begun(&mut follow, 3_000), [A]);
        assert!(!follow.looked(A, 0, refusal, 3_000));
    }
    assert_eq!(follow.due(), Some(3_000 + PROVE));
}

/// The window became active, and the project's folder is watched: with it only a folder that may
/// be readable by now is looked at.
#[test]
fn a_refusal_that_may_have_passed_is_looked_at_with_the_project_s_folder() {
    let mut follow = following(&[A, B, C]);
    for (id, refusal) in [(C, LASTING), (B, PASSING)] {
        follow.look(Some(id), 0);
        assert_eq!(begun(&mut follow, 0), [id]);
        follow.looked(id, 0, Some(refusal), 0);
    }
    assert_eq!(begun(&mut follow, PROVE), [B]);
    assert!(follow.looked(B, 0, Some(PASSING), PROVE));
    follow.look(Some(A), 5_000);
    assert_eq!(begun(&mut follow, 5_000), [A, B]);
    for id in [A, B] {
        follow.looked(id, 0, None, 5_000);
    }
    follow.look(Some(A), 9_000);
    assert_eq!(begun(&mut follow, 9_000), [A], "it can be read");
}

#[test]
fn a_refusal_that_does_not_pass_is_told_at_once() {
    let mut follow = following(&[A]);
    follow.look(None, 0);
    assert_eq!(begun(&mut follow, 0), [A]);
    assert!(follow.looked(A, 7, Some(LASTING), 7));
    assert_eq!(follow.due(), None);
}
