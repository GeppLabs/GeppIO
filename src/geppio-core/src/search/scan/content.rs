//! The content search: the matches of a query in the files that the walk reaches, taken by the
//! window in batches ([`Job::batch`]) as the scan's threads push them ([`Push`]).

use std::sync::Arc;

use super::line::Line;
use super::readers::{Blocks, Found, Read, Reader};
use super::{Clock, Counted, Job, Progress, ReadFs, Release, ScanFs, walk};
use crate::search::text::Matcher;
use crate::search::{Filters, Msg, SearchLimits, Status, reason};

/// One match as the window sees it: an opaque id, the relative file and the
/// position. Paths and witnesses stay in the job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub id: u64,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub length: usize,
    pub snippet: String,
    pub highlight_start: usize,
    pub highlight_end: usize,
}

/// A matched file as the job keeps it: its path, frozen chain and witness (shared by its
/// matches; never shown).
pub type FileTarget<W> = Arc<(String, String, W)>;

/// A retained match and the file it came from.
pub struct Hit<W> {
    pub found: SearchMatch,
    pub target: FileTarget<W>,
}

/// How the scan tells the window that matches, new numbers or a final status are waiting: after
/// each batch of [`SearchLimits::batch`] matches, for fewer of them, or for more files read, when
/// [`PUSH_MS`] passed, and once when the scan ends. It is called outside the job's lock on the
/// scan's threads, by the walk and by a reader at the same time too.
pub type Push = Arc<dyn Fn() + Send + Sync>;

/// How long what is less than a batch waits for the window at the least. It goes with the next
/// block that is told or the next folder that the walk comes to, so no timer runs.
pub const PUSH_MS: u64 = 250;

/// The search job's data.
pub struct SearchData<W> {
    pub query: String,
    pub match_case: bool,
    pub filters: Filters,
    matcher: Matcher,
    /// The files read.
    pub files: usize,
    /// The files that were skipped by their reader.
    unread: usize,
    pub hits: Vec<Hit<W>>,
    /// The matches pushed to the window so far (a prefix of `hits`).
    pushed: usize,
    /// The files read at the last push, and the moment of the job when it was.
    pushed_files: usize,
    pushed_at: u64,
    push: Option<Push>,
    next_id: u64,
}

/// A content search job.
pub type SearchJob<W> = Job<SearchData<W>>;

impl<W> Release for SearchData<W> {
    fn release(&mut self) {
        self.hits = Vec::new();
        self.pushed = 0;
    }
}

impl<W> Job<SearchData<W>> {
    /// `start`: a running job for a valid query and filters (`None` otherwise).
    pub fn search(
        id: u64,
        query: &str,
        match_case: bool,
        filters: Filters,
        limits: SearchLimits,
        clock: Box<dyn Clock>,
    ) -> Option<Self> {
        if !filters.valid() {
            return None;
        }
        let matcher = Matcher::new(query, match_case)?;
        Some(Self::new(
            id,
            limits,
            SearchData {
                query: query.to_owned(),
                match_case,
                filters,
                matcher,
                files: 0,
                unread: 0,
                hits: Vec::new(),
                pushed: 0,
                pushed_files: 0,
                pushed_at: 0,
                push: None,
                next_id: 0,
            },
            clock,
        ))
    }

    /// The same job, pushing its batches through `push`.
    pub fn pushing(self, push: Push) -> Self {
        self.lock().1.push = Some(push);
        self
    }

    /// Runs the search to its end: the walk on the calling thread, and beside it a thread for each
    /// of `readers`, the file systems that read; none of them is left when this returns. `root` is
    /// the path and the chain of the project's folder, just validated, or `None` when it could not
    /// be.
    pub fn run<F, R>(&self, fs: &mut F, readers: Vec<R>, root: Option<(&str, &str)>)
    where
        F: ScanFs,
        R: ReadFs<Witness = W> + Send,
        W: Send + Sync,
    {
        let (filters, matcher) = {
            let state = self.lock();
            (state.1.filters.clone(), state.1.matcher.clone())
        };
        let line = Line::new(readers.len(), self.limits.matches);
        let mut walked = std::thread::scope(|scope| {
            let mut threads = Vec::with_capacity(readers.len());
            for fs in readers {
                let (line, matcher) = (&line, matcher.clone());
                let read = move || {
                    let reader = Reader {
                        job: self,
                        line,
                        matcher,
                        fs,
                    };
                    reader.run();
                };
                let thread = std::thread::Builder::new().name("search-reader".to_owned());
                // One that the system does not start is one fewer.
                threads.extend(thread.spawn_scoped(scope, read));
            }
            if threads.is_empty() {
                self.stop(reason::SKIPPED);
            }
            let walked = walk(fs, self, &mut Blocks::new(&line, filters), root);
            for thread in threads {
                // One that failed ended the search, and nothing more is to be said of it here.
                let _ = thread.join();
            }
            walked
        });
        for found in line.rest() {
            self.tell(found);
        }
        walked.over(fs, self, root);
        self.change(|progress, data| {
            progress.visited = walked.counted.visited;
            progress.skipped = walked.counted.skipped + data.unread;
        });
        self.finish(&mut self.lock().0, &walked);
        // Whatever was not pushed yet goes with the final status.
        self.publish(true);
    }

