//! What a watch hears for Git: that a status of the project may say something else by now
//! ([`LeftOut::tells`]). One word for any number of changes. It wakes the interface when it
//! comes, and stays until a status of the whole project begins: a program that goes on writing
//! wakes nothing more.
//!
//! What came or went in a folder is told by its own name. That the folder itself changed the system
//! can say much later, when a program next closes it, and a status opens and closes every folder
//! it lists: heard for Git, that would have a status ask for the next one.

use std::sync::Arc;

use geppio_core::git::left_out::{LeftOut, rules};
use geppio_platform::watch::{Change, What};

/// What was heard since the last status of the whole project began, each more than the one
/// before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Told {
    #[default]
    Nothing,
    /// Something that a status may tell.
    Something,
    /// Rules of what Git ignores, too.
    Rules,
}

impl Told {
    /// This, or what `change` tells beside the folders `left_out`, if that is more. `is_folder`
    /// asks the system about a path: only about one that would count, so of an answer full of
    /// files that changed only about the first.
    pub(super) fn or(
        self,
        change: &Change<'_>,
        left_out: &LeftOut,
        is_folder: impl Fn(&str) -> bool,
    ) -> Self {
        let told = match rules(change.path) {
            true => Self::Rules,
            false => Self::Something,
        };
        let inside = change.what == What::Modified;
        let counts = told > self && left_out.tells(change.path, inside);
        match counts && !(inside && is_folder(change.path)) {
            true => told,
            false => self,
        }
    }
}

/// What the watch of the project's folder knows for Git.
#[derive(Default)]
pub(super) struct Git {
    /// The folders where nothing that happens is told.
    pub(super) left_out: Arc<LeftOut>,
    pub(super) told: Told,
}

#[cfg(test)]
mod tests;
