//! The in-memory disk's state: nodes with fake-clock times, volumes, holds, the scheduled
//! faults and the paths every operation reached.
use std::collections::{BTreeMap, HashMap};

use super::Step;
use crate::disk::{Entry, Kind};
use crate::error::FsError;
use crate::name;
use crate::path::AbsPath;
use crate::witness::{Identity, Witness};

/// What a scheduled fault does when its step comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// The step fails with no effect; the process goes on.
    Fail,
    /// The process ends during the step: a write leaves part of its bytes, nothing else
    /// changes, and every later call fails with no effect.
    Kill,
}

pub(super) struct Fault {
    pub(super) step: Step,
    pub(super) nth: u32,
    pub(super) mode: Mode,
}

pub(super) enum Body {
    File(Vec<u8>),
    /// Children by folded name: their spelling and node.
    Folder(BTreeMap<String, (String, usize)>),
    /// A name surrogate and the path it names.
    Link(String),
    Placeholder,
}

pub(super) struct Node {
    pub(super) body: Body,
    pub(super) created: u64,
    pub(super) changed: u64,
    pub(super) links: u32,
    pub(super) read_only: bool,
    pub(super) volume: u32,
}

/// The links followed while resolving one path, at most.
const LINK_DEPTH: usize = 32;

#[derive(Default)]
pub(super) struct State {
    /// Every node ever made; a removed node is `None` and its index is never reused.
    pub(super) nodes: Vec<Option<Node>>,
    /// Volume roots as written, with their folder node.
    pub(super) volumes: Vec<(String, usize)>,
    pub(super) clock: u64,
    pub(super) counter: u64,
    pub(super) faults: Vec<Fault>,
    pub(super) seen: HashMap<Step, u32>,
    pub(super) killed: bool,
    /// Every path an operation reached, in order.
    pub(super) touched: Vec<String>,
    /// Holds per folder node.
    pub(super) holds: HashMap<usize, usize>,
    /// The name of the thread of each step that changed the disk, in order.
    pub(super) writers: Vec<String>,
    /// Scheduled changes by another writer: right after the read of this number (from 1),
    /// the file it read gets these bytes.
    pub(super) rewrites: Vec<(u32, Vec<u8>)>,
}

impl State {
    /// The next fake-clock tick.
    pub(super) fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    pub(super) fn node(&self, index: usize) -> Option<&Node> {
        self.nodes.get(index).and_then(Option::as_ref)
    }

    pub(super) fn node_mut(&mut self, index: usize) -> Option<&mut Node> {
        self.nodes.get_mut(index).and_then(Option::as_mut)
    }

    /// A new node on `volume`.
    pub(super) fn add_node(&mut self, body: Body, volume: u32) -> usize {
        let now = self.tick();
        self.nodes.push(Some(Node {
            body,
            created: now,
            changed: now,
            links: 1,
            read_only: false,
            volume,
        }));
        self.nodes.len() - 1
    }

    /// Passes `step` through the fault schedule: `Ok(None)` to go on, `Ok(Some(mode))` when
    /// a fault is due (a kill marks the process ended), `Err` once the process has ended.
    pub(super) fn gate(&mut self, step: Step) -> Result<Option<Mode>, FsError> {
        if self.killed {
            return Err(FsError::Io);
        }
        let count = self.seen.entry(step).or_insert(0);
        *count += 1;
        let nth = *count;
        let due = self
            .faults
            .iter()
            .find(|fault| fault.step == step && fault.nth == nth)
            .map(|fault| fault.mode);
        if due == Some(Mode::Kill) {
            self.killed = true;
        }
        Ok(due)
    }

    /// Another writer replaces the bytes of `node` (its witness moves) right after the read
    /// numbered `nth`, when [`super::MemoryDisk::rewrite_after_read`] scheduled it.
    pub(super) fn rewrite_after_read(&mut self, nth: u32, node: usize) {
        let Some(index) = self.rewrites.iter().position(|(n, _)| *n == nth) else {
            return;
        };
        let (_, bytes) = self.rewrites.remove(index);
        let now = self.tick();
        if let Some(file) = self.node_mut(node) {
            file.body = Body::File(bytes);
            file.changed = now;
        }
    }

    /// Records the current thread as the one changing the disk.
    pub(super) fn changing(&mut self) {
        let thread = std::thread::current();
        self.writers
            .push(thread.name().unwrap_or("unnamed").to_owned());
    }

    /// [`State::gate`] for a step whose fault has no partial effect: a due fault is an error.
    pub(super) fn pass(&mut self, step: Step) -> Result<(), FsError> {
        match self.gate(step)? {
            None => Ok(()),
            Some(_) => Err(FsError::Io),
        }
    }

    /// The child `folded` of folder `parent`.
    pub(super) fn child(&self, parent: usize, folded: &str) -> Option<usize> {
        match &self.node(parent)?.body {
            Body::Folder(children) => children.get(folded).map(|(_, index)| *index),
            _ => None,
        }
    }

