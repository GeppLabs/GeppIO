//! The comparison of a change with `HEAD` ([`super`]). What it showed of the file holds for the
//! write after it: a status that nobody asked for, once another program wrote the file, does not
//! have Stage take what nobody saw ([`super::authority`]).
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::limits::{OUTPUT, TEXT};
use geppio_core::git::listing;
use geppio_core::git::status::{self as git_status, WORKING_BASIS};
use geppio_core::git::{GitComparison, GitFailure};

use super::{GitStore, R, Reply, Run, bounded_read, exists, join};
use crate::git_process::Io;

/// The change `id` of the last status in the project at `path`: its file in `HEAD` and as it is
/// saved now.
pub(super) fn compare(
    store: &mut GitStore,
    run: &Run<'_>,
    path: &str,
    id: u64,
    format: ObjectFormat,
) -> R<Reply> {
    let change = store
        .status
        .as_ref()
        .filter(|(r, _)| *r == run.root.id)
        .and_then(|(_, status)| status.change(id).cloned())
        .ok_or_else(GitFailure::stale)?;
    if change.untracked || change.conflict {
        return Err(GitFailure::unsupported());
    }
    let listed = change.previous.as_deref().unwrap_or(&change.name);
    let tree_rows = run.invoke(
        &["ls-tree", "-z", "HEAD", "--", listed],
        OUTPUT,
        Io::default(),
    )?;
    let tree_rows = git_status::decode(&tree_rows)?.to_owned();
    let tree_rows: Vec<&str> = tree_rows.split('\0').filter(|r| !r.is_empty()).collect();
    let mut original = Vec::new();
    if let Some(first) = tree_rows.first() {
        let (_, oid, _) = listing::tree_blob(first, format).ok_or_else(GitFailure::unsupported)?;
        if tree_rows.len() != 1 {
            return Err(GitFailure::unsupported());
        }
        original = run.blob(oid, format)?;
    }
    let working = join(path, &change.name);
    // Read before the file is: one that changes in between is not the one witnessed. Where it
    // cannot be witnessed no action is offered.
    let witness = run.action_witness(path, &change.name).ok();
    let present = exists(&working)?;
    let modified = if present {
        bounded_read(&working, TEXT)?
    } else {
        Vec::new()
    };
    if !present && change.index != 'D' && change.working != 'D' {
        return Err(GitFailure::stale());
    }
    run.check()?;
    let comparison = GitComparison {
        name: change.name,
        original: git_status::text(&original)?,
        modified: git_status::text(&modified)?,
        basis: WORKING_BASIS,
    };
    if let Some(authority) = store.authority.as_mut() {
        let shown = witness.map(|witness| (id, witness));
        authority.compared.extend(shown);
    }
    Ok(Reply::Comparison(comparison))
}

#[cfg(all(test, windows))]
mod tests;
