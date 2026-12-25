//! The content search: the matches of a query in the files that the walk reaches, taken by the
//! window in batches ([`Job::batch`]) as the scanning thread pushes them ([`Push`]).

use std::sync::Arc;

use super::{Clock, Halt, Job, Listed, ReadControl, Release, ScanFs, Visit, walk};
use crate::host::Expect;
use crate::search::text::{Matcher, Occurrences};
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

/// How the scanning thread tells the window that matches or a final status are waiting: it is
/// called on that thread after each batch of [`SearchLimits::batch`] matches and once when the
/// scan ends, outside the job's lock.
pub type Push = Arc<dyn Fn() + Send + Sync>;

/// The search job's data.
pub struct SearchData<W> {
    pub query: String,
    pub match_case: bool,
    pub filters: Filters,
    matcher: Matcher,
    pub files: usize,
    pub bytes: u64,
    pub hits: Vec<Hit<W>>,
    /// The matches pushed to the window so far (a prefix of `hits`).
    pushed: usize,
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
    /// `start`: a running job for a valid query and filters (`None` otherwise). `push`, if
    /// any, is how the scanning thread reaches the window.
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
                bytes: 0,
                hits: Vec::new(),
                pushed: 0,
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

    /// Runs the search to its end, on the calling thread: `root` is the path and the chain of
    /// the project's folder, just validated, or `None` when it could not be.
    pub fn run<F: ScanFs<Witness = W>>(&self, fs: &mut F, root: Option<(&str, &str)>) {
        let visit = {
            let state = self.lock();
            Reader {
                job: self,
                filters: state.1.filters.clone(),
                matcher: state.1.matcher.clone(),
            }
        };
        walk(fs, self, visit, root);
        // Whatever was not pushed yet goes with the final status.
        self.publish(true);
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
            bytes: data.bytes,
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

    /// Pushes the matches found since the last push when `all` or when a whole batch waits.
    fn publish(&self, all: bool) {
        let push = {
            let mut state = self.lock();
            let data = &mut state.1;
            let waiting = data.hits.len() - data.pushed.min(data.hits.len());
            if !all && waiting < self.limits.batch {
                return;
            }
            data.pushed = data.hits.len();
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
    pub bytes: u64,
    pub found: usize,
    pub items: Vec<SearchMatch>,
    pub next: usize,
    pub more: bool,
}

/// The search's read control: the file and scan budgets, charged as bytes arrive.
struct SearchControl<'a, W> {
    job: &'a SearchJob<W>,
}

impl<W> ReadControl for SearchControl<'_, W> {
    fn check(&mut self, size: u64) -> Result<(), Halt> {
        self.job.running()?;
        if size > self.job.limits.file_bytes {
            return Err(Halt::Skip);
        }
        let used = self.job.lock().1.bytes;
        if size > self.job.limits.source_bytes.saturating_sub(used) {
            return Err(self.job.stop(reason::READ_BUDGET));
        }
        Ok(())
    }
    fn consume(&mut self, bytes: u64) -> Result<(), Halt> {
        self.job.lock().1.bytes += bytes;
        self.job.running()
    }
}

/// The search on its thread: it reads the files that the filters let through. Its matches go
/// into the job as they are found.
struct Reader<'a, W> {
    job: &'a SearchJob<W>,
    filters: Filters,
    matcher: Matcher,
}

impl<F: ScanFs> Visit<F> for Reader<'_, F::Witness> {
    type Data = SearchData<F::Witness>;

    fn file(&mut self, fs: &mut F, file: &Listed<'_>) -> Result<(), Halt> {
        let job = self.job;
        let relative = file.relative();
        if !self.filters.includes(&relative) {
            return Ok(());
        }
        let (path, chain) = (file.path(), file.chain());
        let (text, witness) = fs.read(&path, &chain, &mut SearchControl { job })?;
        job.running()?;
        if fs.inspect(&path, Expect::File)? != chain {
            return Err(Halt::Skip);
        }
        job.running()?;
        job.lock().1.files += 1;
        let target = Arc::new((path, chain, witness));
        for position in Occurrences::with(&text, &self.matcher, job.limits.snippet) {
            job.running()?;
            let full = {
                let mut state = job.lock();
                let data = &mut state.1;
                if data.hits.len() >= job.limits.matches {
                    true
                } else {
                    data.next_id += 1;
                    let found = SearchMatch {
                        id: data.next_id,
                        file: relative.clone(),
                        line: position.line,
                        column: position.column,
                        length: position.length,
                        snippet: position.snippet,
                        highlight_start: position.highlight_start,
                        highlight_end: position.highlight_end,
                    };
                    data.hits.push(Hit {
                        found,
                        target: target.clone(),
                    });
                    data.hits.len() == job.limits.matches
                }
            };
            if full {
                return Err(job.stop(reason::RESULTS));
            }
            job.publish(false);
        }
        Ok(())
    }
}
