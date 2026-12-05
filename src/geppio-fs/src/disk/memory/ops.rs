//! [`Disk`] over the in-memory tree, with its fault schedule.
use std::sync::Arc;

use super::tree::{Body, Mode, State};
use super::{MemoryDisk, MemoryHeld, MemoryStaged, Step};
use crate::disk::{Contents, Disk, Entry, Kind, Listed, ListedName, Listing};
use crate::error::FsError;
use crate::name::FileName;
use crate::path::AbsPath;
use crate::witness::{Identity, Witness, same_object};

/// `FILE_ATTRIBUTE_READONLY`.
const READ_ONLY: u32 = 0x1;

/// Records the path of `name` inside a held folder as touched.
fn touch(state: &mut State, parent: &MemoryHeld, name: &FileName) -> Result<(), FsError> {
    let path = parent.path.join(name)?;
    state.touched.push(path.as_str().to_owned());
    Ok(())
}

/// The node and entry of `name` inside folder `folder`.
fn child_entry(state: &State, folder: usize, name: &FileName) -> Option<(usize, Entry)> {
    let node = state.child(folder, &name.folded())?;
    Some((node, state.entry(node)?))
}

/// Whether an existing `target` may be replaced: a writable regular file.
fn replaceable(entry: &Entry) -> Result<(), FsError> {
    if entry.kind != Kind::File || entry.witness.attributes & READ_ONLY != 0 {
        return Err(FsError::Refused);
    }
    Ok(())
}

impl MemoryDisk {
    /// Holds folder `node`, reached at `path` and resolved to `spelling`.
    fn held(
        &self,
        state: &mut State,
        node: usize,
        (path, spelling): (AbsPath, AbsPath),
        identity: Identity,
    ) -> MemoryHeld {
        *state.holds.entry(node).or_insert(0) += 1;
        MemoryHeld {
            state: Arc::clone(&self.state),
            node,
            path,
            spelling,
            identity,
        }
    }
}

impl Disk for MemoryDisk {
    type Held = MemoryHeld;
    type Staged = MemoryStaged;

    fn status(&self, path: &AbsPath) -> Result<Option<Entry>, FsError> {
        let mut state = self.state();
        state.pass(Step::Status)?;
        let found = state.resolve(path, false)?;
        Ok(found.and_then(|(node, _)| state.entry(node)))
    }

    fn canonical(&self, path: &AbsPath) -> Result<AbsPath, FsError> {
        let mut state = self.state();
        state.pass(Step::Canonical)?;
        let found = state.resolve(path, true)?;
        found.map(|(_, spelling)| spelling).ok_or(FsError::Missing)
    }

    fn hold(&self, path: &AbsPath, expected: &Identity) -> Result<MemoryHeld, FsError> {
        let mut state = self.state();
        state.pass(Step::Hold)?;
        let (node, spelling) = state.resolve(path, false)?.ok_or(FsError::Missing)?;
        let entry = state.entry(node).ok_or(FsError::Missing)?;
        entry.plain_folder()?;
        if !same_object(&entry.witness.identity, expected) {
            return Err(FsError::Changed);
        }
        let place = (path.clone(), spelling);
        Ok(self.held(&mut state, node, place, entry.witness.identity))
    }

    fn hold_child(&self, parent: &MemoryHeld, name: &FileName) -> Result<MemoryHeld, FsError> {
        let mut state = self.state();
        state.pass(Step::Hold)?;
        touch(&mut state, parent, name)?;
        let (node, entry) = child_entry(&state, parent.node, name).ok_or(FsError::Missing)?;
        entry.plain_folder()?;
        let place = (parent.path.join(name)?, parent.spelling.join(name)?);
        Ok(self.held(&mut state, node, place, entry.witness.identity))
    }

