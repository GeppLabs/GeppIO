//! A status asked about some files alone, after the application wrote them ([`super`]): one Git
//! run in a private folder made from what the last whole status left ([`Base`]), its answer put
//! in the place of those files' rows ([`merge`]). With `reftable`, the first one also confirms
//! the private configuration, which names the references in files.
//!
//! Asked about one file, Git opens the `.git` of a nested repository, which can name a network
//! folder, only in a folder on the way from the project's folder down to that file or in a
//! folder that stands in the file's place, and it goes through a link on the way. It also
//! lists some folders of the index beside the way ([`Names::beside`]), through a link too, and
//! opens no `.git` there. So those places are looked at, from the project's folder down, right
//! before the run and after it: plain folders without a `.git`, a plain file or nothing, and
//! beside the way no link. No ignore rule is asked and no folder is left out, so this cannot
//! disagree with Git about where Git goes.
//!
//! [`Names::beside`]: geppio_core::git::names::Names::beside
//!
//! Whatever one file's answer is not enough for is told as [`Reply::Everything`], a refusal
//! included: the whole status that follows refuses on its own, and says why. Only a stop, the
//! deadline and a private folder that stays behind are failures here.
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::Arc;

use geppio_core::explorer::store::ExplorerFs as _;
use geppio_core::git::config::RefStorage;
use geppio_core::git::names::{Found, fold};
use geppio_core::git::{
    GitChange, GitFailure, GitSnapshot, GitStatus, merge, owed, status as git_status,
};
use geppio_core::host::Expect;
use geppio_fs::path::native as paths;

use super::base::{Base, Digests, INFO, digests, kind};
use super::known::Program;
use super::walk::{RULES, path_of, rules_at};
use super::{
    GitStore, Kind, R, Reply, Run, STATUS, exists, inspect, join, make_dir, objects, set_modified,
    write_new,
};
use crate::document_fs::names_below;
use crate::git_process::{self, Io};
use crate::git_timing::Phase;
use crate::host_fs::HostFs;

/// The files' answer is not enough on its own ([`Reply::Everything`]).
const NOT_ALONE: GitFailure = GitFailure::unsupported();

/// Whether a row of another file than `names` is in the list without its actions decided: it
/// just came into it. Deciding them reads that file, and nobody looked at the way to it.
fn undecided(changes: &[GitChange], names: &[String]) -> bool {
    let mut listed = git_status::listed(changes);
    listed.any(|(_, change)| !change.decided() && !names.contains(&change.name))
}

/// What stands on the way to the files asked about.
#[derive(Debug, Default, PartialEq, Eq)]
struct Way {
    /// Each folder by its name from the root, the project's own included, and its rules.
    folders: BTreeMap<String, Digests>,
    /// The identities of each file's folder with every folder above it.
    chains: BTreeMap<String, String>,
    /// Whether each file is there.
    files: Vec<bool>,
    /// Whether each folder beside the way is there.
    beside: Vec<bool>,
}

