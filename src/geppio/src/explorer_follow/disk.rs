//! Looks at folders of the Explorer's tree, away from the interface's thread.

use std::cmp::Reverse;

use geppio_core::explorer::follow::{Millis, TURN};
use geppio_core::explorer::{Found, Look, Names, NodeId};

use crate::explorer_listing::Listing;

/// A folder to look at.
pub(super) struct Ask {
    pub(super) look: Look,
    /// What was heard of its entries.
    pub(super) names: Names,
    /// How many jobs passed it by.
    pub(super) passed: u32,
}

/// What a job found, each with the time it took, and the folders it left for another one.
#[derive(Default)]
pub(super) struct Answers {
    pub(super) found: Vec<(Found, Millis)>,
    pub(super) left: Vec<NodeId>,
}

impl Answers {
    /// How long the job looked in all.
    pub(super) fn took(&self) -> Millis {
        self.found.iter().map(|(_, took)| took).sum()
    }
}

/// Looks at folders, each for what was heard of it: first the ones that jobs passed by most often,
/// so that none waits for ever, and of those the small ones, which shows the most soonest. What
/// was found shows soon: after it no folder of more than `large` entries is begun, and once the
/// job has run for [`TURN`] none is. Once `listing` was stopped it begins none.
pub(super) fn answer(mut asks: Vec<Ask>, large: usize, listing: &Listing) -> Answers {
    asks.sort_by_key(|ask| (Reverse(ask.passed), ask.look.entries()));
    let mut answers = Answers::default();
    let mut fs = listing.fs(None);
    let start = listing.now();
    let ran = || listing.now().saturating_duration_since(start).as_millis() as Millis;
    let mut last = 0;
    for Ask { look, names, .. } in asks {
        let is_long = last >= TURN || look.entries() > large;
        if listing.is_stopping() || (is_long && !answers.found.is_empty()) {
            answers.left.push(look.folder());
            continue;
        }
        let found = look.answer(&names, &mut fs);
        let now = ran();
        answers.found.push((found, now - last));
        last = now;
    }
    answers
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use geppio_core::explorer::DirectoryStore;
    use geppio_core::explorer::follow::LARGE;

    use super::*;
    use crate::host_fs::HostFs;
    use crate::testkit::Profile;

    /// A job about a folder of one file, one of two, one of three…, each passed by as often as
    /// `passed` says, whose looks take `each`: the folders it looked at, in that order, and the
    /// ones it left, by how many files they have.
    fn job(passed: &[u32], large: usize, each: Millis) -> (Vec<usize>, Vec<usize>) {
        let project = Profile::create();
        for files in 1..=passed.len() {
            let folder = project.0.join(files.to_string());
            std::fs::create_dir(&folder).expect("a folder of the test");
            for file in 0..files {
                std::fs::write(folder.join(file.to_string()), "").expect("a file in it");
            }
        }
        let path = project.0.to_str().expect("a Unicode folder");
        let mut store = DirectoryStore::new();
        let root = store.select(path, &mut HostFs);
        let root = root.expect("the folder of the test").id;
        let folders = store.list(root, root, &mut HostFs).expect("its folders");
        let folders: Vec<NodeId> = folders.iter().map(|node| node.id).collect();
        for folder in &folders {
            store.list(root, *folder, &mut HostFs).expect("its files");
        }
        let ask = |(folder, passed): (&NodeId, &u32)| Ask {
            look: store.look(root, *folder).expect("a folder of the grant"),
            names: Names::default(),
            passed: *passed,
        };
        let asks = folders.iter().zip(passed).map(ask).collect();
        let listing = Listing::quiet().stepping(Duration::from_millis(each));
        let Answers { found, left } = answer(asks, large, &listing);
        let files = |id| {
            folders
                .iter()
                .position(|one| *one == id)
                .expect("one of them")
                + 1
        };
        let found = found.iter().map(|(found, _)| files(found.folder()));
        (found.collect(), left.into_iter().map(files).collect())
    }

    #[test]
    fn a_job_begins_with_what_was_passed_by_then_with_the_small_ones() {
        assert_eq!(job(&[0, 0, 0], LARGE, 0), (vec![1, 2, 3], vec![]));
        assert_eq!(job(&[0, 1, 2], LARGE, 0), (vec![3, 2, 1], vec![]));
        assert_eq!(job(&[0, 1, 1], LARGE, TURN), (vec![2], vec![3, 1]));
    }

    /// A large folder is looked at when there is nothing found yet that would wait for it.
    #[test]
    fn what_was_found_waits_for_no_large_folder() {
        assert_eq!(job(&[0, 0, 0], 1, 0), (vec![1], vec![2, 3]));
        assert_eq!(job(&[0, 0, 1], 2, 0), (vec![3, 1, 2], vec![]));
    }

    /// Nobody waits for the answers any more: no folder is opened, and each is left.
    #[test]
    fn a_job_that_was_stopped_begins_no_look() {
        let project = Profile::create();
        let path = project.0.to_str().expect("a Unicode folder");
        let mut store = DirectoryStore::new();
        let root = store.select(path, &mut HostFs);
        let root = root.expect("the folder of the test").id;
        let asks = || {
            let look = store.look(root, root).expect("a folder of the grant");
            let (names, passed) = (Names::default(), 0);
            vec![Ask {
                look,
                names,
                passed,
            }]
        };
        let listing = Listing::quiet();
        let answers = answer(asks(), LARGE, &listing);
        assert_eq!((answers.found.len(), answers.left.len()), (1, 0));
        assert_eq!(listing.opened(), 1);
        listing.stop();
        let answers = answer(asks(), LARGE, &listing);
        assert_eq!((answers.found.len(), answers.left), (0, vec![root]));
        assert_eq!(listing.opened(), 1);
    }
}
