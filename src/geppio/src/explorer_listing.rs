//! A listing's progress and Stop, shared by an Explorer operation and the window: the
//! operation's stop flag and the window's progress slot ([`Listing`], [`Progress`]), and the
//! grant's host calls that obey the one and write the other ([`PagedFs`]).
//!
//! The model lists a folder in pages ([`PAGE`] entries) and tells the host after each one.
//! Here the host stops the listing once its operation was stopped (a person's Stop, the
//! window's close, a superseding operation): at the next entry it inspects, or at the next
//! page. Once a folder's listing has run for [`SHOWN_AFTER`] and admitted [`PROGRESS`]
//! entries, it reports how many it has, at that page and then at each further multiple of
//! [`PROGRESS`], with the operation's ticket and the folder, never a path, and once more when
//! it ends. A quicker or smaller listing reports nothing. The time is only read when a page
//! would report, so nothing waits for it. The window applies only the reports of the
//! operation in flight ([`crate::explorer_progress`]).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use geppio_core::explorer::limits::PAGE;
use geppio_core::explorer::listing::Stat;
use geppio_core::explorer::{
    Changed, DirectoryStore, ExplorerError, ExplorerFs, FileId, Flow, Listed, NodeId,
};
use geppio_fs::ListedName;

use crate::host_fs::HostFs;
use crate::signal::Signal;

/// Entries listed between two progress reports of one folder's listing.
pub const PROGRESS: usize = 4096;

/// How long the listing of one folder runs before it reports: the progress of a quicker one
/// would come and go before it can be read.
pub const SHOWN_AFTER: Duration = Duration::from_millis(200);

/// What tells an operation's listings the time.
type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// One progress report: the operation's ticket, the folder being listed, the entries
/// admitted so far, and whether that listing ended (listed, refused or stopped).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub ticket: u64,
    pub folder: NodeId,
    pub count: usize,
    pub ended: bool,
}

/// The window's progress slot: the last report, which the window takes, and the wake-up of
/// the window's task that takes it.
#[derive(Default)]
pub struct Progress {
    last: Mutex<Option<Report>>,
    signal: Arc<Signal>,
}

impl Progress {
    /// Puts `report` in the slot in place of one not taken yet, and wakes the window's task.
    pub fn report(&self, report: Report) {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
        self.signal.notify();
    }

    /// The last report, once.
    pub fn take(&self) -> Option<Report> {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// The wake-up a report sets.
    pub fn signal(&self) -> Arc<Signal> {
        self.signal.clone()
    }
}

/// One operation's listings: its ticket, its stop flag, whether one of its listings ended
/// stopped, the folders that were refused, where it reports, its clock and its sizes. Clones
/// share the flags.
#[derive(Clone)]
pub struct Listing {
    ticket: u64,
    stop: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    refused: Arc<Mutex<Vec<NodeId>>>,
    progress: Arc<Progress>,
    clock: Clock,
    page: usize,
    every: usize,
    /// Tests: the listing of this folder is stopped once it admitted this many entries, as if
    /// Stop came between two pages.
    #[cfg(test)]
    stop_at: Option<(NodeId, usize)>,
    /// Tests: how many folders the operation opened to list them.
    #[cfg(test)]
    opened: Arc<std::sync::atomic::AtomicUsize>,
    /// Tests: what another program does as the operation opened that many.
    #[cfg(test)]
    meanwhile: Option<(usize, Arc<dyn Fn() + Send + Sync>)>,
}

impl Listing {
    /// The listings of the operation `ticket`, reporting to `progress`, in pages of
    /// [`PAGE`] and reports every [`PROGRESS`] entries.
    pub fn new(ticket: u64, progress: Arc<Progress>) -> Self {
        Self {
            ticket,
            stop: Arc::default(),
            stopped: Arc::default(),
            refused: Arc::default(),
            progress,
            clock: Arc::new(Instant::now),
            page: PAGE,
            every: PROGRESS,
            #[cfg(test)]
            stop_at: None,
            #[cfg(test)]
            opened: Arc::default(),
            #[cfg(test)]
            meanwhile: None,
        }
    }

    /// Listings that no operation asked for: nobody hears how far they are.
    pub fn quiet() -> Self {
        Self::new(0, Arc::default())
    }

    /// The time, by the clock of these listings.
    pub fn now(&self) -> Instant {
        (self.clock)()
    }

    /// The operation's ticket.
    pub fn ticket(&self) -> u64 {
        self.ticket
    }

    /// Stops the operation's listings: the one in flight ends at its next entry or page, and
    /// none starts after it.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Whether the operation was stopped.
    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Whether one of the operation's listings ended stopped.
    pub fn ended_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// The folders whose listing this operation asked for and was refused (a stop is none), in
    /// the order of their listings.
    pub fn refused(&self) -> Vec<NodeId> {
        let refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        refused.clone()
    }

