//! Looks at many places of the disk on a few threads ([`super`]).
//!
//! Each look waits for the system far longer than it computes, so four at a time take about half
//! the time of one after another; more do not help, as the looks then wait for each other.
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::Builder;
use std::time::Instant;

use geppio_core::git::{GitError, GitFailure};

use super::R;

/// The threads that look together, the calling one among them.
const THREADS: usize = 4;
/// How many looks are worth one more thread: starting one costs about as much as a few looks.
const SHARE: usize = 32;

/// What ends an operation before its end: its cancellation and its deadline.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stop<'a> {
    pub(super) cancel: &'a AtomicBool,
    pub(super) deadline: Instant,
}

impl Stop<'_> {
    pub(super) fn check(self) -> R<()> {
        if self.cancel.load(Ordering::SeqCst) {
            return Err(GitFailure::stale());
        }
        if Instant::now() > self.deadline {
            return Err(GitError::Timeout.into());
        }
        Ok(())
    }
}

/// What `look` says of each of `items`, in their order, or the first refusal in that order. All
/// the threads ended when it returns.
pub(super) fn each<T, U>(items: &[T], look: impl Fn(&T) -> R<U> + Sync) -> R<Vec<U>>
where
    T: Sync,
    U: Send,
{
    let threads = (items.len() / SHARE).clamp(1, THREADS);
    let all = |share: &[T]| share.iter().map(&look).collect::<R<Vec<U>>>();
    if threads == 1 {
        return all(items);
    }
    let (own, others) = items.split_at(items.len().div_ceil(threads));
    #[cfg(test)]
    let record = crate::host_fs::asked::record();
    std::thread::scope(|scope| {
        let others: Vec<_> = others
            .chunks(own.len())
            .map(|share| {
                let started =
                    Builder::new()
                        .name("git-look".to_owned())
                        .spawn_scoped(scope, || {
                            #[cfg(test)]
                            crate::host_fs::asked::note_in(record.clone());
                            all(share)
                        });
                (share, started)
            })
            .collect();
        let mut said = all(own);
        for (share, started) in others {
            let more = match started {
                Ok(thread) => thread
                    .join()
                    .unwrap_or(Err(GitFailure::new(GitError::Unavailable))),
                // The system gave no thread: this one does its share.
                Err(_) => all(share),
            };
            said = said.and_then(|mut said| {
                said.append(&mut more?);
                Ok(said)
            });
        }
        said
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use super::*;

    /// Many looks are shared, few are not; what they say comes in the order of the items, and
    /// so does the first refusal.
    #[test]
    fn looks_keep_their_order_and_their_first_refusal() {
        let threads = |count: usize| {
            let seen = Mutex::new(HashSet::new());
            let items: Vec<usize> = (0..count).collect();
            let said = each(&items, |item| {
                seen.lock().unwrap().insert(std::thread::current().id());
                Ok(item * 2)
            });
            let doubled: Vec<usize> = items.iter().map(|item| item * 2).collect();
            assert_eq!(said, Ok(doubled), "{count}");
            seen.into_inner().unwrap().len()
        };
        assert_eq!((threads(0), threads(1), threads(63)), (0, 1, 1));
        assert_eq!((threads(64), threads(129), threads(1_001)), (2, 4, 4));
        let items: Vec<usize> = (0..1_000).collect();
        let refused = each(&items, |item| match item {
            300 => Err(GitFailure::limit()),
            299 | 900 => Err(GitFailure::stale()),
            _ => Ok(()),
        });
        assert_eq!(refused, Err(GitFailure::stale()));
        let refused = each(&items, |item| match item {
            300 => Err(GitFailure::limit()),
            900 => Err(GitFailure::stale()),
            _ => Ok(()),
        });
        assert_eq!(refused, Err(GitFailure::limit()));
    }

    /// A look that fails on a thread of its own is a refusal, not an answer that lacks some.
    #[test]
    fn a_thread_that_ends_early_is_refused() {
        let items: Vec<usize> = (0..1_000).collect();
        let said = each(&items, |item| {
            assert!(*item != 900, "a look that fails on purpose");
            Ok(())
        });
        assert_eq!(said, Err(GitError::Unavailable.into()));
    }
}
