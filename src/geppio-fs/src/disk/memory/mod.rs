//! An in-memory [`Disk`] for headless tests: folders, files, links (junctions or symbolic
//! links, which name another path), placeholders and hard links on volumes such as `C:\`, with
//! times from a fake clock that ticks on every change, so a change always moves a witness.
//!
//! Faults are scheduled per [`Step`] and occurrence: [`MemoryDisk::fail`] makes that step fail
//! with no effect while the process goes on (its cleanup runs); [`MemoryDisk::kill`] ends the
//! process during that step: a write keeps the first half of its bytes, nothing else changes,
//! every later call fails, and nothing is cleaned up, as after a crash. [`MemoryDisk::revive`]
//! starts the next process on the same disk.
//!
//! Every path an operation resolved is recorded ([`MemoryDisk::touched`]), so a test can prove
//! that a folder was never reached. Names compare by their lowercase mapping, an approximation
//! of the system's case folding. Built for tests only (`test-support`).
mod tree;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tree::{Body, Fault, Mode, State};

use super::Kind;
use crate::error::FsError;
use crate::name::{self, FileName};
use crate::path::AbsPath;
use crate::witness::{Identity, Witness};

/// A step of an operation, for scheduling faults.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Status,
    Canonical,
    Hold,
    CreateFolder,
    /// A new file's creation.
    Create,
    /// Writing a new file's bytes (a kill leaves half of them).
    Write,
    /// Flushing a new file.
    Flush,
    /// Renaming a staged file over its target.
    Replace,
    /// Renaming a file by name.
    Rename,
    Remove,
    Read,
    List,
}

/// The in-memory disk (see the module documentation). Clones share one disk.
#[derive(Clone, Default)]
pub struct MemoryDisk {
    state: Arc<Mutex<State>>,
}

/// A held folder: released when dropped.
pub struct MemoryHeld {
    state: Arc<Mutex<State>>,
    node: usize,
    path: AbsPath,
    /// The path as resolved when it was held (links on the way followed).
    spelling: AbsPath,
    identity: Identity,
}

impl Drop for MemoryHeld {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        if let Some(count) = state.holds.get_mut(&self.node) {
            *count = count.saturating_sub(1);
        }
    }
}

/// A staged file: deleted when dropped unless kept or replaced, or the process ended.
pub struct MemoryStaged {
    state: Arc<Mutex<State>>,
    folder: usize,
    node: usize,
    name: FileName,
    witness: Witness,
    kept: bool,
}

