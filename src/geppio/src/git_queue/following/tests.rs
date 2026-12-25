//! When a status follows by itself, by the times alone: what the window makes of them is in
//! `testkit::tests_git_follow`.
use super::*;

/// One that took `took` ended at the time given back, and said something.
fn rested(following: &mut Following, now: Millis, took: Millis) -> Millis {
    following.began(now);
    following.ended(now + took, true);
    now + took
}

#[test]
fn it_follows_a_second_after_the_first_change() {
    let mut following = Following::default();
    following.hear(5);
    assert_eq!(
        following.due(),
        None,
        "the project's first status is on its way"
    );
    // That one tells what was heard before it.
    let now = rested(&mut following, 10, 0);
    assert_eq!(following.due(), None);
    // More changes put it off by nothing.
    following.hear(now + 100);
    following.hear(now + 900);
    assert_eq!(following.due(), Some(now + 100 + SOON));
}

#[test]
fn it_rests_ten_times_as_long_as_the_last_one_took() {
    let mut following = Following::default();
    // What is heard while one runs waits for the same rest, and is told once.
    following.began(0);
    following.hear(300);
    following.ended(400, true);
    assert_eq!(following.due(), Some(400 + 4_000));
    following.began(4_400);
    assert_eq!(following.due(), None, "the one that runs tells it");
    following.ended(4_500, true);
    assert_eq!(following.due(), None, "once");
    // One that was asked for counts too, and a quick one leaves the second after a change.
    let now = rested(&mut following, 4_600, 20);
    following.hear(now);
    assert_eq!(following.due(), Some(now + SOON));
    // The end of another question than one about the whole project is no end of one.
    following.ended(9_000, true);
    assert_eq!(following.due(), Some(now + SOON));
}

/// The clock goes on while the computer sleeps, and no status takes longer than Git may.
#[test]
fn a_status_that_slept_rests_no_longer_than_the_longest_one() {
    let mut following = Following::default();
    let now = rested(&mut following, 0, 8 * 60 * 60 * 1_000);
    following.hear(now);
    assert_eq!(following.due(), Some(now + 150_000));
}

/// One after another that ends without an answer rests longer and longer, whatever is heard: a
/// program that goes on writing, or a project that is always refused, has Git asked twice a minute.
/// An answer, what the person asks for, and a question that ends one count for none.
#[test]
fn those_in_vain_rest_longer_and_longer() {
    let (follows, stale) = (Some(Asking::Following), Some(GitError::Stale));
    let mut following = Following::default();
    let mut now = rested(&mut following, 0, 0);
    let answered: fn(&mut Following) = |following| {
        following.passes(Some(Asking::Following), None);
    };
    let asked: fn(&mut Following) = |following| {
        following.passes(Some(Asking::Project), Some(GitError::Stale));
    };
    let stopped: fn(&mut Following) = |following| {
        following.stopped();
        following.passes(Some(Asking::Following), Some(GitError::Stale));
    };
    // Each round begins where the end of the one before it left the count.
    for ends in [answered, asked, stopped, answered] {
        for rest in [1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000] {
            following.hear(now);
            now = following.due().expect("one follows");
            following.began(now);
            let said = !following.passes(follows, stale);
            following.ended(now, said);
            following.hear(now);
            assert_eq!(following.due(), Some(now + rest));
        }
        now = following.due().expect("one follows");
        following.began(now);
        ends(&mut following);
        following.ended(now, true);
    }
}

/// A status that was stopped said nothing: what it was for is still to be told, however often.
#[test]
fn what_a_stopped_one_was_for_waits_for_the_next() {
    let mut following = Following::default();
    let mut now = rested(&mut following, 0, 0);
    following.hear(now);
    for _ in 0..=AGAIN {
        now += SOON;
        following.began(now);
        following.stopped();
        // The stop comes a while before the end, and may come twice.
        following.stopped();
        now += 200;
        following.ended(now, false);
        assert_eq!(following.due(), Some(now + 2_000), "after its rest");
        now += 2_000;
    }
    // One that was for nothing leaves nothing.
    rested(&mut following, now, 0);
    following.began(now);
    following.stopped();
    following.ended(now, false);
    assert_eq!(following.due(), None);
}

/// Files that change under a status, and what cannot be read, may be another a second later. Not
/// without an end: then only something heard has it follow again.
#[test]
fn one_that_failed_without_a_word_follows_again_a_few_times() {
    let mut following = Following::default();
    let mut now = rested(&mut following, 0, 0);
    for _ in 0..2 {
        following.hear(now);
        for _ in 0..AGAIN {
            now = following.due().expect("it follows");
            following.began(now);
            following.ended(now + 1, false);
            now += 1;
            assert_eq!(following.due(), Some(now + SOON));
        }
        now += SOON;
        following.began(now);
        following.ended(now, false);
        assert_eq!(following.due(), None, "it gave up");
    }
    // One that was for nothing heard is over with its failure.
    following.began(now);
    following.ended(now, false);
    assert_eq!(following.due(), None);
}

/// What a status that followed by itself failed with, and whether that passes without a word.
#[test]
fn what_cannot_be_read_is_said_the_second_time() {
    let mut following = Following::default();
    let follows = Some(Asking::Following);
    let mut passes = |asking, failure| following.passes(asking, failure);
    // Files that changed meanwhile say nothing, however often.
    for _ in 0..3 {
        assert!(passes(follows, Some(GitError::Stale)));
    }
    for unread in [GitError::Unavailable, GitError::Timeout] {
        assert!(passes(follows, Some(unread)), "the first time");
        assert!(passes(follows, Some(GitError::Stale)));
        assert!(!passes(follows, Some(unread)), "the second one is said");
        // An answer about one file tells nothing of the others; one about all of them does.
        assert!(!passes(Some(Asking::Files), None));
        assert!(!passes(follows, Some(unread)));
        assert!(!passes(Some(Asking::Project), None));
        assert!(passes(follows, Some(unread)), "it is new again");
        assert!(!passes(follows, None), "an answer is no failure");
    }
    // What the person asked for is always said, and what no time mends too.
    assert!(!passes(Some(Asking::Project), Some(GitError::Stale)));
    assert!(!passes(follows, Some(GitError::Limit)));
    assert!(!passes(None, Some(GitError::Stale)));
}
