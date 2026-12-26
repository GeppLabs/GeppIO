//! A project in memory for the tests of the walk and of its two jobs. A folder is an object that
//! holds entries, and another object at the same place is another folder, whatever it holds: so
//! a test swaps one for another while a walk goes on, before any question it asks
//! ([`Fake::before`]), and an open folder goes on answering for itself. The walk of a search and
//! its readers each have a [`Share`] of it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use super::super::{Clock, Entry, EntryKind, Halt, Listed, ReadFs, ScanFs, SearchJob};
use crate::explorer::FileId;
use crate::explorer::listing::{Stat, StatKind};
use crate::host::Expect;
use geppio_fs::name::ListedName;

/// Never waited for by a test that passes, so it is long enough for threads that get little of the
/// processors: one of these tests took more than a minute in a whole run on a busy computer.
pub const LATE: Duration = Duration::from_secs(600);

/// Runs `test` on a thread of its own, so that a search that never ends fails it.
pub fn in_time(test: impl FnOnce() + Send + 'static) {
    let (done, ends) = mpsc::channel();
    std::thread::spawn(move || {
        test();
        done.send(())
    });
    ends.recv_timeout(LATE).expect("every search ends");
}

/// The project's folder.
pub const ROOT: &str = r"C:\p";
/// The chain of the folder that holds it.
const ABOVE: &str = "7:5:3";

struct Object {
    kind: StatKind,
    content: Vec<u8>,
    /// What a folder holds, in the order it names it: what it says each entry is, and which
    /// object that is.
    entries: Vec<(ListedName, EntryKind, usize)>,
}

type Change = Box<dyn FnMut(&mut Fake) + Send>;

/// The project and what the host was asked about it.
pub struct Fake {
    /// The root's folder first. None ever leaves, so that each keeps its identity.
    objects: Vec<Object>,
    /// Paths whose inspection fails (unavailable).
    pub broken: Vec<String>,
    /// A file that something changes while it is read.
    pub changed_while_read: Option<String>,
    /// A folder that is another one only while it is opened to list.
    pub replaced_while_opened: Option<String>,
    /// What is told of the entry at a path instead of what it is.
    pub told: BTreeMap<String, Result<Option<Stat>, Halt>>,
    /// Folders cannot answer for their entries: each is asked about by its path.
    pub by_path: bool,
    /// An entry whose folder fails when it comes to it, and names no other after it.
    pub fails_at: Option<String>,
    /// The files whose content was read.
    pub reads: Vec<String>,
    /// The inspections, each with whether its folder lists meanwhile, the listings and the reads,
    /// in order.
    pub asked: Vec<String>,
    /// Entries asked about.
    pub stats: usize,
    /// Every question so far, of the walk and of the readers of a search alike.
    pub calls: usize,
    changes: Vec<(usize, Change)>,
    /// What happens before the next inspection is answered.
    before_inspection: Option<Change>,
    /// The folders that whoever asks now has open.
    open: Folders,
}

/// The paths of folders that are open.
type Folders = Arc<Mutex<Vec<String>>>;

fn paths(open: &Folders) -> MutexGuard<'_, Vec<String>> {
    open.lock().unwrap_or_else(|e| e.into_inner())
}

/// A folder while it lists or its files are read.
pub struct Open {
    object: usize,
    next: usize,
    open: Folders,
}

impl Drop for Open {
    fn drop(&mut self) {
        paths(&self.open).pop();
    }
}

fn identity(object: usize) -> FileId {
    FileId {
        volume: 7,
        index: object as u64 + 100,
        created: 1000,
    }
}

impl Fake {
    pub fn new() -> Self {
        let mut fake = Self {
            objects: Vec::new(),
            broken: Vec::new(),
            changed_while_read: None,
            replaced_while_opened: None,
            told: BTreeMap::new(),
            by_path: false,
            fails_at: None,
            reads: Vec::new(),
            asked: Vec::new(),
            stats: 0,
            calls: 0,
            changes: Vec::new(),
            before_inspection: None,
            open: Arc::default(),
        };
        fake.object(StatKind::Directory, b"");
        fake
    }

