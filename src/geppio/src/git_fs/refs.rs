//! The references of a private copy ([`super`]), in files or in `reftable`: the copy of
//! `reftable/`, and `HEAD`'s branch and commit as Git reads them in the copy.
use std::collections::HashSet;

use geppio_core::git::format::ObjectFormat;
use geppio_core::git::limits::OUTPUT;
use geppio_core::git::listing;
use geppio_core::git::status as git_status;
use geppio_core::git::{GitError, GitFailure, GitReason};
use geppio_fs::name as names;
use geppio_fs::path::native as paths;

use super::known::Known;
use super::{R, Run, exists, list, lstat, make_dir, settled};
use crate::git_process::Io;

/// What Git reads `HEAD` as in the private copy: the branch's reference (`None` when
/// detached) and its commit (`None` on an unborn branch), never both missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Head {
    pub(super) reference: Option<String>,
    pub(super) oid: Option<String>,
}

impl Head {
    /// The branch's name, or the detached commit's first 12 digits, and whether it is detached.
    pub(super) fn shown(&self) -> (String, bool) {
        match (&self.reference, &self.oid) {
            (Some(reference), _) => (reference["refs/heads/".len()..].to_owned(), false),
            (None, oid) => (oid.as_deref().map_or("", |o| &o[..12]).to_owned(), true),
        }
    }

    /// The text of a `HEAD` that Git reads as this one where no reference exists: the commit's
    /// name, or the unborn branch.
    pub(super) fn file(&self) -> Option<String> {
        match (&self.oid, &self.reference) {
            (Some(oid), _) => Some(format!("{oid}\n")),
            (None, Some(reference)) => Some(format!("ref: {reference}\n")),
            (None, None) => None,
        }
    }
}

/// What the history's witness covers in the original metadata: `HEAD`, and the references in
/// files (`refs/`, `packed-refs`) or in `reftable/`, by identity and content.
pub(super) const REFERENCES: [&str; 4] = ["HEAD", "packed-refs", "refs", "reftable"];

