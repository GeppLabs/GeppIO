//! The volume the Explorer cases run against: [`FakeFs`], an in-memory Windows volume whose
//! entries take inode numbers in creation order, [`OpenFs`], which answers every path as a
//! folder and records the calls, and [`Bridge`], the grant over the volume with a scripted
//! folder picker.

use std::collections::{HashMap, HashSet};

use crate::common::json::{Json, JsonExt};
use geppio_core::explorer::limits::ExplorerError;
use geppio_core::explorer::listing::{Stat, StatKind};
use geppio_core::explorer::session::{ExplorerBridge, ExplorerSession};
use geppio_core::explorer::store::{DirectoryStore, ExplorerFs, Flow};
use geppio_core::explorer::tree::KeyEffect;
use geppio_core::explorer::{ExplorerNode, NodeId, NodeKind};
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
    pub children: Vec<Vec<u16>>,
}
/// The generator's `FakeFs`: one volume `C:\` (ino 1); each created entry takes the next
/// ino; a folder enumerates in creation order; a link may hold children (a junction's
/// target) but is never enumerated. Identities are `7:{ino}:{ino * 1000}`. It records what
/// each call of the page hook was told (`pages`) and stops the listing at the call
/// `stop_at` (counted from 1 over `pages`).
pub struct FakeFs {
    pub entries: HashMap<Vec<u16>, FakeEntry>,
    pub canonical: HashMap<String, String>,
    pub unreadable: HashSet<Vec<u16>>,
    pub ino: u64,
    pub pages: Vec<usize>,
    pub stop_at: Option<usize>,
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
        let root = FakeEntry {
            kind: FakeKind::Directory,
            links: 1,
            ino: 1,
            children: Vec::new(),
        };
        Self {
            entries: HashMap::from([(units("C:\\"), root)]),
            canonical: HashMap::new(),
            unreadable: HashSet::new(),
            ino: 1,
            pages: Vec::new(),
            stop_at: None,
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
        let entry = FakeEntry {
            kind,
            links,
            ino: self.ino,
            children: Vec::new(),
        };
        self.entries.insert(path, entry);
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
                self.drop_tree(&path, true);
            }
            "replace" => {
                let path = units(text(op, "path"));
                self.drop_tree(&path, false);
                self.ino += 1;
                let entry = self.entries.get_mut(&path).expect("the replaced entry");
                entry.ino = self.ino;
                entry.children.clear();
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
        let entry = self
            .entries
            .get(&units(path))
            .ok_or(ExplorerError::Unavailable)?;
        let kind = match entry.kind {
            FakeKind::Directory => StatKind::Directory,
            FakeKind::File => StatKind::File,
            FakeKind::Link => StatKind::Link,
            FakeKind::Other => StatKind::Other,
        };
        Ok(Stat {
            kind,
            links: entry.links,
            identity: format!("7:{}:{}", entry.ino, entry.ino * 1000),
        })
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
    fn open_dir(&mut self, path: &str) -> Result<Self::Dir, ExplorerError> {
        let key = units(path);
        match self.entries.get(&key) {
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
        if self.stop_at == Some(self.pages.len()) {
            Flow::Stop
        } else {
            Flow::Continue
        }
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
            identity: "7:1:1000".to_owned(),
        })
    }
    fn realpath(&mut self, path: &str) -> Result<String, ExplorerError> {
        self.calls.push(("realpath", path.to_owned()));
        Ok(self.canonical.clone().unwrap_or_else(|| path.to_owned()))
    }
    fn open_dir(&mut self, _: &str) -> Result<(), ExplorerError> {
        Err(ExplorerError::Unavailable)
    }
    fn next_entry(&mut self, _: &mut ()) -> Option<Result<ListedName, ExplorerError>> {
        None
    }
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
    fn list(&mut self, root: NodeId, id: NodeId) -> Result<Vec<ExplorerNode>, ExplorerError> {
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