    /// The project whose files are `paths`, each with its folders before it.
    pub fn of(paths: &[&str]) -> Self {
        let mut fake = Self::new();
        for path in paths {
            fake.folders_of(path);
            fake.file(&path.replace('/', "\\"), "valor");
        }
        fake
    }

    /// Adds the folders of `path`, written with `/`, that are not there.
    pub fn folders_of(&mut self, path: &str) {
        for (at, _) in path.match_indices('/') {
            let folder = path[..at].replace('/', "\\");
            if self.at(&format!(r"{ROOT}\{folder}")).is_none() {
                self.dir(&folder);
            }
        }
    }

    /// Puts another folder in the place of the one at `relative`, with the same objects in it.
    pub fn taken_over(&mut self, relative: &str) {
        let old = self.folder(relative);
        self.dir(relative);
        let new = self.folder(relative);
        self.objects[new].entries = self.objects[old].entries.clone();
    }

    /// Takes `name` out of the root. The object stays, wherever it is.
    pub fn remove(&mut self, name: &str) {
        let entries = &mut self.objects[0].entries;
        entries.retain(|(entry, ..)| entry.as_str() != Some(name));
    }

    fn object(&mut self, kind: StatKind, content: &[u8]) -> usize {
        self.objects.push(Object {
            kind,
            content: content.to_vec(),
            entries: Vec::new(),
        });
        self.objects.len() - 1
    }

    /// The object at `path`.
    fn at(&self, path: &str) -> Option<usize> {
        let below = path.strip_prefix(ROOT)?;
        below.split('\\').skip(1).try_fold(0, |folder, name| {
            let mut entries = self.objects[folder].entries.iter();
            let found = entries.find(|(entry, ..)| entry.as_str() == Some(name));
            found.map(|(.., object)| *object)
        })
    }

    /// The folder at `relative`: the root when that is empty.
    fn folder(&self, relative: &str) -> usize {
        match relative {
            "" => 0,
            _ => self.at(&format!(r"{ROOT}\{relative}")).expect("a folder"),
        }
    }

    /// Adds `name`, or puts it in the place of what `folder` calls so.
    fn put(&mut self, folder: usize, name: &str, kind: EntryKind, object: usize) {
        let entries = &mut self.objects[folder].entries;
        let entry = (ListedName::Text(name.to_owned()), kind, object);
        match entries
            .iter_mut()
            .find(|(held, ..)| held.as_str() == Some(name))
        {
            Some(held) => *held = entry,
            None => entries.push(entry),
        }
    }

    /// Puts at `relative` an object of `kind` that its folder lists as `listed`.
    pub fn add(&mut self, relative: &str, listed: EntryKind, kind: StatKind, content: &[u8]) {
        let object = self.object(kind, content);
        let (folder, name) = relative.rsplit_once('\\').unwrap_or(("", relative));
        self.put(self.folder(folder), name, listed, object);
    }

    pub fn dir(&mut self, relative: &str) {
        self.add(relative, EntryKind::Directory, StatKind::Directory, b"");
    }

    pub fn file(&mut self, relative: &str, text: &str) {
        let content = text.as_bytes();
        self.add(relative, EntryKind::File, StatKind::File, content);
    }

    pub fn link(&mut self, relative: &str) {
        self.add(relative, EntryKind::Other, StatKind::Link, b"");
    }

    /// Adds `count` empty files to the folder at `relative`, named by `name`.
    pub fn fill(&mut self, relative: &str, count: usize, name: impl Fn(usize) -> String) {
        let folder = self.folder(relative);
        for at in 0..count {
            let object = self.object(StatKind::File, b"");
            let entry = (ListedName::Text(name(at)), EntryKind::File, object);
            self.objects[folder].entries.push(entry);
        }
    }

