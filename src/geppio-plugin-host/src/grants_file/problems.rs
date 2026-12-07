//! [`Problems`]: what went wrong with the grants file, as typed values for the application to
//! show (with its own texts): a file that could not be read, so no grant counts and the file
//! is never written over, and each save that did not reach the disk, from the caller's thread
//! or the writer's. Identical problems are merged with a count ([`Reported`]). The queue keeps
//! at most [`KEPT`] problems, dropping the oldest, except the first "unreadable" one, which is
//! kept apart and never dropped until it is taken.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::error::HostError;

/// The most problems kept unread; an older one is dropped for a newer one.
pub const KEPT: usize = 64;

/// A problem with the grants file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileProblem {
    /// The file could not be read: it is kept as it is, no grant in it counts, and nothing is
    /// written over it while the host runs.
    Unreadable(HostError),
    /// A save did not reach the disk: the change is in effect for this run only.
    NotSaved(HostError),
}

/// A problem as the application reads it: what happened, and how many times in a row of
/// identical ones since it was last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reported {
    /// The problem.
    pub problem: FileProblem,
    /// How many times it happened, at least once.
    pub times: u64,
}

#[derive(Debug, Default)]
struct Queue {
    /// The first "unreadable" problem not taken yet.
    unreadable: Option<Reported>,
    others: VecDeque<Reported>,
}

/// The receiving side of the grants file's problems; clones share one queue.
#[derive(Clone, Debug, Default)]
pub struct Problems {
    queue: Arc<Mutex<Queue>>,
}

impl Problems {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes every problem not read yet: the first "unreadable" one first, then the others,
    /// the oldest first, identical ones merged with their count.
    pub fn take(&self) -> Vec<Reported> {
        let mut queue = self.queue();
        let first = queue.unreadable.take();
        first.into_iter().chain(queue.others.drain(..)).collect()
    }

    /// Adds a problem: counted with an identical one not read yet, else kept, dropping the
    /// oldest beyond [`KEPT`]; the first "unreadable" one is kept apart.
    pub(crate) fn push(&self, problem: FileProblem) {
        let mut queue = self.queue();
        let Queue { unreadable, others } = &mut *queue;
        let same = unreadable
            .iter_mut()
            .chain(others.iter_mut())
            .find(|reported| reported.problem == problem);
        if let Some(reported) = same {
            reported.times = reported.times.saturating_add(1);
            return;
        }
        let reported = Reported { problem, times: 1 };
        if matches!(reported.problem, FileProblem::Unreadable(_)) && unreadable.is_none() {
            *unreadable = Some(reported);
            return;
        }
        if others.len() >= KEPT {
            others.pop_front();
        }
        others.push_back(reported);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn once(problem: FileProblem) -> Reported {
        Reported { problem, times: 1 }
    }

    #[test]
    fn the_first_unreadable_problem_outlives_any_number_of_others() {
        let problems = Problems::default();
        let unreadable = FileProblem::Unreadable(HostError::Unknown);
        problems.push(unreadable.clone());
        {
            let mut queue = problems.queue();
            for n in 1..=KEPT {
                queue.others.push_back(Reported {
                    problem: FileProblem::NotSaved(HostError::Expired),
                    times: u64::try_from(n).unwrap(),
                });
            }
        }
        problems.push(FileProblem::NotSaved(HostError::Waiting));
        let later = FileProblem::Unreadable(HostError::Waiting);
        problems.push(later.clone());
        let taken = problems.take();
        assert_eq!(taken.first(), Some(&once(unreadable)));
        assert_eq!(
            taken.len(),
            1 + KEPT,
            "the others are bounded, the oldest dropped"
        );
        assert_eq!(
            taken.last(),
            Some(&once(later)),
            "a later one is an ordinary problem"
        );
        assert!(problems.take().is_empty());
    }

    #[test]
    fn identical_problems_are_merged_with_a_count() {
        let problems = Problems::default();
        let io = FileProblem::NotSaved(HostError::Disk(geppio_fs::FsError::Io));
        let refused = FileProblem::NotSaved(HostError::Disk(geppio_fs::FsError::Refused));
        for _ in 0..5 {
            problems.push(io.clone());
        }
        problems.push(refused.clone());
        problems.push(io.clone());
        assert_eq!(
            problems.take(),
            vec![
                Reported {
                    problem: io.clone(),
                    times: 6
                },
                once(refused)
            ]
        );
        problems.push(io.clone());
        assert_eq!(problems.take(), vec![once(io)], "counted again once read");
    }
}
