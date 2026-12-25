//! Quick Open's list of the files that the walk reaches, and what the window asks of it: the
//! best names for a query ([`Job::quick_page`]) and the file behind one ([`Job::quick_target`]).

use super::{Clock, Folder, Halt, Job, Listed, Release, ScanFs, Visit, walk};
use crate::search::inventory::{Block, Inventory};
use crate::search::quick_open::rank;
use crate::search::{SearchLimits, Status};

/// One inventoried file: an opaque id, the relative name and its identity chain (never
/// shown).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickTarget {
    pub id: u64,
    pub file: String,
    pub chain: String,
}

/// The inventory's data.
pub struct QuickData {
    pub(in crate::search) list: Inventory,
    /// The identity chain of the project's folder, which ends every file's.
    root: String,
}

/// A Quick Open inventory job.
pub type QuickJob = Job<QuickData>;

impl Release for QuickData {
    fn release(&mut self) {
        self.list = Inventory::default();
    }
}

/// One ranked reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickPage {
    pub status: Status,
    pub visited: usize,
    pub skipped: usize,
    pub total: usize,
    pub items: Vec<(u64, String)>,
    pub truncated: bool,
}

impl Job<QuickData> {
    /// Starts an inventory with the traversal budgets.
    pub fn quick(id: u64, limits: SearchLimits, clock: Box<dyn Clock>) -> Self {
        let data = QuickData {
            list: Inventory::default(),
            root: String::new(),
        };
        Self::new(id, limits, data, clock)
    }

    /// Runs the walk to its end, on the calling thread: `root` is the path and the chain of the
    /// project's folder, just validated, or `None` when it could not be.
    pub fn run<F: ScanFs>(&self, fs: &mut F, root: Option<(&str, &str)>) {
        if let Some((_, chain)) = root {
            chain.clone_into(&mut self.lock().1.root);
        }
        walk(fs, self, Collector::default(), root);
    }

    /// The inventory, as far as it goes by now, ranked for `query`. The lock is held for a
    /// moment only, and then every name may be looked at: never on the window's thread.
    pub fn quick_page(&self, query: &str) -> QuickPage {
        let (progress, list) = {
            let mut state = self.lock();
            self.deadline(&mut state.0);
            (state.0.clone(), state.1.list.clone())
        };
        let (items, truncated) = rank(&list, query);
        QuickPage {
            status: progress.status,
            visited: progress.visited,
            skipped: progress.skipped,
            total: list.files(),
            items,
            truncated,
        }
    }

    /// The inventoried file `id`.
    pub fn quick_target(&self, id: u64) -> Option<QuickTarget> {
        let state = self.lock();
        let (file, chain) = state.1.list.file(id, &state.1.root)?;
        Some(QuickTarget { id, file, chain })
    }
}

/// The rows of what the walk reached since the job was last told. Nothing is asked of the disk.
#[derive(Default)]
struct Collector(Block);

impl<F: ScanFs> Visit<F> for Collector {
    type Data = QuickData;

    fn folder(&mut self, folder: &Folder<'_>, alike: bool) {
        // The root has no row: every file is in it.
        if folder.depth > 0 {
            self.0.push(folder.name, folder.depth, folder.identity);
        }
        self.0.alike |= alike;
    }

    fn file(&mut self, _: &mut F, file: &Listed<'_>) -> Result<(), Halt> {
        self.0.push(file.name, file.folder.depth + 1, file.identity);
        Ok(())
    }

    fn due(&self) -> bool {
        self.0.is_full()
    }

    fn give(&mut self, data: &mut QuickData) {
        data.list.append(&mut self.0);
    }
}