    /// Adds an entry whose name is no text.
    pub fn unnamed(&mut self) {
        let object = self.object(StatKind::File, b"");
        let entry = (ListedName::Invalid, EntryKind::File, object);
        self.objects[0].entries.push(entry);
    }

    /// Runs `change` before question number `call` is answered.
    pub fn before(&mut self, call: usize, change: impl FnMut(&mut Self) + Send + 'static) {
        self.changes.push((call, Box::new(change)));
    }

    /// Before question number `call` another folder takes the place of the one at `relative`, with
    /// what `fill` puts in it, and before the next inspection the one it took the place of is back.
    pub fn swap_and_back(
        &mut self,
        call: usize,
        relative: &'static str,
        fill: impl Fn(&mut Self) + Send + 'static,
    ) {
        self.before(call, move |fake| {
            let was = fake.folder(relative);
            fake.dir(relative);
            fill(fake);
            fake.before_inspection = Some(Box::new(move |fake| {
                fake.put(fake.folder(""), relative, EntryKind::Directory, was);
            }));
        });
    }

    pub fn chain(&self, path: &str) -> String {
        let below = path.strip_prefix(ROOT).expect("a path of the project");
        let mut objects = vec![0];
        for name in below.split('\\').skip(1) {
            let folder = *objects.last().expect("the root");
            let mut entries = self.objects[folder].entries.iter();
            let found = entries.find(|(entry, ..)| entry.as_str() == Some(name));
            objects.push(found.expect("something at the path").2);
        }
        let mut chain = String::new();
        for object in objects.into_iter().rev() {
            chain.push_str(&format!("{}/", identity(object)));
        }
        chain + ABOVE
    }

    /// The path below the root and the chain of every plain file, in no order.
    pub fn files(&self) -> Vec<(String, String)> {
        let mut files = Vec::new();
        let mut folders = vec![(0, String::new(), self.chain(ROOT))];
        while let Some((folder, prefix, above)) = folders.pop() {
            for (name, _, object) in &self.objects[folder].entries {
                let Some(name) = name.as_str() else {
                    continue;
                };
                let chain = format!("{}/{above}", identity(*object));
                match self.objects[*object].kind {
                    StatKind::Directory => {
                        folders.push((*object, format!("{prefix}{name}/"), chain));
                    }
                    StatKind::File => files.push((format!("{prefix}{name}"), chain)),
                    _ => {}
                }
            }
        }
        files
    }

    /// How many folders below the root were opened so far.
    pub fn listed(&self) -> usize {
        let opened = self
            .asked
            .iter()
            .filter_map(|asked| asked.strip_prefix("list "));
        let folders: std::collections::BTreeSet<&str> = opened.collect();
        folders.iter().filter(|folder| **folder != ROOT).count()
    }

    /// What the file whose chain is `chain` holds, wherever it is by now.
    pub fn text(&self, chain: &str) -> &str {
        let file = FileId::first_of(chain).expect("an identity");
        let mut objects = self.objects.iter().enumerate();
        let found = objects.find(|(object, _)| identity(*object) == file);
        std::str::from_utf8(&found.expect("an object").1.content).expect("text")
    }

    fn stat(&self, object: usize) -> Stat {
        Stat {
            kind: self.objects[object].kind,
            links: 1,
            identity: identity(object),
        }
    }

    /// One more question, and what happens before it is answered.
    fn call(&mut self) {
        let call = self.calls;
        self.calls += 1;
        let mut changes = std::mem::take(&mut self.changes);
        for (_, change) in changes.iter_mut().filter(|(at, _)| *at == call) {
            change(self);
        }
        self.changes.append(&mut changes);
    }
}

