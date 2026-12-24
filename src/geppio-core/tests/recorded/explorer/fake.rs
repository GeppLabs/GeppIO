//! The volume the Explorer cases run against: [`FakeFs`], an in-memory Windows volume whose
//! entries take inode numbers in creation order, [`OpenFs`], which answers every path as a
//! folder and records the calls, and [`Bridge`], the grant over the volume with a scripted
//! folder picker.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::common::json::{Json, JsonExt};
use geppio_core::explorer::limits::ExplorerError;
use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::session::{ExplorerBridge, ExplorerSession};
use geppio_core::explorer::store::{DirectoryStore, ExplorerFs, Flow};
use geppio_core::explorer::tree::KeyEffect;
use geppio_core::explorer::{
    Authorized, Changed, ExplorerNode, FileId, Listed, MutationTarget, NodeId, NodeKind,
    WriteRefusal,
};
use geppio_fs::name::ListedName;

use crate::common::{get, num, text};

pub const SEPARATOR: u16 = b'\\' as u16;

pub fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
/// A case's spelling of a name: a string, or the UTF-16 units of one with an unpaired
/// surrogate.
pub fn spelled(v: &Json) -> Vec<u16> {
    match v {
        Json::String(text) => units(text),
        Json::Array(items) => items
            .iter()
            .map(|unit| unit.as_f64().expect("code unit") as u16)
            .collect(),
        other => panic!("not a spelling: {}", other.stringify()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FakeKind {
    Directory,
    File,
    Link,
    Other,
}
pub struct FakeEntry {
    pub kind: FakeKind,
    pub links: u64,
    pub ino: u64,
    /// The creation time of its identity: `ino * 1000` unless a test gives it another.
    pub created: u64,
    pub children: Vec<Vec<u16>>,
}
impl FakeEntry {
    fn new(kind: FakeKind, links: u64, ino: u64) -> Self {
        Self {
            kind,
            links,
            ino,
            created: ino * 1000,
            children: Vec::new(),
        }
    }
    pub fn identity(&self) -> FileId {
        FileId {
            volume: 7,
            index: self.ino,
            created: self.created,
        }
    }
    /// It becomes the object with inode `ino`.
    pub fn renumber(&mut self, ino: u64) {
        (self.ino, self.created) = (ino, ino * 1000);
    }
}
/// When the folders of a volume last changed, by their inode; 0 for one that never did.
#[derive(Default)]
pub struct Times {
    now: u64,
    moved: HashMap<u64, u64>,
    /// The file system does not move them.
    pub frozen: bool,
}
/// The generator's `FakeFs`: one volume `C:\` (ino 1); each created entry takes the next
/// ino; a folder enumerates in creation order; a link may hold children (a junction's
/// target) but is never enumerated. Identities are `7:{ino}:{ino * 1000}`. It records what
/// each call of the page hook was told (`pages`) and stops the listing at the call
/// `stop_at` (counted from 1 over `pages`); at the call `replace_at` names, the object at its
/// path becomes another one. It gives no access to the objects at the paths `refused`, and
/// answers `fails` when a listing asks about the entry at its path. It counts the folders opened
/// to be listed (`opened`), and keeps no change times until a test asks for them
/// ([`FakeFs::keep_times`]).
pub struct FakeFs {
    pub entries: HashMap<Vec<u16>, FakeEntry>,
    pub canonical: HashMap<String, String>,
    pub unreadable: HashSet<Vec<u16>>,
    pub refused: HashSet<Vec<u16>>,
    pub fails: Option<(&'static str, ExplorerError)>,
    pub ino: u64,
    pub pages: Vec<usize>,
    pub stop_at: Option<usize>,
    pub replace_at: Option<(usize, &'static str)>,
    pub opened: usize,
    pub times: Option<Times>,
}
fn split(path: &[u16]) -> (Vec<u16>, Vec<u16>) {
    let at = path
        .iter()
        .rposition(|&u| u == SEPARATOR)
        .expect("separator");
    let parent = if at == 2 { &path[..3] } else { &path[..at] };
    (parent.to_vec(), path[at + 1..].to_vec())
}
fn fake_kind(name: &str) -> FakeKind {
    match name {
        "dir" | "directory" => FakeKind::Directory,
        "file" => FakeKind::File,
        "symlink" => FakeKind::Link,
        "other" => FakeKind::Other,
        other => panic!("unknown entry kind {other}"),
    }
}
impl FakeFs {
    pub fn new() -> Self {
        let root = FakeEntry::new(FakeKind::Directory, 1, 1);
        Self {
            entries: HashMap::from([(units("C:\\"), root)]),
            canonical: HashMap::new(),
            unreadable: HashSet::new(),
            refused: HashSet::new(),
            fails: None,
            ino: 1,
            pages: Vec::new(),
            stop_at: None,
            replace_at: None,
            opened: 0,
            times: None,
        }
    }
    /// From now on each folder has the time of the last change of its entries: one made,
    /// removed, renamed or replaced.
    pub fn keep_times(&mut self) {
        self.times = Some(Times::default());
        self.rest();
    }
    /// Time passes: what changed until now is no longer recent.
    pub fn rest(&mut self) {
        self.times.as_mut().expect("the volume keeps times").now += 1;
    }
    /// An entry of the folder at `folder` changed.
    fn touch(&mut self, folder: &[u16]) {
        let ino = self.entries.get(folder).expect("the entry's folder").ino;
        if let Some(times) = self.times.as_mut().filter(|times| !times.frozen) {
            times.now += 1;
            times.moved.insert(ino, times.now);
        }
    }
    pub fn create(&mut self, path: Vec<u16>, kind: FakeKind, links: u64) {
        let (parent, name) = split(&path);
        let holder = self.entries.get_mut(&parent).expect("the entry's folder");
        assert!(
            matches!(holder.kind, FakeKind::Directory | FakeKind::Link),
            "the entry's folder is a folder or a link"
        );
        assert!(!self.entries.contains_key(&path), "a new entry");
        self.entries.get_mut(&parent).unwrap().children.push(name);
        self.ino += 1;
        let entry = FakeEntry::new(kind, links, self.ino);
        self.entries.insert(path, entry);
        self.touch(&parent);
    }
    /// The object at `path` becomes another one, with the next ino, and keeps what it holds.
    pub fn renumber(&mut self, path: &str) {
        self.ino += 1;
        let entry = self.entries.get_mut(&units(path)).expect("an entry");
        entry.renumber(self.ino);
        self.touch(&split(&units(path)).0);
    }
    /// The entry at `path` takes the name `name` in its folder, with everything below it.
    pub fn rename(&mut self, path: &str, name: &str) {
        let (parent, old) = split(&units(path));
        let holder = self.entries.get_mut(&parent).expect("the entry's folder");
        let at = holder.children.iter().position(|child| *child == old);
        holder.children[at.expect("listed")] = units(name);
        self.touch(&parent);
        let mut to = parent;
        to.push(SEPARATOR);
        to.extend(units(name));
        let from = units(path);
        let entries = std::mem::take(&mut self.entries);
        let moved = |key: Vec<u16>| match key.strip_prefix(&from[..]) {
            Some(rest) if rest.first().is_none_or(|&unit| unit == SEPARATOR) => {
                [&to[..], rest].concat()
            }
            _ => key,
        };
        self.entries = entries.into_iter().map(|(k, e)| (moved(k), e)).collect();
    }
    fn drop_tree(&mut self, path: &[u16], itself: bool) {
        let mut prefix = path.to_vec();
        prefix.push(SEPARATOR);
        self.entries
            .retain(|key, _| !(key.starts_with(&prefix) || itself && key == path));
    }
    pub fn apply(&mut self, op: &Json) {
        let links = op
            .get("links")
            .and_then(Json::as_f64)
            .map_or(1, |n| n as u64);
        match text(op, "op") {
            name @ ("dir" | "file" | "symlink" | "other") => {
                self.create(spelled(get(op, "path")), fake_kind(name), links);
            }
            "many" => {
                let (dir, prefix) = (text(op, "dir"), text(op, "prefix"));
                let suffix = op.get("suffix").and_then(Json::as_str).unwrap_or("");
                let kind = fake_kind(text(op, "kind"));
                for i in 0..num(op, "count") as usize {
                    self.create(units(&format!("{dir}\\{prefix}{i}{suffix}")), kind, links);
                }
            }
            "remove" => {
                let path = units(text(op, "path"));
                let (parent, name) = split(&path);
                let holder = self.entries.get_mut(&parent).expect("the entry's folder");
                holder.children.retain(|child| *child != name);
                self.touch(&parent);
                self.drop_tree(&path, true);
            }
            "replace" => {
                let path = units(text(op, "path"));
                self.drop_tree(&path, false);
                self.ino += 1;
                let entry = self.entries.get_mut(&path).expect("the replaced entry");
                entry.renumber(self.ino);
                entry.children.clear();
                self.touch(&split(&path).0);
            }
            "unreadable" => {
                self.unreadable.insert(units(text(op, "path")));
            }
            "readable" => {
                self.unreadable.remove(&units(text(op, "path")));
            }
            "canonical" => {
                let (path, value) = (text(op, "path"), text(op, "value"));
                self.canonical.insert(path.to_owned(), value.to_owned());
            }
            other => panic!("unknown volume operation {other}"),
        }
    }
}
impl ExplorerFs for FakeFs {
    type Dir = std::vec::IntoIter<Vec<u16>>;
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        let key = units(path);
        if self.refused.contains(&key) {
            return Err(ExplorerError::Unavailable);
        }
        let entry = self.entries.get(&key).ok_or(ExplorerError::Unavailable)?;
        let kind = match entry.kind {
            FakeKind::Directory => StatKind::Directory,
            FakeKind::File => StatKind::File,
            FakeKind::Link => StatKind::Link,
            FakeKind::Other => StatKind::Other,
        };
        Ok(Stat {
            kind,
            links: entry.links,
            identity: entry.identity(),
        })
    }
    fn lstat_entry(
        &mut self,
        _: &mut Self::Dir,
        path: &str,
    ) -> Result<Option<Stat>, ExplorerError> {
        if let Some((_, failure)) = self.fails.filter(|(at, _)| *at == path) {
            return Err(failure);
        }
        if self.refused.contains(&units(path)) {
            return Ok(Some(Stat::REFUSED));
        }
        self.lstat(path).map(Some)
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        if !self.entries.contains_key(&units(path)) {
            return Err(ExplorerError::Unavailable);
        }
        Ok(self
            .canonical
            .get(path)
            .cloned()
            .unwrap_or_else(|| path.to_owned()))
    }
    /// Another object than the one the grant checked is refused, so every listing of every case
    /// shows that the host is told the right one.
    fn open_dir(&mut self, path: &str, expected: FileId) -> Result<Self::Dir, ExplorerError> {
        self.opened += 1;
        let key = units(path);
        match self.entries.get(&key) {
            Some(entry) if entry.identity() != expected => Err(ExplorerError::Stale),
            Some(entry) if entry.kind == FakeKind::Directory && !self.unreadable.contains(&key) => {
                Ok(entry.children.clone().into_iter())
            }
            _ => Err(ExplorerError::Unavailable),
        }
    }
    fn next_entry(&mut self, dir: &mut Self::Dir) -> Option<Result<ListedName, ExplorerError>> {
        dir.next().map(|name| Ok(ListedName::from_utf16(&name)))
    }
    fn page(&mut self, listed: usize) -> Flow {
        self.pages.push(listed);
        if let Some((call, path)) = self.replace_at
            && call == self.pages.len()
        {
            self.renumber(path);
            // Long before the listing ends: only a time read before its first entry tells.
            if self.times.is_some() {
                self.rest();
            }
        }
        if self.stop_at == Some(self.pages.len()) {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }
    fn changed(&mut self, folder: &str) -> Option<Changed> {
        let entry = self.entries.get(&units(folder))?;
        let times = self.times.as_ref()?;
        let at = times.moved.get(&entry.ino).copied().unwrap_or(0);
        (entry.kind == FakeKind::Directory).then(|| Changed {
            identity: entry.identity(),
            at,
            settled: at < times.now,
        })
    }
}

/// The generator's `OpenFs`: every path is a directory (ino 1); calls are recorded.
pub struct OpenFs {
    pub calls: Vec<(&'static str, String)>,
    pub canonical: Option<String>,
}
impl ExplorerFs for OpenFs {
    type Dir = ();
    fn lstat(&mut self, path: &str) -> Result<Stat, ExplorerError> {
        self.calls.push(("lstat", path.to_owned()));
        Ok(Stat {
            kind: StatKind::Directory,
            links: 1,
            identity: FakeEntry::new(FakeKind::Directory, 1, 1).identity(),
        })
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.calls.push(("realpath", path.to_owned()));
        Ok(self.canonical.clone().unwrap_or_else(|| path.to_owned()))
    }
    fn open_dir(&mut self, _: &str, _: FileId) -> Result<(), ExplorerError> {
        Err(ExplorerError::Unavailable)
    }
    fn next_entry(&mut self, _: &mut ()) -> Option<Result<ListedName, ExplorerError>> {
        None
    }
}

/// The checks before a write as a host makes them: its folder is listed, unless the listing held
/// is known to be what the folder holds, then the write is authorized.
pub fn authorize(
    store: &mut DirectoryStore,
    fs: &mut FakeFs,
    target: &MutationTarget,
) -> Result<Authorized, WriteRefusal> {
    if !store.current(target, fs) {
        store.list(target.root, target.parent_id, fs)?;
    }
    store.authorize(target, fs)
}

/// The case's host: the grant over the fake volume, the folder picker answering `pick`.
pub struct Bridge {
    pub store: DirectoryStore,
    pub fs: FakeFs,
    pub pick: Option<String>,
}
impl ExplorerBridge for Bridge {
    fn select(&mut self) -> Result<Option<ExplorerNode>, ExplorerError> {
        match &self.pick {
            None => Ok(None),
            Some(path) => self.store.select(path, &mut self.fs).map(Some),
        }
    }
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Arc<Listed>, ExplorerError> {
        self.store.list(root, id, &mut self.fs)
    }
    fn release(&mut self, root: NodeId) -> Result<(), ExplorerError> {
        self.store.release(root)
    }
}
/// The document owner's open: the grant's revalidated file, or its message.
pub fn open_file(
    bridge: &mut Bridge,
) -> impl FnOnce(NodeId, NodeId) -> Result<(), Option<geppio_i18n::Text>> + '_ {
    move |root, id| {
        bridge
            .store
            .file(root, id, &mut bridge.fs)
            .map(drop)
            .map_err(|error| Some(error.message().into()))
    }
}
pub fn apply(session: &mut ExplorerSession, bridge: &mut Bridge, effect: KeyEffect) {
    match effect {
        KeyEffect::None => {}
        KeyEffect::Focus(id) => session.set_focus(Some(id)),
        KeyEffect::Toggle(id) => session.toggle(id, NodeKind::Directory, bridge),
        KeyEffect::Open(id) => session.open(id, NodeKind::File, open_file(bridge)),
    }
}
