//! The reads of a search, side by side with its walk and with each other: the files that the walk
//! collects for them ([`Blocks`]) and a reader on its thread ([`Reader`]).
//!
//! A reader takes the files of one folder at a time. It inspects the folder's whole chain, opens
//! the folder by its identity and reads each file by its name there, so nothing is asked of the
//! disk through a file's own path. The folder is let go once it was held for [`HOLD_MS`], since
//! other programs cannot rename the ones above it meanwhile, and then it is inspected and opened
//! again. What was found goes to the job in the order of the walk, whichever reader ends first.

use std::sync::Arc;

use super::line::Line;
use super::{Counted, FileTarget, Folder, Halt, Listed, ReadFs, SearchData, SearchJob, Visit};
use crate::explorer::FileId;
use crate::host::Expect;
use crate::search::text::{Matcher, Occurrences, Position};
use crate::search::{Filters, reason};

/// The files that a reader takes at a time, at the most.
pub const BLOCK: usize = 64;

/// How long a reader keeps a folder open: past it, no other file is read before the folder is let
/// go. It bounds one folder of one reader: what several of them hold overlaps.
pub const HOLD_MS: u64 = 50;

/// Files of one folder, for one reader.
pub struct Block {
    path: String,
    chain: String,
    identity: FileId,
    depth: usize,
    prefix: String,
    /// Where the folder's own name starts in `prefix`.
    name: usize,
    files: Vec<(String, FileId)>,
    /// What the walk had counted when it gave the block.
    counted: Counted,
}

impl Block {
    /// A block for files of `folder`.
    fn of(folder: &Folder<'_>) -> Self {
        Self {
            path: folder.path.to_owned(),
            chain: folder.chain.to_owned(),
            identity: folder.identity,
            depth: folder.depth,
            prefix: folder.prefix.to_owned(),
            name: folder.prefix.len() - folder.name.len(),
            files: Vec::new(),
            counted: Counted::default(),
        }
    }

    fn folder(&self) -> Folder<'_> {
        Folder {
            path: &self.path,
            chain: &self.chain,
            identity: self.identity,
            depth: self.depth,
            prefix: &self.prefix,
            name: &self.prefix[self.name..],
        }
    }
}

/// What a reader made of a block.
pub struct Found<W> {
    pub counted: Counted,
    /// Each file, in the order of the block. The ones that no reader came to are missing at the
    /// end.
    pub files: Vec<Read<W>>,
}

/// What a reader made of a file.
pub enum Read<W> {
    Skipped,
    /// Read, with no match.
    Nothing,
    /// Boxed, since most of the files that wait have none.
    Matches(Box<Matches<W>>),
}

/// The matches of a file. They may wait for the blocks before theirs, so what they have in common
/// is here once: the path is written in each match when the job takes it.
pub struct Matches<W> {
    /// The file below the project's folder, as the window names it.
    pub relative: String,
    pub target: FileTarget<W>,
    pub places: Vec<Position>,
}

/// The walk's side of the line.
pub struct Blocks<'a, W> {
    line: &'a Line<Block, Found<W>>,
    filters: Filters,
    block: Option<Block>,
}

impl<'a, W> Blocks<'a, W> {
    pub fn new(line: &'a Line<Block, Found<W>>, filters: Filters) -> Self {
        Self {
            line,
            filters,
            block: None,
        }
    }
}

impl<W> Visit for Blocks<'_, W> {
    type Data = SearchData<W>;

    fn file(&mut self, file: &Listed<'_>) {
        let folder = file.folder;
        if self.filters.reaches(folder.prefix) && self.filters.includes(&file.relative()) {
            let block = self.block.get_or_insert_with(|| Block::of(folder));
            block.files.push((file.name.to_owned(), file.identity));
        }
    }

    /// The files of a block are of one folder.
    fn due(&self, done: bool) -> bool {
        let full = |block: &Block| done || block.files.len() >= BLOCK;
        self.block.as_ref().is_some_and(full)
    }

    /// Waits while the readers have enough before them. Where there is no block to give, none may
    /// end soon either: what was found by now goes to the window.
    fn tell(&mut self, job: &SearchJob<W>, counted: Counted) -> Result<(), Halt> {
        match self.block.take() {
            Some(block) => self.line.give(Block { counted, ..block }),
            None => {
                job.publish(false);
                Ok(())
            }
        }
    }
}