impl ScanFs for Fake {
    type Dir = Open;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        self.call();
        if let Some(mut change) = self.before_inspection.take() {
            change(self);
        }
        let meanwhile = match paths(&self.open).last() {
            Some(open) => {
                assert_eq!(open, path, "another folder is open");
                " meanwhile"
            }
            None => "",
        };
        self.asked.push(format!("inspect {path}{meanwhile}"));
        if self.broken.iter().any(|broken| broken == path) {
            return Err(Halt::Skip);
        }
        let object = self.at(path).ok_or(Halt::Skip)?;
        let expected = match expect {
            Expect::Directory => StatKind::Directory,
            Expect::File => StatKind::File,
        };
        let as_expected = self.objects[object].kind == expected;
        as_expected.then(|| self.chain(path)).ok_or(Halt::Skip)
    }

    /// The folder at the path is opened by its identity alone, as the host does.
    fn open_dir(&mut self, path: &str, chain: &str) -> Result<Open, Halt> {
        self.call();
        self.asked.push(format!("list {path}"));
        let object = self.at(path).ok_or(Halt::Skip)?;
        let another = self.replaced_while_opened.as_deref() == Some(path);
        if another || FileId::first_of(chain) != Some(identity(object)) {
            return Err(Halt::Skip);
        }
        paths(&self.open).push(path.to_owned());
        Ok(Open {
            object,
            next: 0,
            open: self.open.clone(),
        })
    }

    fn next_entry(&mut self, dir: &mut Open) -> Option<Result<Entry, Halt>> {
        self.call();
        let (name, kind, _) = self.objects[dir.object].entries.get(dir.next)?.clone();
        dir.next += 1;
        if self.fails_at.is_some() && name.as_str() == self.fails_at.as_deref() {
            return Some(Err(Halt::Skip));
        }
        Some(Ok(Entry { name, kind }))
    }

    fn lstat_entry(&mut self, dir: &mut Open, path: &str) -> Result<Option<Stat>, Halt> {
        self.call();
        self.stats += 1;
        if let Some(told) = self.told.get(path) {
            return *told;
        }
        let (name, _, object) = &self.objects[dir.object].entries[dir.next - 1];
        let named = path.rsplit('\\').next();
        assert_eq!(name.as_str(), named, "the entry named last is asked about");
        let object = if self.by_path {
            self.at(path)
        } else {
            Some(*object)
        };
        Ok(object.map(|object| self.stat(object)))
    }
}

impl ReadFs for Fake {
    type Witness = usize;

    /// The open folder answers with what has the name by now, wherever the folder is.
    fn read(
        &mut self,
        dir: &mut Open,
        file: &Listed<'_>,
        most: u64,
        look: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<usize>, Halt> {
        self.call();
        let path = file.path();
        self.asked.push(format!("read {path}"));
        let mut entries = self.objects[dir.object].entries.iter();
        let found = entries.find(|(name, ..)| name.as_str() == Some(file.name));
        let object = found.ok_or(Halt::Skip)?.2;
        let there = &self.objects[object];
        if identity(object) != file.identity
            || there.kind != StatKind::File
            || there.content.len() as u64 > most
        {
            return Err(Halt::Skip);
        }
        self.reads.push(path.clone());
        if self.changed_while_read.as_ref() == Some(&path) {
            return Err(Halt::Skip);
        }
        let decoded = crate::document::codec::decode(&there.content).map_err(|_| Halt::Skip)?;
        Ok(look(&decoded.text).then_some(there.content.len()))
    }
}

/// The project as the walk of a search or one of its readers has it, on a thread of its own.
pub struct Share {
    fake: Arc<Mutex<Fake>>,
    /// The folders that this one has open.
    open: Folders,
}

impl Share {
    pub fn of(fake: Fake) -> Self {
        Self {
            fake: Arc::new(Mutex::new(fake)),
            open: Arc::default(),
        }
    }