impl Run<'_> {
    /// The private copy's `HEAD` as Git reads it, in either ref storage: the branch
    /// `symbolic-ref` prints (none when detached) and the commit `rev-parse` peels it to
    /// (`HEAD^{commit}`), each printed name checked ([`listing::branch`],
    /// [`listing::object`]). A reference Git cannot read (one of the other format, a missing
    /// table) fails the run; a detached `HEAD` without a commit is an empty reference store
    /// (where Git would list every file as added) or names a tree or a file; a branch without
    /// a commit is unborn only when `show-ref --exists` finds its reference missing (exit code
    /// 2) and Git's full listing of the references does not hold it either ([`Run::listed`]).
    /// Anything else refuses as metadata. `packed-refs` is checked by its layout beforehand
    /// ([`listing::packed_refs`]). That the object is a commit is kept with the object folder it
    /// was read from.
    pub(super) fn head(&self, known: &mut Known, format: ObjectFormat) -> R<Head> {
        let refused = || GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        let read = |args: &[&str], none: i32| match self.query(args, none) {
            Err(e) if e.kind == GitError::Unavailable => Err(refused()),
            other => other,
        };
        let reference = read(&["symbolic-ref", "-q", "HEAD"], 1)?
            .map(|printed| listing::branch(&printed))
            .transpose()
            .map_err(|_| refused())?;
        let oid = read(&["rev-parse", "--verify", "-q", "HEAD^{commit}"], 1)?
            .map(|printed| listing::object(&printed, format))
            .transpose()
            .map_err(|_| refused())?;
        match (&reference, &oid) {
            (None, None) => return Err(refused()),
            (Some(reference), None)
                if read(&["show-ref", "--exists", reference], 2)?.is_some()
                    || self.listed(reference)? =>
            {
                return Err(refused());
            }
            _ => {}
        }
        known.commit = self.objects.clone().zip(oid.clone());
        Ok(Head { reference, oid })
    }

    /// The `HEAD` that a status compared the project with, as it told it: the commit `oid` and
    /// the branch, each `None` where it told none or not for certain
    /// ([`git_status::Answer`]). It stands as told where it names a branch and an object that
    /// [`Run::head`] found to be a commit before, in the same object folder: a status does not
    /// say what its object is, and takes the branch of an unreadable reference for one without a
    /// commit. Anything else is read again as `head` does, and refuses unless both have a commit
    /// or none, and no two branches are named.
    pub(super) fn told(
        &self,
        known: &mut Known,
        (oid, branch): (Option<String>, Option<String>),
        format: ObjectFormat,
    ) -> R<Head> {
        let commit = known.commit.as_ref();
        let read = commit.is_some_and(|(folder, commit)| {
            Some(folder) == self.objects.as_ref() && Some(commit) == oid.as_ref()
        });
        if branch.is_some() && read {
            return Ok(Head {
                reference: branch,
                oid,
            });
        }
        let head = self.head(known, format)?;
        if head.oid.is_some() != oid.is_some() || (branch.is_some() && branch != head.reference) {
            return Err(GitFailure::with(GitError::Unsupported, GitReason::Metadata));
        }
        Ok(head)
    }

    /// Whether Git's full listing of the private copy's references (`for-each-ref`, which
    /// reads every record instead of looking one up) holds `reference`. A failed run or a
    /// listing past the output cap refuses as metadata.
    fn listed(&self, reference: &str) -> R<bool> {
        let refused = GitFailure::with(GitError::Unsupported, GitReason::Metadata);
        #[cfg(test)]
        if super::QUERY_NONE.with(|q| q.borrow().contains(&"for-each-ref")) {
            return Ok(false);
        }
        let args = ["for-each-ref", "--format=%(refname)"];
        let listing = match self.invoke(&args, OUTPUT, Io::default()) {
            Err(e) if matches!(e.kind, GitError::Unavailable | GitError::Limit) => {
                return Err(refused);
            }
            other => other?,
        };
        let listing = git_status::decode(&listing).map_err(|_| refused)?;
        Ok(listing.split('\n').any(|name| name == reference))
    }

    /// The private copy of `reftable/`: `tables.list` and exactly the tables it names
    /// ([`listing::tables`]), plain single-link files within the metadata budget, the list
    /// unchanged meanwhile; every other entry is left out. A lock file (a write in progress)
    /// or a named table that is missing (a compaction since the list was read) makes the run
    /// stale.
    pub(super) fn reftable(&mut self, git: &str, shadow: &str, bytes: &mut usize) -> R<()> {
        let source = paths::join(git, "reftable");
        let target = paths::join(shadow, "reftable");
        if !exists(&source)? {
            return Err(GitFailure::unsupported());
        }
        settled(&source, |_| self.tables(&source, &target, bytes))
    }

    fn tables(&mut self, source: &str, target: &str, bytes: &mut usize) -> R<()> {
        let mut present = HashSet::new();
        for raw in list(source)? {
            self.check()?;
            self.nodes += 1;
            if self.nodes > self.limit {
                return Err(GitFailure::limit());
            }
            let raw = raw?;
            let Some(name) = raw.as_str().filter(|n| names::shown(n).is_ok()) else {
                return Err(GitFailure::unsupported());
            };
            if name.to_ascii_lowercase().ends_with(".lock") {
                return Err(GitFailure::stale());
            }
            present.insert(name.to_owned());
        }
        if !present.contains("tables.list") {
            return Err(GitFailure::unsupported());
        }
        make_dir(target)?;
        let list_path = paths::join(source, "tables.list");
        let before = lstat(&list_path)?;
        let named = self.copy_file(
            &list_path,
            before,
            &paths::join(target, "tables.list"),
            bytes,
        )?;
        // A list naming more tables than the folder holds names one that is gone.
        if named.iter().filter(|b| **b == b'\n').count() > present.len() {
            return Err(GitFailure::stale());
        }
        for table in listing::tables(&named)? {
            self.check()?;
            let path = paths::join(source, table);
            let destination = paths::join(target, table);
            let copied = if present.contains(table) {
                lstat(&path).and_then(|meta| self.copy_file(&path, meta, &destination, bytes))
            } else {
                Err(GitFailure::stale())
            };
            // A table gone since the list was read: a compaction ran meanwhile.
            if let Err(error) = copied {
                return Err(if exists(&path)? {
                    error
                } else {
                    GitFailure::stale()
                });
            }
        }
        if lstat(&list_path)? != before {
            return Err(GitFailure::stale());
        }
        Ok(())
    }
}
