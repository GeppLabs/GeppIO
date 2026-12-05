//! A deny set: folders no grant may reach (the data folder, plugin stores, roots already
//! granted, the application's own folder), decided by identity rather than by spelling, so a
//! short name, another case or a second route to the same folder changes nothing.
//!
//! The set keeps the denied *locations* and resolves them each time it is consulted, so a
//! denied folder that does not exist yet is denied once it appears, and one deleted and
//! created again is still denied. A candidate overlaps a denied location when:
//! - the denied folder exists and the candidate is it, lies inside it (its identity is on the
//!   candidate's chain) or contains it (the candidate's identity is on the denied folder's
//!   chain);
//! - the denied folder does not exist yet and the candidate is, or contains, the deepest
//!   folder of its location that exists (where it would appear). A location of which not even
//!   the volume is there overlaps nothing that exists.
//!
//! It fails closed: a location or candidate that cannot be resolved for another reason than
//! being missing is an error, which the caller treats as a refusal.
//!
//! It is consulted when a folder is granted. It does not cover what happens after: a denied
//! folder created later inside a folder already granted, or one moved into it, is not
//! noticed until the next check.
use crate::disk::Disk;
use crate::error::FsError;
use crate::path::AbsPath;
use crate::witness::{Identity, same_object};

/// Denied locations (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DenySet {
    denied: Vec<AbsPath>,
}

/// The identities of the object at `path` and of every folder above it, as the system
/// resolves it (links on the way followed): itself first, the volume's root last.
/// [`FsError::Missing`] when nothing is there.
pub fn chain_of<D: Disk>(disk: &D, path: &AbsPath) -> Result<Vec<Identity>, FsError> {
    let resolved = disk.canonical(path)?;
    resolved
        .ancestors()
        .map(|folder| {
            disk.status(&folder)?
                .map(|entry| entry.witness.identity)
                .ok_or(FsError::Changed)
        })
        .collect()
}

/// The chain of `path`, or of the deepest folder of its location that exists, with whether
/// `path` itself exists; `None` when not even its volume is there (nothing existing can
/// overlap it).
fn existing_chain<D: Disk>(
    disk: &D,
    path: &AbsPath,
) -> Result<Option<(Vec<Identity>, bool)>, FsError> {
    for (depth, place) in path.ancestors().enumerate() {
        match chain_of(disk, &place) {
            Ok(chain) if !chain.is_empty() => return Ok(Some((chain, depth == 0))),
            Ok(_) => return Err(FsError::Missing),
            Err(FsError::Missing) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn holds(chain: &[Identity], identity: &Identity) -> bool {
    chain.iter().any(|link| same_object(link, identity))
}

impl DenySet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Denies the folder at `path`, whether it exists now or not.
    pub fn add(&mut self, path: AbsPath) {
        if !self.denied.contains(&path) {
            self.denied.push(path);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.denied.is_empty()
    }

    /// Whether the object whose identity is `identity` is a denied folder, now.
    pub fn contains<D: Disk>(&self, disk: &D, identity: &Identity) -> Result<bool, FsError> {
        for denied in &self.denied {
            if let Some((chain, true)) = existing_chain(disk, denied)?
                && chain.first().is_some_and(|own| same_object(own, identity))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the folder at `candidate` is a denied folder, lies inside one or contains one,
    /// now (see the module documentation). A candidate that does not exist is an error.
    pub fn overlaps<D: Disk>(&self, disk: &D, candidate: &AbsPath) -> Result<bool, FsError> {
        let candidate = chain_of(disk, candidate)?;
        let own = candidate.first().ok_or(FsError::Missing)?;
        for denied in &self.denied {
            let Some((chain, exists)) = existing_chain(disk, denied)? else {
                continue;
            };
            let Some(place) = chain.first() else {
                return Err(FsError::Missing);
            };
            // The denied folder (or where it would appear) is the candidate or inside it.
            if holds(&chain, own) {
                return Ok(true);
            }
            // The candidate is the denied folder or inside it.
            if exists && holds(&candidate, place) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests;