    /// The project again. No other share is left, as none is once no thread of a search is.
    pub fn whole(self) -> Fake {
        let fake = Arc::into_inner(self.fake).expect("a reader is still there");
        fake.into_inner().unwrap_or_else(|e| e.into_inner())
    }

    pub fn another(&self) -> Self {
        Self {
            fake: self.fake.clone(),
            open: Arc::default(),
        }
    }

    /// The project, for one question at a time.
    pub fn fake(&self) -> MutexGuard<'_, Fake> {
        let mut fake = self.fake.lock().unwrap_or_else(|e| e.into_inner());
        fake.open = self.open.clone();
        fake
    }
}

impl ScanFs for Share {
    type Dir = Open;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        self.fake().inspect(path, expect)
    }
    fn open_dir(&mut self, path: &str, chain: &str) -> Result<Open, Halt> {
        self.fake().open_dir(path, chain)
    }
    fn next_entry(&mut self, dir: &mut Open) -> Option<Result<Entry, Halt>> {
        self.fake().next_entry(dir)
    }
    fn lstat_entry(&mut self, dir: &mut Open, path: &str) -> Result<Option<Stat>, Halt> {
        self.fake().lstat_entry(dir, path)
    }
}

impl ReadFs for Share {
    type Witness = usize;

    fn read(
        &mut self,
        dir: &mut Open,
        file: &Listed<'_>,
        most: u64,
        look: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<usize>, Halt> {
        self.fake().read(dir, file, most, look)
    }
}

/// Runs a search over the project with `readers` readers.
pub fn run(fake: &mut Fake, job: &SearchJob<usize>, readers: usize, root: Option<(&str, &str)>) {
    let mut walk = Share::of(std::mem::replace(fake, Fake::new()));
    let all = (0..readers).map(|_| walk.another()).collect();
    job.run(&mut walk, all, root);
    *fake = walk.whole();
}

struct FakeClock(Arc<AtomicU64>);

impl Clock for FakeClock {
    fn elapsed_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A clock and its hand.
pub fn clock() -> (Box<dyn Clock>, Arc<AtomicU64>) {
    let time = Arc::new(AtomicU64::new(0));
    (Box::new(FakeClock(time.clone())), time)
}

/// Numbers that look random and are the same at every run.
pub struct Dice(pub u64);

impl Dice {
    /// The next one, below `below`.
    pub fn next(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % below as u64) as usize
    }

    pub fn pick<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[self.next(from.len())]
    }

    /// The paths of a project of some `files` files: names of few letters in both cases, with
    /// characters that come before and after `/` and before and after the letters, so that many
    /// are alike.
    pub fn paths(&mut self, files: usize) -> Vec<String> {
        const NAMES: [&str; 16] = [
            "a",
            "A",
            "b",
            "B",
            "ab",
            "Ab",
            "a-b",
            "a.b",
            "a_b",
            "a b",
            "ação",
            "AÇÃO",
            "ba",
            "Z",
            "x\u{ff5e}",
            "x\u{1f600}",
        ];
        let mut folders = vec![String::new()];
        for _ in 0..12 {
            let parent = self.next(folders.len());
            let name = self.pick(&NAMES);
            folders.push(format!("{}{name}/", folders[parent]));
        }
        let mut paths = std::collections::BTreeSet::new();
        for _ in 0..files {
            let folder = self.next(folders.len());
            let name = self.pick(&NAMES);
            let number = match self.next(files / 8) {
                0 => String::new(),
                number => number.to_string(),
            };
            let ending = self.pick(&["", ".ts", ".TS", "~"]);
            let path = format!("{}{name}{number}{ending}", folders[folder]);
            // A name is a folder's or a file's.
            if !folders.contains(&format!("{path}/")) {
                paths.insert(path);
            }
        }
        // In no order of any kind.
        let mut paths: Vec<String> = paths.into_iter().collect();
        for at in (1..paths.len()).rev() {
            paths.swap(at, self.next(at + 1));
        }
        paths
    }
}