    pub(super) fn children_mut(
        &mut self,
        parent: usize,
    ) -> Option<&mut BTreeMap<String, (String, usize)>> {
        match &mut self.node_mut(parent)?.body {
            Body::Folder(children) => Some(children),
            _ => None,
        }
    }

    /// The volume whose root `root` is (drive letters and share names without regard to
    /// case).
    fn volume(&self, root: &str) -> Option<usize> {
        self.volumes
            .iter()
            .find(|(written, _)| name::fold(written) == name::fold(root))
            .map(|(_, node)| *node)
    }

    /// Resolves `path` from its volume: every link on the way is followed, and the last one
    /// too when `follow_last`. `Ok(None)` when a name on the way is missing; the node and its
    /// spelling as reached. Every path reached is recorded as touched.
    pub(super) fn resolve(
        &mut self,
        path: &AbsPath,
        follow_last: bool,
    ) -> Result<Option<(usize, AbsPath)>, FsError> {
        self.resolve_at(path, follow_last, 0)
    }

    fn resolve_at(
        &mut self,
        path: &AbsPath,
        follow_last: bool,
        depth: usize,
    ) -> Result<Option<(usize, AbsPath)>, FsError> {
        if depth > LINK_DEPTH {
            return Err(FsError::Io);
        }
        let Some(mut current) = self.volume(path.root()) else {
            return Ok(None);
        };
        let mut spelling = AbsPath::parse(path.root())?;
        self.touched.push(spelling.as_str().to_owned());
        let names: Vec<String> = path.components().map(str::to_owned).collect();
        for (at, part) in names.iter().enumerate() {
            let last = at + 1 == names.len();
            let Some(next) = self.child(current, &name::fold(part)) else {
                return match self.node(current).map(|node| &node.body) {
                    Some(Body::Folder(_)) => Ok(None),
                    _ => Err(FsError::Io),
                };
            };
            let written = match &self.node(current).map(|node| &node.body) {
                Some(Body::Folder(children)) => children
                    .get(&name::fold(part))
                    .map(|(written, _)| written.clone())
                    .unwrap_or_default(),
                _ => part.clone(),
            };
            spelling = spelling.join_component(&written)?;
            self.touched.push(spelling.as_str().to_owned());
            current = next;
            let target = match &self.node(current).map(|node| &node.body) {
                Some(Body::Link(target)) if !last || follow_last => Some(target.clone()),
                _ => None,
            };
            if let Some(target) = target {
                let target = AbsPath::parse(&target)?;
                let Some((node, resolved)) = self.resolve_at(&target, true, depth + 1)? else {
                    return Ok(None);
                };
                current = node;
                spelling = resolved;
            }
        }
        Ok(Some((current, spelling)))
    }

    /// The entry of node `index`.
    pub(super) fn entry(&self, index: usize) -> Option<Entry> {
        let node = self.node(index)?;
        let (kind, size, attributes) = match &node.body {
            Body::File(bytes) => (Kind::File, bytes.len() as u64, 0x20),
            Body::Folder(_) => (Kind::Folder, 0, 0x10),
            Body::Link(_) => (Kind::Link, 0, 0x10 | 0x400),
            Body::Placeholder => (Kind::Placeholder, 0, 0x400),
        };
        Some(Entry {
            kind,
            witness: Witness {
                identity: Identity {
                    volume_serial: node.volume,
                    file_index: index as u64,
                    creation_time: node.created,
                    links: node.links,
                },
                attributes: attributes | u32::from(node.read_only),
                change_time: node.changed,
                size,
            },
        })
    }

    /// Removes the name `folded` from folder `parent`; its node goes with its last link.
    pub(super) fn unlink(&mut self, parent: usize, folded: &str) {
        let removed = self
            .children_mut(parent)
            .and_then(|children| children.remove(folded));
        let now = self.tick();
        if let Some(node) = self.node_mut(parent) {
            node.changed = now;
        }
        if let Some((_, index)) = removed {
            let gone = self.node_mut(index).is_some_and(|node| {
                node.links = node.links.saturating_sub(1);
                node.links == 0
            });
            if gone && let Some(slot) = self.nodes.get_mut(index) {
                *slot = None;
            }
        }
    }

    /// Adds `node` to folder `parent` under `written`; the name must be free.
    pub(super) fn link(
        &mut self,
        parent: usize,
        written: &str,
        node: usize,
    ) -> Result<(), FsError> {
        let now = self.tick();
        let children = self.children_mut(parent).ok_or(FsError::Kind)?;
        let folded = name::fold(written);
        if children.contains_key(&folded) {
            return Err(FsError::Exists);
        }
        children.insert(folded, (written.to_owned(), node));
        if let Some(node) = self.node_mut(parent) {
            node.changed = now;
        }
        Ok(())
    }

    /// Whether folder `index` or any folder inside it is held.
    pub(super) fn held_within(&self, index: usize) -> bool {
        if self.holds.get(&index).is_some_and(|count| *count > 0) {
            return true;
        }
        match self.node(index).map(|node| &node.body) {
            Some(Body::Folder(children)) => {
                children.values().any(|(_, child)| self.held_within(*child))
            }
            _ => false,
        }
    }
}