    /// `Ok` while the operation was not stopped; once it was, the listing that asks ends
    /// stopped, which the operation then says ([`Self::ended_stopped`]).
    fn go_on(&self) -> Result<(), ExplorerError> {
        if self.is_stopping() {
            self.stopped.store(true, Ordering::SeqCst);
            return Err(ExplorerError::Canceled);
        }
        Ok(())
    }

    /// The host's calls with this operation's stop, for listings that report as `folder`'s
    /// (none: they report nothing, as the folders a remembered file is looked up through).
    pub fn fs(&self, folder: Option<NodeId>) -> PagedFs<'_> {
        PagedFs {
            listing: self,
            folder,
            started: (self.clock)(),
            reported: 0,
        }
    }

    /// The listing of `folder` through the grant, in this operation's pages: refused as
    /// stopped without reading anything once the operation was stopped. A listing that
    /// reported its progress reports its end.
    pub fn list(
        &self,
        store: &mut DirectoryStore,
        root: NodeId,
        folder: NodeId,
    ) -> Result<Arc<Listed>, ExplorerError> {
        let (listed, reported) = if self.is_stopping() {
            (Err(ExplorerError::Canceled), 0)
        } else {
            let mut fs = self.fs(Some(folder));
            let listed = store.list_in_pages(root, folder, self.page, &mut fs);
            (listed, fs.reported)
        };
        match &listed {
            Err(ExplorerError::Canceled) => self.stopped.store(true, Ordering::SeqCst),
            Err(_) => {
                let mut refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
                refused.push(folder);
            }
            Ok(_) => {}
        }
        if reported > 0 {
            let count = listed.as_ref().map_or(reported, |nodes| nodes.len());
            self.send(folder, count, true);
        }
        listed
    }

    /// Writes a report of this operation's listing of `folder`, as that listing does.
    pub fn report(&self, folder: NodeId, count: usize) {
        self.send(folder, count, false);
    }

    fn send(&self, folder: NodeId, count: usize, ended: bool) {
        self.progress.report(Report {
            ticket: self.ticket,
            folder,
            count,
            ended,
        });
    }
}

/// The host's calls for one operation's listings ([`HostFs`]): an entry is not inspected,
/// and a page not taken, once the operation was stopped; a listing of a folder reports its
/// progress.
pub struct PagedFs<'a> {
    listing: &'a Listing,
    folder: Option<NodeId>,
    /// When this listing started: each folder of an operation has its own time.
    started: Instant,
    /// The entries the last report of this listing counted.
    reported: usize,
}

impl ExplorerFs for PagedFs<'_> {
    type Dir = <HostFs as ExplorerFs>::Dir;

    /// Refused as stopped once the operation was stopped, so a stop is heard within one entry.
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        self.listing.go_on()?;
        HostFs.lstat(path)
    }
    /// Refused as stopped, never as an entry gone, once the operation was stopped: the listing
    /// skips only an entry that is gone, so a stop always ends it.
    fn lstat_entry(
        &mut self,
        dir: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        self.listing.go_on()?;
        HostFs.lstat_entry(dir, path)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        HostFs.realpath(path)
    }
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        #[cfg(test)]
        self.listing.opens();
        HostFs.open_dir(path, expected)
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        HostFs.next_entry(dir)
    }
    fn changed(&mut self, folder: &str) -> Option<Changed> {
        HostFs.changed(folder)
    }

    /// Stops once the operation was stopped; otherwise reports when the entries admitted
    /// passed another multiple of the report interval since the last report and the listing
    /// has run for [`SHOWN_AFTER`]. A page that comes too early leaves its report to the next.
    fn page(&mut self, listed: usize) -> Flow {
        #[cfg(test)]
        if let (Some((folder, at)), Some(this)) = (self.listing.stop_at, self.folder)
            && folder == this
            && listed >= at
        {
            self.listing.stop();
        }
        if self.listing.go_on().is_err() {
            return Flow::Stop;
        }
        let every = self.listing.every;
        if let Some(folder) = self.folder
            && listed / every > self.reported / every
            && (self.listing.clock)().saturating_duration_since(self.started) >= SHOWN_AFTER
        {
            self.reported = listed;
            self.listing.report(folder, listed);
        }
        Flow::Continue
    }
}

#[cfg(test)]
impl Listing {
    /// Pages of `page` entries and a report every `every` entries.
    pub fn sized(mut self, page: usize, every: usize) -> Self {
        (self.page, self.every) = (page, every.max(1));
        self
    }

    /// A clock that stands still between two readings and is `step` later at each one: a
    /// listing reads it as it starts and at each page that would report.
    pub fn stepping(mut self, step: Duration) -> Self {
        let (start, read) = (Instant::now(), std::sync::atomic::AtomicU32::new(0));
        self.clock = Arc::new(move || start + step * read.fetch_add(1, Ordering::SeqCst));
        self
    }

