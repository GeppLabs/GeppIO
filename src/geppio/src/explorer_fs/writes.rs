//! The Explorer's three writes on the disk ([`write`]): an empty file by exclusive creation
//! (`create_new`), a folder by non-recursive `create_dir`, and a file rename by
//! [`geppio_platform::rename_no_replace`]; each one inside the selected folder, after the
//! grant revalidated the folder's (and the renamed file's) identity chain, and verified
//! afterwards. Nothing is deleted, and an unverified outcome is reported, never rolled back.
//!
//! The folder is listed before the write when the listing the grant holds may not be what the
//! folder holds now ([`check`]), and after it, by the session, when the grant cannot tell what
//! the folder holds then. A name that is taken is refused with the listing that shows what has
//! it: the one held, or a new one when only the system found the name taken. Any other refusal
//! gives the listing its checks made, if they made one ([`Receipt::after_checks`]).
use geppio_core::explorer::{
    Authorized, DirectoryStore, ExplorerError, Mutation, MutationTarget, NodeId, Receipt,
    WriteRefusal, store, write,
};
use geppio_core::host::Expect;
use geppio_fs::name as names;
use geppio_platform::RenameOutcome;

use crate::explorer_listing::Listing;
use crate::host_fs::{self, HostFs, frozen_identity, identity_text, verbatim};

/// The operating-system refusals that prove nothing was written.
fn known_refusal(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        error.kind(),
        AlreadyExists
            | PermissionDenied
            | NotFound
            | NotADirectory
            | IsADirectory
            | ReadOnlyFilesystem
            | InvalidFilename
            | InvalidInput
    )
}

/// One create-file,
/// create-directory or rename-file through the grant, with its checks and
/// receipts. A destination or parent that an open document is bound to (`bound`, lowercased
/// paths) refuses with [`write::BOUND`]. A bound rename source is allowed:
/// the rename goes ahead and `moved` receives the old and new
/// paths once it is confirmed, so the document follows. The rename is the platform's
/// non-replacing handle rename. A listing of the receiving folder before the write goes in the
/// operation's pages (`listing`) and the checks obey its stop, so Stop and the window's close
/// end them, before anything is written.
pub fn write(
    store: &mut DirectoryStore,
    operation: Mutation,
    root: NodeId,
    node: NodeId,
    name: &str,
    (bound, remembered, listing): (&[String], &[String], &Listing),
    moved: &mut Option<(String, String)>,
) -> Receipt {
    if names::created(name).is_err() {
        return Receipt::refused(write::INVALID);
    }
    let target = match store.mutation_target(root, node, operation, name) {
        Ok(target) => target,
        Err(error) => return Receipt::refused(error.text()),
    };
    let held = |store: &DirectoryStore| store.listing(target.root, target.parent_id);
    let before = held(store);
    // Set once a write may have happened: every later failure is unconfirmed, never
    // rolled back.
    let mut possible = false;
    let context = (bound, remembered, moved, listing);
    let receipt = match attempt(store, &target, context, &mut possible) {
        Ok(receipt) => receipt,
        Err(_) if possible => Receipt::unconfirmed(),
        Err(error) => Receipt::refused(error.text()),
    };
    receipt.after_checks(before.as_ref(), held(store))
}

/// A write's context: the bound and the remembered paths, where a confirmed rename of a bound
/// file goes, and the operation's listings.
type Context<'a> = (
    &'a [String],
    &'a [String],
    &'a mut Option<(String, String)>,
    &'a Listing,
);

/// The refusal of a name that the listing held for the folder has: with that listing, which
/// may be newer than the one shown.
fn taken(store: &DirectoryStore, target: &MutationTarget) -> Receipt {
    Receipt::collision(store.listing(target.root, target.parent_id))
}

/// The refusal of a name that the system found taken and the listing held does not have: with
/// a new one, when the folder can be listed.
fn found_taken(store: &mut DirectoryStore, target: &MutationTarget, listing: &Listing) -> Receipt {
    let listed = listing.list(store, target.root, target.parent_id);
    Receipt::collision(listed.ok())
}

