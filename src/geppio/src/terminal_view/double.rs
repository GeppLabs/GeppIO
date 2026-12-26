//! Tests: what stands in the place of the shell. None starts: the folder where it would have is
//! noted, with what the person would read of it.
use std::path::PathBuf;
use std::sync::Arc;

use super::launch::Launch;
use super::{Phase, Terminal};
use crate::i18n::Msg;
use crate::signal::Signal;

#[derive(Default)]
pub(crate) struct Double {
    /// What a start waits for each time before it resolves the shell and the folder.
    pub(crate) gate: Option<Arc<Signal>>,
    /// Where the shells would have started, in order, and what is said of each folder.
    pub(crate) started: Vec<(PathBuf, Option<Msg>)>,
}

impl Terminal {
    /// Takes the place of the start of a shell: always.
    pub(super) fn doubled(&mut self, launch: &Launch) -> bool {
        let directory = PathBuf::from(&launch.directory);
        self.double.started.push((directory, launch.note));
        self.state.phase = Phase::Running;
        true
    }
}
