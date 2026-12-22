//! What a status snapshot authorizes ([`super`]): Stage and Unstage start from one of its rows,
//! and only while the metadata and that row's file are the ones witnessed for it.
use std::collections::HashMap;

use geppio_core::git::GitChange;
use geppio_core::git::sha::{Sha256, hex};
use geppio_fs::path::native as paths;

use super::base::RULES;
use super::{NOT_ORDINARY, OUT_OF_BOUNDS, R, Run, file_witness, join};

/// The metadata witness of the last whole status and each eligible change's file witness, by
/// the change's token.
#[derive(Clone, Debug)]
pub(super) struct Authority {
    pub(super) metadata: String,
    pub(super) files: HashMap<u64, String>,
}

impl Run<'_> {
    /// `actionWitness`: the selected file and every `.gitignore`/`.gitattributes` on its way.
    pub(super) fn action_witness(&self, root: &str, name: &str) -> R<String> {
        self.check()?;
        let mut hash = Sha256::new();
        hash.update(file_witness(&join(root, name))?.as_bytes());
        let parts: Vec<&str> = name.split('/').collect();
        let mut directory = root.to_owned();
        for component in std::iter::once("").chain(parts[..parts.len() - 1].iter().copied()) {
            self.check()?;
            if !component.is_empty() {
                directory = paths::join(&directory, component);
            }
            for rule in RULES {
                self.check()?;
                hash.update(rule.as_bytes())
                    .update(b":")
                    .update(file_witness(&paths::join(&directory, rule))?.as_bytes());
            }
        }
        Ok(hex(&hash.finish()))
    }

    /// Decides which action each of `changes`, just read, allows in the project at `root`, and
    /// gives the witnesses of those that allow one; `ordinary`: the index is one the write
    /// accepts.
    pub(super) fn authorize<'a>(
        &self,
        root: &str,
        ordinary: bool,
        changes: impl Iterator<Item = &'a mut GitChange>,
    ) -> R<HashMap<u64, String>> {
        let mut witnesses = HashMap::new();
        for change in changes {
            self.check()?;
            let columns = [change.index, change.working];
            let eligible = ordinary
                && !change.conflict
                && change.previous.is_none()
                && columns
                    .iter()
                    .all(|c| matches!(c, ' ' | 'M' | 'A' | 'D' | '?'));
            if eligible {
                match self.action_witness(root, &change.name) {
                    Ok(witness) => {
                        witnesses.insert(change.id, witness);
                        change.stage = change.untracked || change.working != ' ';
                        change.unstage = !change.untracked && change.index != ' ';
                    }
                    // A refusal here only withholds the action; a stale
                    // or expired operation fails at the checks that follow.
                    Err(_) => change.action_reason = Some(OUT_OF_BOUNDS),
                }
            } else {
                change.action_reason = Some(NOT_ORDINARY);
            }
        }
        Ok(witnesses)
    }
}
