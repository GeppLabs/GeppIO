//! What a status snapshot authorizes ([`super`]): Stage and Unstage start from one of its rows,
//! and only while the metadata and that row's file are the ones witnessed for it.
use std::collections::{BTreeMap, HashMap};

use geppio_core::git::names::{Found, Names};
use geppio_core::git::sha::{Sha256, hex};
use geppio_core::git::{GitChange, GitError, GitFailure};
use geppio_fs::path::native as paths;

use super::walk::{Folder, Rule, Worktree, path_of};
use super::{GitStore, R, Run, exists, join, settled};
use crate::i18n::Msg;

/// Why a change cannot be staged or unstaged: its file, the index or its kind.
pub(super) const OUT_OF_BOUNDS: Msg = Msg::GitStageOutOfBounds;
pub(super) const NOT_ORDINARY: Msg = Msg::GitStageNotOrdinary;
/// The index has the file, or a folder it is in, under another spelling, or a file in place of a
/// folder or the reverse ([`Found::Otherwise`]).
pub(super) const OTHER_SPELLING: Msg = Msg::GitStageOtherSpelling;

/// The metadata witness of the last whole status and each eligible change's file witness, by
/// the change's token.
#[derive(Clone, Debug)]
pub(super) struct Authority {
    pub(super) metadata: String,
    pub(super) files: HashMap<u64, String>,
    /// The witness of each file whose comparison was shown since Git was asked about it
    /// ([`GitStore::asked`]), as it was then. A status that nobody asked for renews the others
    /// alone.
    pub(super) compared: HashMap<u64, String>,
}

impl Authority {
    /// Whether the file of the change `id`, whose witness is `now`, is the one that the status
    /// left and, where one was shown, that the comparison did.
    pub(super) fn holds(&self, id: u64, now: &str) -> bool {
        let left = self.files.get(&id).is_some_and(|left| left == now);
        left && self.compared.get(&id).is_none_or(|shown| shown == now)
    }

    /// What `last` has of comparisons for the changes that still have a witness in `files`.
    pub(super) fn still_compared(
        last: Option<Self>,
        files: &HashMap<u64, String>,
    ) -> HashMap<u64, String> {
        let mut compared = last.map(|last| last.compared).unwrap_or_default();
        compared.retain(|id, _| files.contains_key(id));
        compared
    }
}

impl GitStore {
    /// The person or the application has Git asked about the whole project: its answer holds for
    /// every file, whatever a comparison showed of it.
    pub(crate) fn asked(&mut self) {
        if let Some(authority) = self.authority.as_mut() {
            authority.compared.clear();
        }
    }
}

/// The folders of a walk, by their names from the root.
type Walked<'a> = HashMap<&'a str, &'a Folder>;

/// The witness of a file that is not there; the one of a file starts with a number.
const MISSING: &str = "missing";

