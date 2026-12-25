//! A project in memory for the tests of the walk and of its two jobs. A folder is an object that
//! holds entries, and another object at the same place is another folder, whatever it holds: so
//! a test swaps one for another while a walk goes on, before any question it asks
//! ([`Fake::before`]), and an open folder goes on answering for itself.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::super::{Clock, Entry, EntryKind, Halt, ReadControl, ScanFs};
use crate::explorer::FileId;
use crate::explorer::listing::{Stat, StatKind};
use crate::host::Expect;
use geppio_fs::name::ListedName;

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
    /// A file that another one replaces after it is read.
    pub replaced_after_read: Option<String>,
    /// A folder that is another one only while it is opened to list.
    pub replaced_while_opened: Option<String>,
    /// What is told of the entry at a path instead of what it is.
    pub told: BTreeMap<String, Result<Option<Stat>, Halt>>,
    /// Folders cannot answer for their entries: each is asked about by its path.
    pub by_path: bool,
    /// An entry whose folder fails when it comes to it, and names no other after it.
    pub fails_at: Option<String>,
    /// The paths read.
    pub reads: Vec<String>,
    /// The inspections, each with whether its folder lists meanwhile, and the listings, in order.
    pub asked: Vec<String>,
    /// Entries asked about.
    pub stats: usize,
    /// Every question so far.
    pub calls: usize,
    changes: Vec<(usize, Change)>,
    /// What happens before the next inspection is answered.
    before_inspection: Option<Change>,
    /// Folders open.
    open: Arc<AtomicUsize>,
}

/// A folder while it lists.
pub struct Open {
    object: usize,
    next: usize,
    open: Arc<AtomicUsize>,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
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
            replaced_after_read: None,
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
            for (at, _) in path.match_indices('/') {
                let folder = path[..at].replace('/', "\\");
                if fake.at(&format!(r"{ROOT}\{folder}")).is_none() {
                    fake.dir(&folder);
                }
            }
            fake.file(&path.replace('/', "\\"), "valor");
        }
        fake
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

    /// Another object with the same content takes the place of the file at `path`.
    fn replace_file(&mut self, path: &str) {
        let object = self.at(path).expect("a file");
        let content = self.objects[object].content.clone();
        let relative = path[ROOT.len() + 1..].to_owned();
        self.add(&relative, EntryKind::File, StatKind::File, &content);
    }
}

impl ScanFs for Fake {
    type Dir = Open;
    type Witness = usize;

    fn inspect(&mut self, path: &str, expect: Expect) -> Result<String, Halt> {
        self.call();
        if let Some(mut change) = self.before_inspection.take() {
            change(self);
        }
        let listing = self.open.load(Ordering::SeqCst) > 0;
        if listing {
            let mut asked = self.asked.iter().rev();
            let listed = asked.find_map(|asked| asked.strip_prefix("list "));
            assert_eq!(listed, Some(path), "another folder is open");
        }
        let meanwhile = if listing { " meanwhile" } else { "" };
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
        self.open.fetch_add(1, Ordering::SeqCst);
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

    fn read(
        &mut self,
        path: &str,
        chain: &str,
        control: &mut dyn ReadControl,
    ) -> Result<(String, usize), Halt> {
        self.call();
        let object = self.at(path).ok_or(Halt::Skip)?;
        if self.chain(path) != chain {
            return Err(Halt::Skip);
        }
        let bytes = self.objects[object].content.clone();
        control.check(bytes.len() as u64)?;
        control.consume(bytes.len() as u64)?;
        self.reads.push(path.to_owned());
        if self.replaced_after_read.as_deref() == Some(path) {
            self.replace_file(path);
        }
        let decoded = crate::document::codec::decode(&bytes).map_err(|_| Halt::Skip)?;
        Ok((decoded.text, bytes.len()))
    }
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
