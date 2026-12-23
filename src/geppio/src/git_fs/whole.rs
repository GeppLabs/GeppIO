//! Git's answer about the whole project ([`super`]), for the two that ask for it. What is shown
//! takes the first part of an output that passes its bound ([`Limits::output`]) and says that
//! there are more changes. The write takes every row of its one file, and nothing from an
//! output that did not come whole: a rename could be in the part that is missing. It has Git look
//! for new files only when its own file is one: that search goes through every folder of the
//! project, and the rows of the tracked files are the same without it.
//!
//! [`Limits::output`]: super::Limits::output
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::status::{Answer, Keep, parse};
use geppio_core::git::{GitChange, GitError};

use super::refs::Head;
use super::{GitStore, R, Run, STATUS, Worktree};
use crate::git_process::Io;
use crate::git_timing::Phase;

/// After [`STATUS`]: no new files, and no folder is looked into for them. Git takes the last of
/// two such options.
pub(super) const NO_NEW: &str = "--untracked-files=no";

/// The file a write is about.
#[derive(Clone, Copy, Debug)]
pub(super) struct OneFile<'a> {
    pub(super) name: &'a str,
    /// Whether it can be a file that the index does not have, the only one with a row that Git
    /// has to look for.
    pub(super) new: bool,
}

impl Run<'_> {
    /// The changes of the whole project, the `HEAD` they were compared with and whether there
    /// are more.
    pub(super) fn whole(
        &mut self,
        store: &mut GitStore,
        tree: &Worktree,
        format: ObjectFormat,
    ) -> R<(Head, Vec<GitChange>, bool)> {
        let answer = match self.status(None, store, tree, format) {
            // Git fails where `HEAD` leads to nothing it can compare: its own reading says so.
            Err(error) if error.kind == GitError::Unavailable => {
                self.head(&mut store.known, format)?;
                return Err(error);
            }
            other => other?,
        };
        let head = self.told(&mut store.known, (answer.oid, answer.branch), format)?;
        self.timing.mark(Phase::Setup);
        Ok((head, answer.changes, answer.more))
    }

    /// Every row of `file` in the status of the whole project, as its own name or as a
    /// rename's original.
    pub(super) fn rows_of(
        &mut self,
        file: OneFile<'_>,
        store: &mut GitStore,
        tree: &Worktree,
        format: ObjectFormat,
    ) -> R<Vec<GitChange>> {
        Ok(self.status(Some(file), store, tree, format)?.changes)
    }

    /// The status with the working tree's witnesses around it: the rows of `file`, or, without
    /// one, those that are shown. Only what is shown is asked of a part of the output: the two
    /// are chosen together.
    fn status(
        &mut self,
        file: Option<OneFile<'_>>,
        store: &mut GitStore,
        tree: &Worktree,
        format: ObjectFormat,
    ) -> R<Answer> {
        self.verify(tree)?;
        self.timing.mark(Phase::Verify);
        let (output, keep) = match file {
            None => {
                let (output, cut) = self.first_part(&STATUS, self.output)?;
                (output, Keep::First { cut })
            }
            Some(file) => {
                let mut args = STATUS.to_vec();
                args.extend((!file.new).then_some(NO_NEW));
                let output = self.invoke(&args, self.output, Io::default())?;
                (output, Keep::Naming(file.name))
            }
        };
        self.timing.mark(Phase::Status);
        let answer = parse(&output, format, keep, &mut || store.issue())?;
        // The names are the answer's by now, and the witnesses need none of this.
        drop(output);
        self.timing.mark(Phase::Parse);
        self.verify(tree)?;
        self.timing.mark(Phase::Verify);
        Ok(answer)
    }
}