    fn held_path<'a>(&self, held: &'a MemoryHeld) -> &'a AbsPath {
        &held.path
    }

    fn held_identity(&self, held: &MemoryHeld) -> Identity {
        held.identity
    }

    fn held_name(&self, held: &MemoryHeld) -> Option<String> {
        Some(held.spelling.as_str().to_owned())
    }

    fn held_named(&self, held: &MemoryHeld, name: &str) -> bool {
        crate::name::fold(held.spelling.as_str()) == crate::name::fold(name)
    }

    fn create_folder(&self, parent: &MemoryHeld, name: &FileName) -> Result<(), FsError> {
        let mut state = self.state();
        state.pass(Step::CreateFolder)?;
        state.changing();
        touch(&mut state, parent, name)?;
        if state.child(parent.node, &name.folded()).is_some() {
            return Err(FsError::Exists);
        }
        let volume = state.node(parent.node).map_or(0, |node| node.volume);
        let node = state.add_node(Body::Folder(Default::default()), volume);
        state.link(parent.node, name.as_str(), node)
    }

    fn entry(&self, parent: &MemoryHeld, name: &FileName) -> Result<Option<Entry>, FsError> {
        let mut state = self.state();
        state.pass(Step::Status)?;
        touch(&mut state, parent, name)?;
        Ok(child_entry(&state, parent.node, name).map(|(_, entry)| entry))
    }

    fn read(
        &self,
        parent: &MemoryHeld,
        name: &FileName,
        limit: usize,
    ) -> Result<Option<Contents>, FsError> {
        let mut state = self.state();
        state.pass(Step::Read)?;
        let nth = state.seen.get(&Step::Read).copied().unwrap_or(0);
        touch(&mut state, parent, name)?;
        let Some((node, entry)) = child_entry(&state, parent.node, name) else {
            return Ok(None);
        };
        entry.plain_file()?;
        if entry.witness.size > limit as u64 {
            state.rewrite_after_read(nth, node);
            return Err(FsError::TooLarge);
        }
        let contents = match state.node(node).map(|node| &node.body) {
            Some(Body::File(bytes)) => Contents {
                bytes: bytes.clone(),
                witness: entry.witness,
            },
            _ => return Err(FsError::Kind),
        };
        state.rewrite_after_read(nth, node);
        Ok(Some(contents))
    }

    fn create(
        &self,
        parent: &MemoryHeld,
        name: &FileName,
        bytes: &[u8],
    ) -> Result<MemoryStaged, FsError> {
        let mut state = self.state();
        state.pass(Step::Create)?;
        state.changing();
        touch(&mut state, parent, name)?;
        if state.child(parent.node, &name.folded()).is_some() {
            return Err(FsError::Exists);
        }
        let volume = state.node(parent.node).map_or(0, |node| node.volume);
        let node = state.add_node(Body::File(Vec::new()), volume);
        state.link(parent.node, name.as_str(), node)?;
        let written = match state.gate(Step::Write)? {
            None => bytes.to_vec(),
            // The process ends with half of the bytes written and the file left behind.
            Some(Mode::Kill) => bytes[..bytes.len() / 2].to_vec(),
            Some(Mode::Fail) => {
                state.unlink(parent.node, &name.folded());
                return Err(FsError::Io);
            }
        };
        let now = state.tick();
        if let Some(file) = state.node_mut(node) {
            file.body = Body::File(written);
            file.changed = now;
        }
        if state.killed {
            return Err(FsError::Io);
        }
        match state.gate(Step::Flush)? {
            None => {}
            Some(Mode::Kill) => return Err(FsError::Io),
            Some(Mode::Fail) => {
                state.unlink(parent.node, &name.folded());
                return Err(FsError::Io);
            }
        }
        let witness = state.entry(node).ok_or(FsError::Io)?.witness;
        Ok(MemoryStaged {
            state: Arc::clone(&self.state),
            folder: parent.node,
            node,
            name: name.clone(),
            witness,
            kept: false,
        })
    }

    fn staged_witness(&self, staged: &MemoryStaged) -> Witness {
        staged.witness
    }

    fn replace(
        &self,
        parent: &MemoryHeld,
        staged: &mut MemoryStaged,
        target: &FileName,
    ) -> Result<(), FsError> {
        let mut state = self.state();
        state.changing();
        match state.gate(Step::Replace)? {
            None => {}
            Some(Mode::Fail) => return Err(FsError::Refused),
            Some(Mode::Kill) => return Err(FsError::Io),
        }
        touch(&mut state, parent, target)?;
        if state.child(parent.node, &staged.name.folded()) != Some(staged.node) {
            return Err(FsError::Unconfirmed);
        }
        if let Some((_, existing)) = child_entry(&state, parent.node, target) {
            replaceable(&existing)?;
            state.unlink(parent.node, &target.folded());
        }
        if let Some(children) = state.children_mut(parent.node) {
            children.remove(&staged.name.folded());
        }
        state.link(parent.node, target.as_str(), staged.node)?;
        staged.kept = true;
        Ok(())
    }

    fn keep(&self, parent: &MemoryHeld, mut staged: MemoryStaged) -> Result<Witness, FsError> {
        staged.kept = true;
        let state = self.state();
        if state.killed {
            return Err(FsError::Io);
        }
        match child_entry(&state, parent.node, &staged.name) {
            Some((node, entry)) if node == staged.node && entry.kind == Kind::File => {
                Ok(entry.witness)
            }
            _ => Err(FsError::Unconfirmed),
        }
    }

    fn discard(&self, staged: MemoryStaged) -> bool {
        let (kept, folder, node, folded) = (
            staged.kept,
            staged.folder,
            staged.node,
            staged.name.folded(),
        );
        drop(staged);
        !kept && self.state().child(folder, &folded) != Some(node)
    }

    fn rename(
        &self,
        parent: &MemoryHeld,
        from: &FileName,
        expected: &Witness,
        to: &FileName,
        replace: bool,
    ) -> Result<(), FsError> {
        let mut state = self.state();
        state.pass(Step::Rename)?;
        state.changing();
        touch(&mut state, parent, from)?;
        touch(&mut state, parent, to)?;
        let (node, entry) = child_entry(&state, parent.node, from).ok_or(FsError::Missing)?;
        entry.plain_file()?;
        if entry.witness != *expected {
            return Err(FsError::Changed);
        }
        if let Some((_, existing)) = child_entry(&state, parent.node, to) {
            if !replace {
                return Err(FsError::Exists);
            }
            replaceable(&existing)?;
            state.unlink(parent.node, &to.folded());
        }
        if let Some(children) = state.children_mut(parent.node) {
            children.remove(&from.folded());
        }
        state.link(parent.node, to.as_str(), node)?;
        // A rename moves the file's change time.
        let now = state.tick();
        if let Some(file) = state.node_mut(node) {
            file.changed = now;
        }
        Ok(())
    }

    fn remove(
        &self,
        parent: &MemoryHeld,
        name: &FileName,
        expected: &Witness,
    ) -> Result<(), FsError> {
        let mut state = self.state();
        state.pass(Step::Remove)?;
        state.changing();
        touch(&mut state, parent, name)?;
        let (_, entry) = child_entry(&state, parent.node, name).ok_or(FsError::Missing)?;
        entry.plain_file()?;
        if entry.witness != *expected {
            return Err(FsError::Changed);
        }
        if entry.witness.attributes & READ_ONLY != 0 {
            return Err(FsError::Refused);
        }
        state.unlink(parent.node, &name.folded());
        Ok(())
    }

    fn list<'a>(&'a self, parent: &'a MemoryHeld) -> Result<Listing<'a>, FsError> {
        let mut state = self.state();
        state.pass(Step::List)?;
        state.touched.push(parent.path.as_str().to_owned());
        let listed: Vec<Listed> = match state.node(parent.node).map(|node| &node.body) {
            Some(Body::Folder(children)) => children
                .values()
                .map(|(written, node)| Listed {
                    name: ListedName::Text(written.clone()),
                    kind: state.entry(*node).map_or(Kind::Other, |entry| entry.kind),
                })
                .collect(),
            _ => return Err(FsError::Kind),
        };
        Ok(Box::new(listed.into_iter().map(Ok)))
    }

    fn unique(&self) -> u64 {
        let mut state = self.state();
        state.counter += 1;
        state.counter
    }
}