impl<W> Drop for Blocks<'_, W> {
    /// The readers wait for no other block, however the walk ended.
    fn drop(&mut self) {
        self.line.close();
    }
}

/// A reader of the search, on a thread of its own with a file system of its own.
pub struct Reader<'a, F: ReadFs> {
    pub job: &'a SearchJob<F::Witness>,
    pub line: &'a Line<Block, Found<F::Witness>>,
    pub matcher: Matcher,
    pub fs: F,
}

/// The folder of the block that a reader reads.
enum Hold<D> {
    /// Not open: its chain is inspected before it opens.
    Closed,
    /// Open since that moment of the job.
    Open(D, u64),
    /// Its path no longer leads to it, or it does not open: none of its files is looked for again.
    Lost,
}

impl<F: ReadFs> Reader<'_, F> {
    /// Reads until no other block comes or the job ends.
    pub fn run(mut self) {
        while self.job.running().is_ok() {
            let Some((number, block)) = self.line.take() else {
                return;
            };
            let (found, matches) = self.block(&block);
            let job = self.job;
            self.line
                .put(number, found, matches, |found| job.tell(found));
        }
    }

    /// Reads the files of `block`, until the job ends or the block has all the matches that a
    /// search gives; and how many it has.
    fn block(&mut self, block: &Block) -> (Found<F::Witness>, usize) {
        let folder = block.folder();
        let mut found = Found {
            counted: block.counted,
            files: Vec::with_capacity(block.files.len()),
        };
        let mut matches = 0;
        let mut hold = Hold::Closed;
        for (name, identity) in &block.files {
            if self.job.running().is_err() || matches >= self.job.limits.matches {
                break;
            }
            let file = Listed {
                folder: &folder,
                name,
                identity: *identity,
            };
            let left = self.job.limits.matches - matches;
            let read = self.file(&file, left, &mut hold);
            let read = read.unwrap_or(Read::Skipped);
            if let Read::Matches(file) = &read {
                matches += file.places.len();
            }
            found.files.push(read);
        }
        (found, matches)
    }

    /// Reads `file`: its first `left` matches go with its witness.
    fn file(
        &mut self,
        file: &Listed<'_>,
        left: usize,
        hold: &mut Hold<F::Dir>,
    ) -> Result<Read<F::Witness>, Halt> {
        let limits = self.job.limits;
        let dir = self.open(file.folder, hold)?;
        let matcher = &self.matcher;
        let mut places = Vec::new();
        let witness = self.fs.read(dir, file, limits.file_bytes, &mut |text| {
            let found = Occurrences::with(text, matcher, limits.snippet);
            places.extend(found.take(left));
            !places.is_empty()
        })?;
        let Some(witness) = witness else {
            return Ok(Read::Nothing);
        };
        Ok(Read::Matches(Box::new(Matches {
            relative: file.relative(),
            target: Arc::new((file.path(), file.chain(), witness)),
            places,
        })))
    }

    /// `folder`, open: the one that the walk listed, found where the walk left it.
    fn open<'h>(
        &mut self,
        folder: &Folder<'_>,
        hold: &'h mut Hold<F::Dir>,
    ) -> Result<&'h mut F::Dir, Halt> {
        if let Hold::Open(_, since) = hold
            && self.job.now().saturating_sub(*since) >= HOLD_MS
        {
            *hold = Hold::Closed;
        }
        if let Hold::Closed = hold {
            *hold = Hold::Lost;
            if self.fs.inspect(folder.path, Expect::Directory)? == folder.chain {
                let since = self.job.now();
                *hold = Hold::Open(self.fs.open_dir(folder.path, folder.chain)?, since);
            }
        }
        match hold {
            Hold::Open(dir, _) => Ok(dir),
            _ => Err(Halt::Skip),
        }
    }
}

impl<F: ReadFs> Drop for Reader<'_, F> {
    /// Nobody waits for a reader that left. One that failed ends the search, whose files it does
    /// not give, for the reason that content was skipped.
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.job.stop(reason::SKIPPED);
        }
        self.line.close();
    }
}