impl Run<'_> {
    /// The last snapshot with the rows of `files` as they are now, or
    /// [`Reply::Everything`].
    pub(super) fn scoped(&mut self, store: &mut GitStore, files: &[String]) -> R<Reply> {
        let Some(mut base) = store.base.take() else {
            return Ok(Reply::Everything);
        };
        let answer = self.answer(store, &mut base, files);
        store.base = Some(base);
        match answer {
            Ok(status) => Ok(Reply::Status(status)),
            Err(_) => {
                self.check()?;
                Ok(Reply::Everything)
            }
        }
    }

    /// [`Self::scoped`] on `base`; any refusal means that the files' answer is not enough.
    fn answer(
        &mut self,
        store: &mut GitStore,
        base: &mut Base,
        files: &[String],
    ) -> R<Arc<GitSnapshot>> {
        let root = self.folder()?;
        let held = store.status.as_ref().filter(|(id, _)| *id == self.root.id);
        let snapshot = held.map(|(_, status)| status.clone()).ok_or(NOT_ALONE)?;
        let held = snapshot.status();
        // Of a snapshot that is not all of the changes, nobody knows what it left out.
        if held.more || base.root != *self.root || !owed::fits(files.iter()) {
            return Err(NOT_ALONE);
        }
        let git = paths::join(&root, ".git");
        self.executable = git_process::resolve_executable()?;
        let program = Program::of(&self.executable)?;
        if program != base.program || self.steering(&git)? != base.steering {
            return Err(NOT_ALONE);
        }
        let names = self.asked(&root, files, base)?;
        if names.is_empty() {
            return Ok(snapshot);
        }
        if !merge::settled(&held.changes, &names) {
            return Err(NOT_ALONE);
        }
        let way = self.way(&root, &names, base)?;
        self.timing.mark(Phase::Witness);
        self.private_from(&root, base)?;
        self.timing.mark(Phase::Copy);
        // The object folder is named only once Git confirmed the formats of a configuration
        // like this one, as in a whole status.
        let private = (base.version.as_str(), base.config.as_str());
        let formats = (base.format, RefStorage::Files);
        self.formats(&mut store.known, private, formats, true)?;
        self.timing.mark(Phase::Setup);
        let times = objects::times(&git)?;
        if base.objects.1 != times {
            base.objects = (self.check_objects(&git, base.format)?, times);
        } else {
            self.check_folders(&base.objects.0, base.format)?;
        }
        self.objects = Some(base.objects.0.clone());
        self.timing.mark(Phase::Objects);
        let mut args = STATUS.to_vec();
        args.push("--");
        args.extend(names.iter().map(String::as_str));
        let output = self.invoke(&args, self.output, Io::default())?;
        self.timing.mark(Phase::Status);
        // Its `HEAD` is the one of the private folder. Its files' rows are few: an output that
        // passes the bound is refused, never read in part.
        let keep = git_status::Keep::First { cut: false };
        let fresh = git_status::parse(&output, base.format, keep, &mut || store.issue())?;
        let merged = merge::merge(&held.changes, &names, fresh.changes);
        let mut changes = merged.ok_or(NOT_ALONE)?;
        if undecided(&changes, &names) {
            return Err(NOT_ALONE);
        }
        self.timing.mark(Phase::Parse);
        // Before the files are read: a folder of the way can be a link by now.
        if self.way(&root, &names, base)? != way {
            return Err(NOT_ALONE);
        }
        let asked = |change: &GitChange| names.contains(&change.name);
        let rows = git_status::listed_mut(&mut changes).filter(|change| asked(change));
        let index = base.ordinary.then_some(&base.names);
        let witnesses = self.authorize(&root, None, index, rows)?;
        if self.steering(&git)? != base.steering {
            return Err(NOT_ALONE);
        }
        self.folder()?;
        self.timing.mark(Phase::Verify);
        // The other rows keep their witnesses, and the metadata's is the whole status's: a
        // write compares both with the disk.
        let authority = store.authority.as_mut().ok_or(NOT_ALONE)?;
        for row in held.changes.iter().filter(|c| asked(c)) {
            authority.files.remove(&row.id);
            authority.compared.remove(&row.id);
        }
        authority.files.extend(witnesses);
        // The same rows are the same snapshot, by its address too: nobody makes anything again
        // from it.
        if changes == held.changes {
            return Ok(snapshot);
        }
        let status = GitStatus {
            name: held.name.clone(),
            branch: held.branch.clone(),
            detached: held.detached,
            changes,
            more: false,
        };
        let status = store.publish(self.root.id, status);
        self.timing.mark(Phase::Parse);
        Ok(status)
    }

    /// The names of `files` as the disk spells them, in order and once each, without those
    /// inside a submodule, whose changes are not asked for.
    fn asked(&self, root: &str, files: &[String], base: &Base) -> R<Vec<String>> {
        let mut names = Vec::new();
        for file in files {
            let name = self.spelled(root, file)?;
            match base.names.find(&name) {
                Found::AsNamed => names.push(name),
                Found::InSubmodule => {}
                Found::Otherwise => return Err(NOT_ALONE),
            }
        }
        names.sort();
        names.dedup();
        Ok(names)
    }

    /// `name` as the disk spells it. Each folder is looked at before what is below it, so
    /// nothing is reached through a link. Where no plain file is, the last part of `name` stays
    /// ([`Self::way`] refuses anything else that is there).
    fn spelled(&self, root: &str, name: &str) -> R<String> {
        self.check()?;
        let (mut folder, mut rest) = (root.to_owned(), name);
        while let Some((part, below)) = rest.split_once('/') {
            folder = paths::join(&folder, part);
            if kind(&folder)? != Some(Kind::Directory) {
                return Err(NOT_ALONE);
            }
            rest = below;
        }
        let file = paths::join(&folder, rest);
        let (found, gone) = match kind(&file)? {
            Some(Kind::File) => (file, None),
            _ => (folder, Some(rest.to_owned())),
        };
        let mut parts = if found == root {
            Vec::new()
        } else {
            names_below(root, &HostFs.realpath(&found)?).ok_or(NOT_ALONE)?
        };
        parts.extend(gone);
        let spelled = parts.join("/");
        if fold(&spelled) != fold(name) {
            return Err(NOT_ALONE);
        }
        Ok(spelled)
    }

    /// The way to each of `names`, spelled as the disk does: refused where a folder is not a
    /// plain one, holds a `.git` or has other rules than the last whole status applied, where a
    /// file's place holds anything but a plain file, and where a link stands in the place of a
    /// folder beside the way that Git lists.
    fn way(&self, root: &str, names: &[String], base: &Base) -> R<Way> {
        let mut way = Way::default();
        for name in names {
            self.pass(&mut way, root, "", base)?;
            for (end, _) in name.match_indices('/') {
                self.pass(&mut way, root, &name[..end], base)?;
            }
            let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
            // A folder that status did not visit has no rules to compare: new ones, saved
            // there, can change other files too.
            let visited = base.visited.contains(&fold(folder));
            let folder = path_of(root, folder);
            if !visited && RULES.contains(&fold(file).as_str()) {
                return Err(NOT_ALONE);
            }
            way.files.push(match kind(&paths::join(&folder, file))? {
                None => false,
                Some(Kind::File) => true,
                Some(_) => return Err(NOT_ALONE),
            });
            if let Entry::Vacant(chain) = way.chains.entry(folder) {
                let identities = inspect(chain.key(), Expect::Directory)?;
                chain.insert(identities);
            }
            for beside in base.names.beside(name).ok_or(NOT_ALONE)? {
                self.check()?;
                way.beside.push(match kind(&join(root, beside))? {
                    None | Some(Kind::File) => false,
                    Some(Kind::Directory) => true,
                    Some(_) => return Err(NOT_ALONE),
                });
            }
        }
        Ok(way)
    }

    /// One folder of the way ([`Self::way`]), looked at once.
    fn pass(&self, way: &mut Way, root: &str, name: &str, base: &Base) -> R<()> {
        self.check()?;
        if way.folders.contains_key(name) {
            return Ok(());
        }
        let folder = path_of(root, name);
        // The `.git` is asked for by the name Git opens, which the disk finds under any
        // spelling it takes for that one.
        let plain = kind(&folder)? == Some(Kind::Directory)
            && (name.is_empty() || !exists(&paths::join(&folder, ".git"))?);
        if !plain {
            return Err(NOT_ALONE);
        }
        let rules = digests(&rules_at(&folder)?);
        let key = fold(name);
        let known = base.rules.get(&key).copied().unwrap_or_default();
        if base.visited.contains(&key) && known != rules {
            return Err(NOT_ALONE);
        }
        way.folders.insert(name.to_owned(), rules);
        Ok(())
    }

    /// The private folder of a run about some files: the last whole status's index, rules and
    /// checked configuration, a `HEAD` that needs no reference, and no reference or object.
    fn private_from(&mut self, root: &str, base: &Base) -> R<()> {
        let (_, shadow) = self.private_folder(root)?;
        for folder in ["refs", "objects", "info"] {
            make_dir(&paths::join(&shadow, folder))?;
        }
        write_new(&paths::join(&shadow, "HEAD"), base.head.as_bytes())?;
        write_new(&paths::join(&shadow, "config"), base.config.as_bytes())?;
        for (name, rules) in INFO.iter().zip(&base.info) {
            if let Some(rules) = rules {
                write_new(&join(&shadow, name), rules)?;
            }
        }
        if let Some((bytes, time)) = &base.index {
            let index = paths::join(&shadow, "index");
            write_new(&index, bytes)?;
            set_modified(&index, *time)?;
            self.timing.copied(bytes.len() as u64);
        }
        self.base = vec![format!("--git-dir={shadow}"), format!("--work-tree={root}")];
        Ok(())
    }
}