/// The checks before a write ([`DirectoryStore::authorize`]), which a stop of the operation
/// ends. The folder is listed before them unless the listing held is still what the folder holds
/// ([`DirectoryStore::current`]). A row whose file is gone, which the folder's time did not tell,
/// does not keep its name taken: the folder is then listed, once.
fn check(
    store: &mut DirectoryStore,
    target: &MutationTarget,
    listing: &Listing,
) -> Result<Authorized, WriteRefusal> {
    let current = store.current(target, &mut listing.fs(None));
    if !current {
        listing.list(store, target.root, target.parent_id)?;
    }
    let checked = store.authorize(target, &mut listing.fs(None));
    let gone = || matches!(host_fs::status(&target.destination), Ok(None));
    if current && checked == Err(WriteRefusal::Exists) && gone() {
        listing.list(store, target.root, target.parent_id)?;
        return store.authorize(target, &mut listing.fs(None));
    }
    checked
}

/// Where a test does what another program may, between the checks and the write that is about
/// to make `path` (nothing outside tests).
fn before_write(path: &str) {
    #[cfg(test)]
    if let Some(run) = BEFORE_WRITE.with(std::cell::RefCell::take) {
        run(path);
    }
    #[cfg(not(test))]
    let _ = path;
}

#[cfg(test)]
thread_local! {
    /// Test-only: what [`before_write`] runs, once, before the next write on this thread.
    static BEFORE_WRITE: std::cell::RefCell<Option<crate::document_fs::Meanwhile>> =
        const { std::cell::RefCell::new(None) };
}

/// Before the next write on this thread, `run` does what another program may, with the path the
/// write is about to make.
#[cfg(all(test, windows))]
pub(super) fn run_before_write(run: impl FnOnce(&str) + 'static) {
    BEFORE_WRITE.set(Some(Box::new(run)));
}