    /// Changes what the window sees, unless the job was let go, which takes nothing back, or has
    /// all the matches that a search gives: then its numbers stay as they were at the last one.
    fn change(&self, change: impl FnOnce(&mut Progress, &mut SearchData<W>)) {
        let mut state = self.lock();
        let (progress, data) = &mut *state;
        if self.current() && data.hits.len() < self.limits.matches {
            change(progress, data);
        }
    }

    /// Takes what a reader made of a block. The blocks come in the order of the walk, so the
    /// matches, their limit and the numbers are the ones of a single reader that keeps up with the
    /// walk, however many there are.
    pub(super) fn tell(&self, found: Found<W>) {
        let Counted { visited, skipped } = found.counted;
        self.change(|progress, data| {
            progress.visited = visited;
            progress.skipped = skipped + data.unread;
        });
        for read in found.files {
            self.change(|progress, data| match &read {
                Read::Skipped => {
                    data.unread += 1;
                    progress.skipped += 1;
                }
                Read::Nothing | Read::Matches(_) => data.files += 1,
            });
            let Read::Matches(file) = read else {
                continue;
            };
            let file = *file;
            for place in file.places {
                let mut last = false;
                self.change(|_, data| {
                    data.next_id += 1;
                    data.hits.push(Hit {
                        found: SearchMatch {
                            id: data.next_id,
                            file: file.relative.clone(),
                            line: place.line,
                            column: place.column,
                            length: place.length,
                            snippet: place.snippet,
                            highlight_start: place.highlight_start,
                            highlight_end: place.highlight_end,
                        },
                        target: file.target.clone(),
                    });
                    last = data.hits.len() == self.limits.matches;
                });
                if last {
                    self.stop(reason::RESULTS);
                }
                self.publish(false);
                if last {
                    return;
                }
            }
        }
        self.publish(false);
    }

    /// `cancel`: a running job becomes canceled and keeps its matches.
    pub fn cancel(&self) {
        let mut state = self.lock();
        self.deadline(&mut state.0);
        self.end(&mut state.0, Status::Canceled, Some(reason::CANCELED));
    }

    /// The progress and up to [`SearchLimits::batch`] of the pushed matches from `offset`,
    /// in the order they were found.
    pub fn batch(&self, offset: usize) -> Page {
        let mut state = self.lock();
        self.deadline(&mut state.0);
        let (progress, data) = &*state;
        let found = data.pushed.min(data.hits.len());
        let from = offset.min(found);
        let items: Vec<SearchMatch> = data.hits[from..found]
            .iter()
            .take(self.limits.batch)
            .map(|hit| hit.found.clone())
            .collect();
        let next = from + items.len();
        Page {
            status: progress.status,
            reason: progress.reason,
            visited: progress.visited,
            files: data.files,
            skipped: progress.skipped,
            found,
            items,
            next,
            more: next < found,
        }
    }

    /// The match `id` and its file's path, chain and witness.
    pub fn target(&self, id: u64) -> Option<(SearchMatch, FileTarget<W>)> {
        let state = self.lock();
        state
            .1
            .hits
            .iter()
            .find(|hit| hit.found.id == id)
            .map(|hit| (hit.found.clone(), hit.target.clone()))
    }

    /// Pushes what was found since the last push: when `all`, when a whole batch waits, or when
    /// there is anything new and the last one was [`PUSH_MS`] ago.
    pub(super) fn publish(&self, all: bool) {
        let push = {
            let mut state = self.lock();
            let data = &mut state.1;
            let waiting = data.hits.len() - data.pushed.min(data.hits.len());
            let now = self.now();
            let new = waiting > 0 || data.files > data.pushed_files;
            let due = new && now.saturating_sub(data.pushed_at) >= PUSH_MS;
            if !all && !due && waiting < self.limits.batch {
                return;
            }
            data.pushed = data.hits.len();
            data.pushed_files = data.files;
            data.pushed_at = now;
            data.push.clone()
        };
        if let Some(push) = push {
            push();
        }
    }
}

/// The progress of a search and one batch of its matches: `found` counts the
/// matches pushed so far, `items` start at the offset asked for and `next` follows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub status: Status,
    pub reason: Option<Msg>,
    pub visited: usize,
    pub files: usize,
    pub skipped: usize,
    pub found: usize,
    pub items: Vec<SearchMatch>,
    pub next: usize,
    pub more: bool,
}