    /// Stops the listing of `folder` once it admitted `count` entries.
    pub fn stopping_at(mut self, folder: NodeId, count: usize) -> Self {
        self.stop_at = Some((folder, count));
        self
    }

    /// How many folders the operation opened to list them.
    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    /// Calls `meanwhile` as the operation opens its folder number `count` to list it.
    pub fn when_opened(
        mut self,
        count: usize,
        meanwhile: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        self.meanwhile = Some((count, Arc::new(meanwhile)));
        self
    }

    fn opens(&self) {
        let opened = self.opened.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some((_, meanwhile)) =
            (self.meanwhile.as_ref()).filter(|(count, _)| *count == opened)
        {
            meanwhile();
        }
    }

    /// The listing of `folder` ended, as that listing reports it.
    pub fn report_end(&self, folder: NodeId, count: usize) {
        self.send(folder, count, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_pages_and_reports_at_the_set_sizes() {
        assert_eq!((PAGE, PROGRESS), (512, 4096));
        assert_eq!(PROGRESS % PAGE, 0, "a report falls on a page");
        let listing = Listing::new(7, Arc::default());
        assert_eq!((listing.page, listing.every), (PAGE, PROGRESS));
        assert_eq!(SHOWN_AFTER, Duration::from_millis(200));
        let before = Instant::now();
        let told = (listing.clock)();
        assert!(before <= told && told <= Instant::now(), "the clock runs");
    }

    /// The counts that `fs` reports as its listing passes `pages`.
    fn reports(fs: &mut PagedFs<'_>, pages: &[usize]) -> Vec<usize> {
        let taken = |&page: &usize| {
            assert_eq!(fs.page(page), Flow::Continue);
            fs.listing.progress.take().map(|report| report.count)
        };
        pages.iter().filter_map(taken).collect()
    }

    /// A listing reports nothing before it has run for 200 ms, however many entries it has;
    /// then it reports at its next page, and after that at each further multiple of 4,096.
    /// Too few entries report at no time. The time counts from the listing's start.
    #[test]
    fn a_listing_reports_once_it_has_run_for_a_while() {
        let timed = |ms| Listing::new(1, Arc::default()).stepping(Duration::from_millis(ms));
        let folder = Some(NodeId(9));
        let pages: Vec<usize> = (1..=24).map(|page| page * PAGE).collect();
        // The clock is read at the start and at each page that would report.
        let first = |ms| reports(&mut timed(ms).fs(folder), &pages);
        assert_eq!(first(200), [4096, 8192, 12288], "200 ms at 4,096 entries");
        assert_eq!(first(199), [4608, 8192, 12288], "199 ms there");
        assert_eq!(first(50), [5632, 8192, 12288]);
        assert!(first(11).is_empty(), "187 ms at the last page");
        assert!(reports(&mut timed(9000).fs(folder), &pages[..7]).is_empty());
        // What passes before the first page counts: 100 ms, then 100 more to 4,096 entries.
        let slow = timed(100);
        let mut fs = slow.fs(folder);
        (slow.clock)();
        assert_eq!(reports(&mut fs, &[PROGRESS]), [PROGRESS]);
    }

    /// Each folder of an operation has its own time: quick listings one after the other report
    /// nothing, however long the operation takes.
    #[test]
    fn quick_listings_of_one_operation_report_nothing() {
        let refresh = Listing::new(1, Arc::default()).stepping(Duration::from_millis(150));
        for folder in 1..=5 {
            let mut fs = refresh.fs(Some(NodeId(folder)));
            assert!(reports(&mut fs, &[PROGRESS]).is_empty(), "folder {folder}");
        }
    }

    #[test]
    fn a_stopped_operation_inspects_no_entry_and_takes_no_page() {
        let progress = Arc::new(Progress::default());
        let long = Duration::from_secs(1);
        let listing = Listing::new(3, progress.clone()).stepping(long);
        let mut fs = listing.fs(Some(NodeId(9)));
        assert_eq!(fs.page(PROGRESS), Flow::Continue);
        let report = Report {
            ticket: 3,
            folder: NodeId(9),
            count: PROGRESS,
            ended: false,
        };
        assert_eq!(progress.take(), Some(report));
        assert_eq!(fs.page(PROGRESS + PAGE), Flow::Continue);
        assert_eq!(progress.take(), None, "no report before the next interval");
        listing.stop();
        assert_eq!(fs.lstat(r"C:\"), Err(ExplorerError::Canceled));
        assert_eq!(fs.page(2 * PROGRESS), Flow::Stop);
        assert_eq!(progress.take(), None);
        // Without a folder, nothing reports.
        let quiet = Listing::new(4, progress.clone()).stepping(long);
        assert_eq!(quiet.fs(None).page(PROGRESS), Flow::Continue);
        assert_eq!(progress.take(), None);
    }
}