fn attempt(
    store: &mut DirectoryStore,
    target: &MutationTarget,
    (bound, remembered, moved, listing): Context<'_>,
    possible: &mut bool,
) -> Result<Receipt, ExplorerError> {
    let fs = &mut HostFs;
    let operation = target.operation;
    let is_bound = |path: &str| {
        let path = path.to_lowercase();
        bound.contains(&path)
    };
    let is_remembered = |path: &str| remembered.contains(&path.to_lowercase());
    let binding = target.source.as_ref().is_some_and(|s| is_bound(&s.path));
    if is_bound(&target.parent)
        || is_bound(&target.destination)
        || is_remembered(&target.parent)
        || is_remembered(&target.destination)
        || target
            .source
            .as_ref()
            .is_some_and(|s| is_remembered(&s.path))
        || (binding && operation != Mutation::RenameFile)
    {
        return Ok(Receipt::refused(write::BOUND));
    }
    let authorized = match check(store, target, listing) {
        Ok(authorized) => authorized,
        Err(WriteRefusal::Exists) => return Ok(taken(store, target)),
        Err(WriteRefusal::Explorer(error)) => return Err(error),
    };
    let destination = verbatim(&target.destination)?;
    // The receiving folder is held open, as the identity the grant froze for it, through
    // the write: it cannot be renamed, moved or replaced meanwhile. Creation still names
    // the destination by path (Win32 has no handle-relative create without the native API).
    let parent_identity = frozen_identity(&target.parent_chain).ok_or(ExplorerError::Stale)?;
    let pin = geppio_platform::pin_folder(&verbatim(&target.parent)?, parent_identity);
    if pin.is_none() && operation != Mutation::RenameFile {
        return Err(ExplorerError::Stale);
    }
    before_write(&target.destination);
    // Right after each write, before anything else, the folder's change time is read: what the
    // folder then holds is what was listed and what the write made.
    let (chain, written) = match operation {
        Mutation::RenameFile => {
            let source = target.source.clone().ok_or(ExplorerError::Invalid)?;
            let expected = frozen_identity(&source.chain).ok_or(ExplorerError::Stale)?;
            let from = verbatim(&source.path)?;
            // Authorize once more right before the rename is submitted.
            let authorized = match store.authorize(target, &mut listing.fs(None)) {
                Ok(authorized) => authorized,
                Err(WriteRefusal::Exists) => return Ok(taken(store, target)),
                Err(WriteRefusal::Explorer(ExplorerError::Canceled)) => {
                    return Ok(Receipt::refused(ExplorerError::Canceled.text()));
                }
                Err(WriteRefusal::Explorer(_)) => {
                    return Ok(Receipt::refused(write::RENAME_DENIED));
                }
            };
            // The folder the grant authorized, held as itself; the new name resolves
            // against it.
            let Some(pin) = pin else {
                return Ok(Receipt::refused(write::RENAME_DENIED));
            };
            *possible = true;
            let renamed = geppio_platform::rename_no_replace(&pin, &from, &target.name, expected);
            let written = match renamed {
                RenameOutcome::Moved => authorized.written(target, fs),
                RenameOutcome::Exists => return Ok(found_taken(store, target, listing)),
                RenameOutcome::Denied => return Ok(Receipt::refused(write::RENAME_DENIED)),
                RenameOutcome::Unknown => return Ok(Receipt::unconfirmed()),
            };
            crate::document_fs::after_rename(&target.destination);
            (source.chain, written)
        }
        Mutation::CreateFile => {
            // Exclusive creation is the collision guarantee.
            let file = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)
            {
                Ok(file) => file,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Ok(found_taken(store, target, listing));
                }
                Err(e) if known_refusal(&e) => return Ok(Receipt::refused(write::REFUSED)),
                Err(_) => return Ok(Receipt::unconfirmed()),
            };
            *possible = true;
            let id = geppio_platform::handle_identity(&file);
            let meta = file.metadata().ok();
            drop(file);
            let written = authorized.written(target, fs);
            match (id, meta) {
                (Some(id), Some(meta)) if meta.is_file() && id.links == 1 && meta.len() == 0 => {
                    let chain = format!("{}/{}", identity_text(id), target.parent_chain);
                    (chain, written)
                }
                _ => return Ok(Receipt::unconfirmed()),
            }
        }
        Mutation::CreateDirectory => {
            // Non-recursive: a missing parent is a refusal, never created.
            match std::fs::create_dir(&destination) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Ok(found_taken(store, target, listing));
                }
                Err(e) if known_refusal(&e) => return Ok(Receipt::refused(write::REFUSED)),
                Err(_) => return Ok(Receipt::unconfirmed()),
            }
            *possible = true;
            let written = authorized.written(target, fs);
            let found = store::inspect(&target.destination, Expect::Directory, fs)?;
            (found.chain, written)
        }
    };
    store.verify_parent(target, fs)?;
    let expect = if operation == Mutation::CreateDirectory {
        Expect::Directory
    } else {
        Expect::File
    };
    let last = store::inspect(&target.destination, expect, fs)?;
    let confirmed = match operation {
        // The new name may give the file another creation time: `chain` is what it was before.
        Mutation::RenameFile => target.renamed_to(&last.chain),
        _ => chain == last.chain && chain.ends_with(&format!("/{}", target.parent_chain)),
    };
    if !confirmed {
        return Ok(Receipt::unconfirmed());
    }
    if let Some(source) = &target.source {
        match std::fs::symlink_metadata(verbatim(&source.path)?) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Ok(Receipt::unconfirmed()),
        }
    }
    if operation == Mutation::CreateFile {
        let meta = std::fs::symlink_metadata(&destination).ok();
        let id = geppio_platform::file_identity(&destination);
        let same = match (meta, id) {
            (Some(meta), Some(id)) => {
                meta.is_file()
                    && !meta.file_type().is_symlink()
                    && id.links == 1
                    && meta.len() == 0
                    && last.chain == format!("{}/{}", identity_text(id), target.parent_chain)
            }
            _ => false,
        };
        if !same {
            return Ok(Receipt::unconfirmed());
        }
    }
    if binding && let Some(source) = &target.source {
        *moved = Some((source.path.clone(), target.destination.clone()));
    }
    // Confirmed: what the write made joins the grant, whose listing is proven when nothing else
    // happened in the folder.
    let made = store.register(target, &last.chain, written, fs);
    Ok(Receipt::registered(operation, made))
}