impl Drop for MemoryStaged {
    fn drop(&mut self) {
        if !self.kept {
            let mut state = lock(&self.state);
            if !state.killed && state.child(self.folder, &self.name.folded()) == Some(self.node) {
                state.unlink(self.folder, &self.name.folded());
            }
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MemoryDisk {
    /// An empty disk with the volume `C:\`.
    pub fn new() -> Self {
        let disk = Self::default();
        disk.add_volume(r"C:\");
        disk
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Adds a volume root (`D:\`, `\\server\share`); each volume has its own serial number.
    pub fn add_volume(&self, root: &str) {
        let mut state = self.state();
        let serial = u32::try_from(state.volumes.len() + 1).unwrap_or(u32::MAX);
        let node = state.add_node(Body::Folder(Default::default()), serial);
        state.volumes.push((root.to_owned(), node));
    }

    /// Creates the folder at `path` and any missing folder above it (setup; no fault, nothing
    /// recorded).
    pub fn add_folders(&self, path: &str) -> Result<(), FsError> {
        let path = AbsPath::parse(path)?;
        let mut state = self.state();
        let mark = state.touched.len();
        let root = state.resolve(&AbsPath::parse(path.root())?, true);
        state.touched.truncate(mark);
        let (mut current, _) = root?.ok_or(FsError::Missing)?;
        for part in path.components() {
            current = match state.child(current, &name::fold(part)) {
                Some(next) => {
                    let follow = state.entry(next).map(|entry| entry.kind);
                    if follow == Some(Kind::Folder) {
                        next
                    } else {
                        return Err(FsError::Kind);
                    }
                }
                None => {
                    let volume = state.node(current).map_or(0, |node| node.volume);
                    let node = state.add_node(Body::Folder(Default::default()), volume);
                    state.link(current, part, node)?;
                    node
                }
            };
        }
        Ok(())
    }

    /// The folder holding `path` (resolved, links followed) and the last name. Setup and
    /// inspection leave the record of touched paths as they found it.
    fn place(&self, state: &mut State, path: &str) -> Result<(usize, String), FsError> {
        let path = AbsPath::parse(path)?;
        let parent = path.parent().ok_or(FsError::Path)?;
        let name = path.name().ok_or(FsError::Path)?.to_owned();
        let mark = state.touched.len();
        let found = state.resolve(&parent, true);
        state.touched.truncate(mark);
        let (folder, _) = found?.ok_or(FsError::Missing)?;
        Ok((folder, name))
    }

    fn add(&self, path: &str, body: Body) -> Result<(), FsError> {
        let mut state = self.state();
        let (folder, name) = self.place(&mut state, path)?;
        let volume = state.node(folder).map_or(0, |node| node.volume);
        let node = state.add_node(body, volume);
        state.link(folder, &name, node)
    }

    /// Creates the file `path` (setup).
    pub fn add_file(&self, path: &str, bytes: &[u8]) -> Result<(), FsError> {
        self.add(path, Body::File(bytes.to_vec()))
    }

    /// Creates a link at `path` naming `target` (a junction or a symbolic link).
    pub fn add_link(&self, path: &str, target: &str) -> Result<(), FsError> {
        AbsPath::parse(target)?;
        self.add(path, Body::Link(target.to_owned()))
    }

    /// Creates a placeholder (a reparse point that is not a link) at `path`.
    pub fn add_placeholder(&self, path: &str) -> Result<(), FsError> {
        self.add(path, Body::Placeholder)
    }

    /// Gives the file at `existing` a second name, `path`.
    pub fn add_hard_link(&self, existing: &str, path: &str) -> Result<(), FsError> {
        let mut state = self.state();
        let (folder, name) = self.place(&mut state, existing)?;
        let node = state
            .child(folder, &name::fold(&name))
            .ok_or(FsError::Missing)?;
        let (target, new) = self.place(&mut state, path)?;
        state.link(target, &new, node)?;
        if let Some(node) = state.node_mut(node) {
            node.links += 1;
        }
        Ok(())
    }

    /// Marks the file at `path` read-only or writable.
    pub fn set_read_only(&self, path: &str, read_only: bool) -> Result<(), FsError> {
        let mut state = self.state();
        let (folder, name) = self.place(&mut state, path)?;
        let node = state
            .child(folder, &name::fold(&name))
            .ok_or(FsError::Missing)?;
        let node = state.node_mut(node).ok_or(FsError::Missing)?;
        node.read_only = read_only;
        Ok(())
    }

    /// Another writer replaces the content of the file at `path` (its witness moves).
    pub fn write_file(&self, path: &str, bytes: &[u8]) -> Result<(), FsError> {
        let mut state = self.state();
        let (folder, name) = self.place(&mut state, path)?;
        let Some(node) = state.child(folder, &name::fold(&name)) else {
            drop(state);
            return self.add_file(path, bytes);
        };
        let now = state.tick();
        let node = state.node_mut(node).ok_or(FsError::Missing)?;
        node.body = Body::File(bytes.to_vec());
        node.changed = now;
        Ok(())
    }

    /// Another process removes the name `path` (a folder with everything in it); refused, as
    /// by the system, while that folder or one inside it is held.
    pub fn remove_entry(&self, path: &str) -> Result<(), FsError> {
        let mut state = self.state();
        let (folder, name) = self.place(&mut state, path)?;
        let folded = name::fold(&name);
        let node = state.child(folder, &folded).ok_or(FsError::Missing)?;
        if state.held_within(node) {
            return Err(FsError::Refused);
        }
        state.unlink(folder, &folded);
        Ok(())
    }

    /// Another process renames `from` to `to` (refused while held, like a removal).
    pub fn rename_entry(&self, from: &str, to: &str) -> Result<(), FsError> {
        let mut state = self.state();
        let (folder, name) = self.place(&mut state, from)?;
        let folded = name::fold(&name);
        let node = state.child(folder, &folded).ok_or(FsError::Missing)?;
        if state.held_within(node) {
            return Err(FsError::Refused);
        }
        let (target, new) = self.place(&mut state, to)?;
        state.link(target, &new, node)?;
        if let Some(children) = state.children_mut(folder) {
            children.remove(&folded);
        }
        Ok(())
    }

    /// The content of the file at `path`, as itself.
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        let mut state = self.state();
        let (folder, name) = self.place(&mut state, path).ok()?;
        let node = state.child(folder, &name::fold(&name))?;
        match &state.node(node)?.body {
            Body::File(bytes) => Some(bytes.clone()),
            _ => None,
        }
    }

    /// Whether anything is at `path`, as itself.
    pub fn exists(&self, path: &str) -> bool {
        let mut state = self.state();
        self.place(&mut state, path)
            .ok()
            .is_some_and(|(folder, name)| state.child(folder, &name::fold(&name)).is_some())
    }

    /// The names in the folder at `path`, as written, in folded order.
    pub fn names(&self, path: &str) -> Vec<String> {
        let mut state = self.state();
        let Ok(path) = AbsPath::parse(path) else {
            return Vec::new();
        };
        let mark = state.touched.len();
        let folder = state.resolve(&path, true).ok().flatten();
        state.touched.truncate(mark);
        match folder.and_then(|(node, _)| state.node(node).map(|node| &node.body)) {
            Some(Body::Folder(children)) => children.values().map(|(n, _)| n.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// Every path the operations resolved since the last [`MemoryDisk::forget_touched`].
    pub fn touched(&self) -> Vec<String> {
        self.state().touched.clone()
    }

    pub fn forget_touched(&self) {
        self.state().touched.clear();
    }

    /// The `nth` occurrence (from 1) of `step` fails with no effect.
    pub fn fail(&self, step: Step, nth: u32) {
        self.state().faults.push(Fault {
            step,
            nth,
            mode: Mode::Fail,
        });
    }

    /// The process ends during the `nth` occurrence (from 1) of `step`.
    pub fn kill(&self, step: Step, nth: u32) {
        self.state().faults.push(Fault {
            step,
            nth,
            mode: Mode::Kill,
        });
    }

    /// Right after the `nth` read (from 1) of a file, another writer replaces that file's
    /// bytes with `bytes`: the read returns the old content and witness (or refuses the file
    /// for its size), which no longer match the file.
    pub fn rewrite_after_read(&self, nth: u32, bytes: &[u8]) {
        self.state().rewrites.push((nth, bytes.to_vec()));
    }

    /// Whether a scheduled kill ended the process.
    pub fn killed(&self) -> bool {
        self.state().killed
    }

    /// The name of the thread of each step that changed the disk, in order.
    pub fn writers(&self) -> Vec<String> {
        self.state().writers.clone()
    }

    /// How many times `step` ran since the last revival.
    pub fn count(&self, step: Step) -> u32 {
        self.state().seen.get(&step).copied().unwrap_or(0)
    }

    /// The next process on the same disk: no fault scheduled, nothing held, counts at zero.
    pub fn revive(&self) {
        let mut state = self.state();
        state.killed = false;
        state.faults.clear();
        state.rewrites.clear();
        state.seen.clear();
        state.holds.clear();
    }
}

mod ops;
#[cfg(test)]
mod tests;