/// The folder that holds the file `name`, both from the root.
fn folder_of(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

impl Run<'_> {
    /// Refuses the write of `change`, Stage or Unstage, unless the file and the metadata, whose
    /// witness is `metadata` by now, are as the status that offered it left them, and no one else
    /// is writing the index.
    pub(super) fn permitted(
        &self,
        (root, git): (&str, &str),
        metadata: &str,
        (change, authority): (&GitChange, &Authority),
        stage: bool,
    ) -> R<()> {
        if metadata != authority.metadata
            || !authority.holds(change.id, &self.action_witness(root, &change.name)?)
        {
            return Err(GitFailure::stale());
        }
        let offered = if stage { change.stage } else { change.unstage };
        if !offered {
            return Err(GitFailure::unsupported());
        }
        if exists(&paths::join(git, "index.lock"))? {
            return Err(GitError::Busy.into());
        }
        Ok(())
    }

    /// [`Self::witnesses`] of the file `name` alone, all of it read now.
    pub(super) fn action_witness(&self, root: &str, name: &str) -> R<String> {
        let mut witnesses = self.witnesses(root, folder_of(name), &[name], None)?;
        witnesses.pop().unwrap_or(Err(GitFailure::stale()))
    }

    /// The witness of each of the files `names` of the folder `folder`, in the project at `root`:
    /// the file, and for each folder on the way to it which one it is and its rule files.
    /// `walked`: the folders as the walk of this status saw them; one that is not among them is
    /// read now. Where a folder is missing, so is the file, and nothing is looked for below.
    fn witnesses(
        &self,
        root: &str,
        folder: &str,
        names: &[&str],
        walked: Option<&Walked<'_>>,
    ) -> R<Vec<R<String>>> {
        let mut way = vec![""];
        if !folder.is_empty() {
            way.extend(folder.match_indices('/').map(|(at, _)| &folder[..at]));
            way.push(folder);
        }
        let mut hash = Sha256::new();
        let mut there = true;
        for name in way {
            self.check()?;
            let witness = match walked.and_then(|walked| walked.get(name)) {
                Some(folder) => folder.witness(),
                None => match Folder::at(&path_of(root, name), name)? {
                    Some(folder) => folder.witness(),
                    None => {
                        there = false;
                        break;
                    }
                },
            };
            hash.update(witness.as_bytes()).update(b"/");
        }
        let way = hex(&hash.finish());
        let witness = |file: String| {
            let mut hash = Sha256::new();
            hash.update(way.as_bytes()).update(file.as_bytes());
            hex(&hash.finish())
        };
        if !there {
            let missing = witness(MISSING.to_owned());
            return Ok(names.iter().map(|_| Ok(missing.clone())).collect());
        }
        settled(&path_of(root, folder), |_| {
            let file = |name: &&str| {
                self.check()?;
                // Read as a file of rules is: plain, with one name and no longer than a text.
                let file = Rule::at(&join(root, name))?;
                let missing = || MISSING.to_owned();
                Ok(witness(file.map_or_else(missing, |file| file.witness())))
            };
            Ok(names.iter().map(file).collect())
        })
    }

    /// Decides which action each of `changes`, just read, allows in the project at `root`, and
    /// gives the witnesses of those that allow one; `tree`: what this status's walk saw;
    /// `index`: the names of the project's index, none where the write does not accept it.
    pub(super) fn authorize<'a>(
        &self,
        root: &str,
        tree: Option<&Worktree>,
        index: Option<&Names>,
        changes: impl Iterator<Item = &'a mut GitChange>,
    ) -> R<HashMap<u64, String>> {
        // By folder, so each one and its way are read once.
        let mut eligible: BTreeMap<String, Vec<&mut GitChange>> = BTreeMap::new();
        for change in changes {
            let columns = [change.index, change.working];
            let ordinary = !change.conflict
                && change.previous.is_none()
                && columns
                    .iter()
                    .all(|c| matches!(c, ' ' | 'M' | 'A' | 'D' | '?'));
            let index = index.filter(|_| ordinary);
            match index.map(|names| names.find(&change.name)) {
                Some(Found::AsNamed) => {
                    let folder = folder_of(&change.name).to_owned();
                    eligible.entry(folder).or_default().push(change);
                }
                Some(Found::Otherwise | Found::InSubmodule) => {
                    change.action_reason = Some(OTHER_SPELLING);
                }
                None => change.action_reason = Some(NOT_ORDINARY),
            }
        }
        let walked: Option<Walked<'_>> = tree.filter(|_| !eligible.is_empty()).map(|tree| {
            let folders = tree.folders.iter();
            folders.map(|f| (f.name.as_str(), f)).collect()
        });
        let mut witnesses = HashMap::new();
        for (folder, changes) in eligible {
            self.check()?;
            let names: Vec<&str> = changes.iter().map(|c| c.name.as_str()).collect();
            let said = self.witnesses(root, &folder, &names, walked.as_ref());
            let said = said.unwrap_or_else(|refusal| vec![Err(refusal); names.len()]);
            for (change, witness) in changes.into_iter().zip(said) {
                match witness {
                    Ok(witness) => {
                        witnesses.insert(change.id, witness);
                        change.stage = change.untracked || change.working != ' ';
                        change.unstage = !change.untracked && change.index != ' ';
                    }
                    // A refusal here only withholds the action; a stale
                    // or expired operation fails at the checks that follow.
                    Err(_) => change.action_reason = Some(OUT_OF_BOUNDS),
                }
            }
        }
        Ok(witnesses)
    }
}

/// What a view test, whose replies are scripted, says and asks of a comparison.
#[cfg(test)]
impl GitStore {
    /// A comparison showed a file.
    pub(crate) fn compares(&mut self) {
        let mut authority = self.authority.take().unwrap_or_else(|| Authority {
            metadata: String::new(),
            files: HashMap::new(),
            compared: HashMap::new(),
        });
        authority.compared.insert(1, String::new());
        self.authority = Some(authority);
    }

    /// Whether what it showed still holds.
    pub(crate) fn still_compares(&self) -> bool {
        let authority = self.authority.as_ref();
        authority.is_some_and(|authority| !authority.compared.is_empty())
    }
}
