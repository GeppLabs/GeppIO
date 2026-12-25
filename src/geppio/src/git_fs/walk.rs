//! The walk of the working tree before Git's status, and the checks right before and right after
//! it that everything is as the walk saw it ([`super`]).
//!
//! Git follows what a `.git` in any folder of the project names, a network folder included, and
//! takes its ignore rules and attributes from files there. So the walk goes into every folder
//! Git would go into, and refuses a nested repository, a folder that is a link, and a rule file
//! that is not a plain one.
//!
//! - It looks at each folder once, as itself (a link is never followed), and lists it once. The
//!   kind of each entry comes from that listing; a plain file is not opened, as it leads
//!   nowhere. A folder's path holds only names that were listed on the way from the root, whose
//!   own path is inspected whole ([`Run::folder`]).
//! - The index says which folders Git must go into ([`Names`]): those need no question. All
//!   the others found beside them are asked about at once (`check-ignore`), then those found in
//!   the ones that are not ignored. An ignored one is not entered, unless ignore rules that
//!   only the index holds may reach it.
//! - An answer about a folder is kept with the rules that decided it ([`Answers`]), so the next
//!   status asks about no folder it knows while the rules are the same. A link is asked about
//!   each time: Git takes one kind of link for a folder and another for a file, and a rule can
//!   be about folders alone.
//! - Rule files and a `.git` are looked for by their names in each check: one may appear without
//!   a change to its folder's time. Where a volume keeps no such time, what is in each folder is
//!   compared too.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use geppio_core::git::left_out::Answer;
use geppio_core::git::limits::{NAMES, OUTPUT, TEXT};
use geppio_core::git::listing::Tracked;
use geppio_core::git::names::{Names, fold};
use geppio_core::git::sha::{Sha256, hex};
use geppio_core::git::status::{self as git_status, relative_name};
use geppio_core::git::{GitError, GitFailure, GitReason};
use geppio_core::host::Expect;
use geppio_fs::ListedName;
use geppio_fs::name as names;
use geppio_fs::path::native as paths;

use super::several::{Stop, each};
use super::tracked::Taken;
use super::{
    Kind, Meta, R, Run, exists, host, inspect, join, look, lstat, read_plain, resolve_target,
};
use crate::git_process::Io;
use crate::git_timing::Phase;

/// The files whose rules Git applies to a folder and all below it.
pub(super) const RULES: [&str; 2] = [".gitignore", ".gitattributes"];

/// The folders on the way to anything the walk visits, at the most.
const DEPTH: usize = 32;

/// A SHA-256 digest.
pub(super) type Digest = [u8; 32];

/// A rule file as one read found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Rule {
    meta: Meta,
    pub(super) digest: Digest,
}

/// The [`RULES`] of a folder, none where a file is missing.
pub(super) type Rules = [Option<Box<Rule>>; 2];

/// A folder the walk visited.
#[derive(Clone, Debug)]
pub(super) struct Folder {
    /// Its name from the root, its parts joined with `/`: empty for the root.
    pub(super) name: String,
    meta: Meta,
    pub(super) rules: Rules,
    /// What is in it ([`entries_at`]), where its times do not tell that something came or went.
    entries: Option<Digest>,
}

/// A link the walk took: an ordinary file of the project under another name.
#[derive(Clone, Debug)]
struct Link {
    path: String,
    meta: Meta,
    target: String,
}

/// What the walk saw.
#[derive(Debug, Default)]
pub(super) struct Worktree {
    pub(super) folders: Vec<Folder>,
    links: Vec<Link>,
    /// The links that Git ignores, by their paths, as they were before it was asked.
    passed: Vec<(String, Meta)>,
    /// The answers about folders it used, and the submodules' it left out
    /// ([`Worktree::answers`]).
    answers: Answers,
    /// The folders among them that Git was just asked about, as they were before.
    before: Vec<(String, Meta)>,
    /// The places of submodules that hold no folder ([`Run::closing`]), by their paths.
    pub(super) vacant: Vec<String>,
}

impl Worktree {
    /// The answers to keep for the next walk of the project at `root`, once Git's status ran and
    /// a check found all that this one saw as it was. A folder that was a link while Git was
    /// asked got an answer that is not its own, whatever it says, and no check looks at an
    /// ignored one: the answer about one that is not as it was before the question stands for no
    /// other walk.
    pub(super) fn answers(&mut self, root: &str, stop: Stop<'_>) -> R<Answers> {
        let same = each(&self.before, |(name, before)| {
            stop.check()?;
            Ok(look(&path_of(root, name)).ok().flatten() == Some(*before))
        })?;
        let mut answers = std::mem::take(&mut self.answers);
        for ((name, _), same) in self.before.iter().zip(same) {
            if !same && let Some((reach, _)) = answers.get_mut(name) {
                *reach = None;
            }
        }
        Ok(answers)
    }
}

/// What the walk did with each folder asked about, with the digest of all the rules that reach it
/// ([`reach`]); without one the folder is asked about again. A submodule's is among them without
/// a question.
pub(super) type Answers = HashMap<String, (Option<Digest>, Answer)>;

/// What decides ignore answers in the whole project: Git's version, the private configuration
/// and the metadata's own rules.
pub(super) fn reach_of(version: &str, config: &str, exclude: Option<&[u8]>) -> Digest {
    let mut hash = Sha256::new();
    for text in [version, config] {
        hash.update(&text.len().to_be_bytes())
            .update(text.as_bytes());
    }
    match exclude {
        Some(rules) => hash.update(b"+").update(rules),
        None => hash.update(b"-"),
    };
    hash.finish()
}

/// The digest of the ignore rules that reach what is in the folder `name`: the one of the
/// folder above, with the folder's own rules where it has any.
fn reach(above: Digest, name: &str, own: Option<&Rule>) -> Digest {
    let Some(own) = own else {
        return above;
    };
    let mut hash = Sha256::new();
    hash.update(&above).update(&own.digest);
    hash.update(name.as_bytes());
    hash.finish()
}

/// The path of `name`, from the folder `root`.
pub(super) fn path_of(root: &str, name: &str) -> String {
    if name.is_empty() {
        return root.to_owned();
    }
    join(root, name)
}

/// The names and the kinds of what is in the folder at `path`, at most `limit`, as one digest.
fn entries_at(path: &str, stop: Stop<'_>, limit: usize) -> R<Digest> {
    let unavailable = |_| GitFailure::new(GitError::Unavailable);
    let mut hash = Sha256::new();
    for (count, entry) in std::fs::read_dir(host(path)?)
        .map_err(unavailable)?
        .enumerate()
    {
        stop.check()?;
        if count == limit {
            return Err(OVER);
        }
        let entry = entry.map_err(unavailable)?;
        let kind = kind_of(entry.file_type().map_err(unavailable)?);
        hash.update(entry.file_name().as_encoded_bytes());
        // No name holds a zero.
        hash.update(&[0, kind as u8]);
    }
    Ok(hash.finish())
}

/// The [`RULES`] of the folder at `path`, now.
pub(super) fn rules_at(path: &str) -> R<Rules> {
    let [ignore, attributes] = RULES.map(|name| Rule::at(&paths::join(path, name)));
    Ok([ignore?, attributes?])
}

impl Folder {
    /// The folder `name` at `path`, now; none where nothing is there.
    pub(super) fn at(path: &str, name: &str) -> R<Option<Folder>> {
        let Some(meta) = look(path)? else {
            return Ok(None);
        };
        if meta.kind != Kind::Directory {
            return Err(GitFailure::unsupported());
        }
        Ok(Some(Folder {
            name: name.to_owned(),
            meta,
            rules: rules_at(path)?,
            entries: None,
        }))
    }

    /// The folder `name` at `path` that a look found as `meta`, with what is in it, at most
    /// `limit`, where the volume keeps no change time and says 0.
    fn seen(path: &str, name: &str, meta: Meta, (stop, limit): (Stop<'_>, usize)) -> R<Folder> {
        let rules = rules_at(path).map_err(|_| refused(GitReason::WorktreeRules))?;
        let timed = meta.stamp.change_time != 0;
        let entries = (!timed)
            .then(|| entries_at(path, stop, limit))
            .transpose()?;
        let name = name.to_owned();
        Ok(Folder {
            name,
            meta,
            rules,
            entries,
        })
    }

    /// Which folder it is and its rules, as a text that two readings of the same ones share.
    pub(super) fn witness(&self) -> String {
        let identity = crate::host_fs::identity_text(self.meta.stamp.identity);
        let rules = self.rules.iter().map(|rule| rule.as_deref());
        rules.fold(identity, |all, rule| {
            all + "|" + &rule.map(Rule::witness).unwrap_or_default()
        })
    }

    /// How many folders are on the way to it from the root.
    fn depth(&self) -> usize {
        match self.name.as_str() {
            "" => 0,
            name => 1 + name.matches('/').count(),
        }
    }

    /// Refuses unless the folder in the project at `root` is as it was, with its rules, and still
    /// holds no repository.
    fn check(&self, root: &str, stop: Stop<'_>, limit: usize) -> R<()> {
        stop.check()?;
        let path = path_of(root, &self.name);
        if lstat(&path)? != self.meta || rules_at(&path)? != self.rules {
            return Err(GitFailure::stale());
        }
        if !self.name.is_empty() && exists(&paths::join(&path, ".git"))? {
            return Err(GitFailure::stale());
        }
        if self.entries.is_some() && self.entries != Some(entries_at(&path, stop, limit)?) {
            return Err(GitFailure::stale());
        }
        Ok(())
    }
}

impl Rule {
    /// Reads the rule file at `path`, a plain one with no other name, at most [`TEXT`] long;
    /// none where nothing is.
    pub(super) fn at(path: &str) -> R<Option<Box<Rule>>> {
        let Some(meta) = look(path)? else {
            return Ok(None);
        };
        let mut hash = Sha256::new();
        hash.update(&read_plain(path, &meta, TEXT)?);
        let digest = hash.finish();
        Ok(Some(Box::new(Rule { meta, digest })))
    }

    /// Which file it is, its times and its content, as a text.
    pub(super) fn witness(&self) -> String {
        format!("{}:{}", self.meta.witness(), hex(&self.digest))
    }
}

impl Link {
    fn check(&self) -> R<()> {
        if lstat(&self.path)? != self.meta || target_of(&self.path)? != self.target {
            return Err(GitFailure::stale());
        }
        Ok(())
    }
}

/// What an entry's listing says it is, a link as itself.
fn kind_of(kind: std::fs::FileType) -> Kind {
    if kind.is_symlink() {
        Kind::Link
    } else if kind.is_dir() {
        Kind::Directory
    } else if kind.is_file() {
        Kind::File
    } else {
        Kind::Other
    }
}

/// What the link at `path` names; what is no link by now is stale.
fn target_of(path: &str) -> R<String> {
    let target = std::fs::read_link(host(path)?).map_err(|_| GitFailure::stale())?;
    let target = target.into_os_string().into_string();
    target.map_err(|_| refused(GitReason::WorktreeRedirect))
}

const fn refused(reason: GitReason) -> GitFailure {
    GitFailure::with(GitError::Unsupported, reason)
}

const OVER: GitFailure = GitFailure::with(GitError::Limit, GitReason::WorktreeBudget);

/// A folder, a link or a special file that the walk found.
#[derive(Clone, Debug)]
struct Place {
    /// Its name from the root, its parts joined with `/`.
    name: String,
    kind: Kind,
    depth: usize,
    /// Whether ignore rules that only the index holds may reach it.
    hidden: bool,
    /// The ignore rules that reach it ([`reach`]).
    reach: Digest,
}

/// What one look at a place said.
enum Seen {
    Folder(Folder, Listed),
    Link(Link),
}

/// What a folder's listing held.
#[derive(Default)]
struct Listed {
    /// What the walk goes on to.
    next: Vec<Place>,
    /// What it asks about first.
    asked: Vec<Place>,
    /// The names of the index it met ([`Names::held`]).
    taken: Vec<usize>,
    /// The folders of submodules, which it leaves out.
    submodules: Vec<String>,
}

/// What the walk compares the disk with, and what it spent of its budgets.
struct Walk<'a> {
    root: &'a str,
    stop: Stop<'a>,
    names: &'a Names,
    /// Whether Git compares names without regard to the case of ASCII letters.
    folds: bool,
    /// The folders whose ignore rules the index marks to be skipped.
    unseen: HashSet<String>,
    entries: AtomicUsize,
    limit: usize,
    /// Bytes of the names of the places found ([`NAMES`]).
    bytes: AtomicUsize,
}

impl Walk<'_> {
    fn alike(&self, a: &str, b: &str) -> bool {
        a == b || (self.folds && a.eq_ignore_ascii_case(b))
    }

    fn look(&self, place: &Place) -> R<Seen> {
        self.stop.check()?;
        let path = path_of(self.root, &place.name);
        match place.kind {
            Kind::Directory => self.folder(place, &path),
            Kind::Link => self.link(path).map(Seen::Link),
            _ => Err(refused(GitReason::WorktreeSpecial)),
        }
    }

    fn link(&self, path: String) -> R<Link> {
        let meta = lstat(&path)?;
        let target = target_of(&path)?;
        self.leads(&path, &target)?;
        Ok(Link { path, meta, target })
    }

    /// Only an ordinary file inside the root, reached through no other link, can be what the link
    /// at `path` names as `target`: a folder, nothing and what is outside refuse.
    fn leads(&self, path: &str, target: &str) -> R<()> {
        let redirect = || refused(GitReason::WorktreeRedirect);
        let resolved = resolve_target(path, target).ok_or_else(redirect)?;
        if resolved.to_lowercase() == self.root.to_lowercase()
            || !paths::inside(self.root, &resolved)
        {
            return Err(redirect());
        }
        inspect(&resolved, Expect::File).map_err(|_| redirect())?;
        Ok(())
    }

    /// Looks at a folder, then at its rule files, then at the names in it: what changes in it
    /// from the first look on shows in the checks.
    fn folder(&self, place: &Place, path: &str) -> R<Seen> {
        let meta = lstat(path)?;
        match meta.kind {
            Kind::Directory => {}
            // The listing it comes from can tell late that a folder became a link.
            Kind::Link => return Err(refused(GitReason::WorktreeRedirect)),
            _ => return Err(GitFailure::stale()),
        }
        let folder = Folder::seen(path, &place.name, meta, (self.stop, self.limit))?;
        let ignore = folder.rules[0].as_deref();
        // Git's status reads the rules of a skipped entry from the index when the file is
        // missing, and its ignore query never does: from here down Git may enter a folder the
        // query calls ignored, so the walk leaves none out.
        let hidden = place.hidden || (ignore.is_none() && self.hides(&place.name));
        let reach = reach(place.reach, &place.name, ignore);
        let inside = Place {
            hidden,
            reach,
            depth: place.depth + 1,
            ..place.clone()
        };
        let listed = self.list(&inside, path)?;
        Ok(Seen::Folder(folder, listed))
    }

    fn hides(&self, name: &str) -> bool {
        !self.unseen.is_empty() && self.unseen.contains(&fold(name))
    }

    /// Reads the names in the folder at `path`; `inside`: what stands for all of them, under
    /// the folder's own name.
    fn list(&self, inside: &Place, path: &str) -> R<Listed> {
        let unavailable = |_| GitFailure::new(GitError::Unavailable);
        let special = || refused(GitReason::WorktreeSpecial);
        let folder = &inside.name;
        let mut listed = Listed::default();
        let mut name = String::new();
        #[cfg(test)]
        crate::host_fs::followed(path);
        for entry in std::fs::read_dir(host(path)?).map_err(unavailable)? {
            self.stop.check()?;
            if self.entries.fetch_add(1, Ordering::Relaxed) >= self.limit {
                return Err(OVER);
            }
            let entry = entry.map_err(unavailable)?;
            let own = ListedName::from_os(&entry.file_name());
            let own = own.as_str().ok_or_else(special)?;
            // Git passes over the metadata by its name, and scans any other spelling.
            if folder.is_empty() && self.alike(own, ".git") {
                continue;
            }
            if names::is_git(own) {
                return Err(refused(GitReason::Layout));
            }
            name.clear();
            if !folder.is_empty() {
                name.push_str(folder);
                name.push('/');
            }
            name.push_str(own);
            if inside.depth > DEPTH {
                return Err(OVER);
            }
            if !relative_name(&name) {
                return Err(special());
            }
            let held = self.names.held(&name);
            if let Some(held) = held {
                // The disk takes what differs in the case of ASCII letters for the same name.
                if held.name.eq_ignore_ascii_case(&name) {
                    listed.taken.push(held.place);
                }
                // A submodule's folder is left out, as the fixed status flag does, when Git
                // takes it for the entry's; any other folder is visited, so a `.git` refuses.
                if held.submodule && self.alike(held.name, &name) {
                    listed.submodules.push(name.clone());
                    continue;
                }
            }
            let kind = kind_of(entry.file_type().map_err(unavailable)?);
            if kind == Kind::File {
                continue;
            }
            if kind == Kind::Link && held.is_some_and(|held| held.folder) {
                return Err(refused(GitReason::WorktreeRedirect));
            }
            if self.bytes.fetch_add(name.len(), Ordering::Relaxed) + name.len() > NAMES {
                return Err(OVER);
            }
            let place = Place {
                name: name.clone(),
                kind,
                depth: inside.depth,
                hidden: inside.hidden,
                reach: inside.reach,
            };
            if held.is_some() || inside.hidden {
                listed.next.push(place);
            } else {
                listed.asked.push(place);
            }
        }
        Ok(listed)
    }
}

impl Run<'_> {
    /// Walks the working tree at `root`, of an index whose entries are `tracked`, with `names`
    /// theirs. `folds`: Git compares names without regard to the case of ASCII letters.
    /// `reach`: [`reach_of`]; `kept`: the answers of the last walk.
    pub(super) fn working_tree(
        &mut self,
        root: &str,
        (tracked, names): (&[Tracked], &Names),
        folds: bool,
        (reach, kept): (Digest, &Answers),
    ) -> R<Worktree> {
        self.folder()?;
        let rules = |entry: &&Tracked| entry.skipped && entry.name.ends_with(RULES[0]);
        let unseen = tracked.iter().filter(rules).filter_map(|entry| {
            let (folder, file) = entry.name.rsplit_once('/').unwrap_or(("", &entry.name));
            (file == RULES[0]).then(|| fold(folder))
        });
        let walk = Walk {
            root,
            stop: self.stop(),
            names,
            folds,
            unseen: unseen.collect(),
            entries: AtomicUsize::new(self.nodes),
            limit: self.limit,
            bytes: AtomicUsize::new(0),
        };
        let mut tree = Worktree::default();
        let mut taken = Taken::of(names);
        let mut asked = Vec::new();
        let mut level = vec![Place {
            name: String::new(),
            kind: Kind::Directory,
            depth: 0,
            hidden: false,
            reach,
        }];
        loop {
            if level.is_empty() {
                level = self.unignored(root, std::mem::take(&mut asked), kept, &mut tree)?;
                if level.is_empty() {
                    break;
                }
            }
            let seen = each(&level, |place| walk.look(place))?;
            level.clear();
            for seen in seen {
                match seen {
                    Seen::Folder(folder, mut listed) => {
                        taken.object(&folder.meta);
                        listed.taken.into_iter().for_each(|place| taken.name(place));
                        let left = listed
                            .submodules
                            .into_iter()
                            .map(|name| (name, (None, Answer::Submodule)));
                        tree.answers.extend(left);
                        level.append(&mut listed.next);
                        asked.append(&mut listed.asked);
                        tree.folders.push(folder);
                    }
                    Seen::Link(link) => {
                        taken.object(&link.meta);
                        tree.links.push(link);
                    }
                }
            }
        }
        let spent = walk.entries.into_inner();
        self.check_places(root, tracked, &taken)?;
        self.nodes = spent;
        Ok(tree)
    }

    /// Those of `places` that Git does not ignore: by the answers `kept` from the last walk about
    /// folders, where what decided them is the same, and by one `check-ignore` for all the
    /// others. Git reads the rules on the way to each name, so what the walk saw is compared
    /// first, before anything is looked for in it.
    fn unignored(
        &self,
        root: &str,
        mut places: Vec<Place>,
        kept: &Answers,
        tree: &mut Worktree,
    ) -> R<Vec<Place>> {
        let known = |place: &Place| match kept.get(&place.name) {
            Some((Some(reach), answer))
                if place.kind == Kind::Directory && *reach == place.reach =>
            {
                Some(*answer != Answer::Looks)
            }
            _ => None,
        };
        let open: Vec<&Place> = places.iter().filter(|p| known(p).is_none()).collect();
        let mut asked = HashMap::new();
        if !open.is_empty() {
            self.verify(tree)?;
            let stop = self.stop();
            let before = each(&open, |place| {
                stop.check()?;
                let meta = lstat(&path_of(root, &place.name))?;
                if meta.kind != place.kind {
                    return Err(GitFailure::stale());
                }
                Ok(meta)
            })?;
            let names: Vec<&str> = open.iter().map(|place| place.name.as_str()).collect();
            let ignored = self.ignored(root, &names)?;
            asked = open
                .iter()
                .zip(before)
                .map(|(place, meta)| {
                    let ignored = ignored.contains(&place.name);
                    (place.name.clone(), (meta, ignored))
                })
                .collect();
        }
        places.retain(|place| {
            let (answer, asked) = (known(place), asked.remove(&place.name));
            let ignored = answer.unwrap_or(asked.is_some_and(|(_, ignored)| ignored));
            let before = asked.map(|(meta, _)| meta);
            if place.kind == Kind::Directory {
                let answer = match ignored {
                    true => Answer::Ignores,
                    false => Answer::Looks,
                };
                tree.answers
                    .insert(place.name.clone(), (Some(place.reach), answer));
                tree.before
                    .extend(before.map(|meta| (place.name.clone(), meta)));
            } else if ignored {
                let path = || path_of(root, &place.name);
                tree.passed.extend(before.map(|meta| (path(), meta)));
            }
            !ignored
        });
        Ok(places)
    }

    /// Which of `names` Git ignores.
    fn ignored(&self, root: &str, names: &[&str]) -> R<HashSet<String>> {
        let size = names.iter().map(|name| name.len() + 1).sum();
        let mut input = Vec::with_capacity(size);
        for name in names {
            input.extend_from_slice(name.as_bytes());
            input.push(0);
        }
        self.timing.mark(Phase::Walk);
        let output = self.invoke(
            &["-C", root, "check-ignore", "--no-index", "--stdin", "-z"],
            // It answers with names it was asked about.
            size.max(OUTPUT),
            Io {
                input: &input,
                ignore_query: true,
                ..Io::default()
            },
        )?;
        self.timing.mark(Phase::Ignore);
        let rules = || refused(GitReason::WorktreeRules);
        let text = git_status::decode(&output).map_err(|_| rules())?;
        let mut said: Vec<&str> = text.split('\0').collect();
        let asked: HashSet<&str> = names.iter().copied().collect();
        if said.pop() != Some("") || said.iter().any(|name| !asked.contains(name)) {
            return Err(rules());
        }
        Ok(said.into_iter().map(str::to_owned).collect())
    }

    /// Refuses unless everything the walk saw is as it was: the root with every folder above
    /// it, each folder with its rules, and each link, and no submodule's empty place holds a
    /// folder or a link by now. It goes from the root down, so nothing is looked for below a
    /// folder that is a link by now.
    pub(super) fn verify(&self, tree: &Worktree) -> R<()> {
        let root = self.folder()?;
        let (stop, limit) = (self.stop(), self.limit);
        let mut levels: BTreeMap<usize, Vec<&Folder>> = BTreeMap::new();
        for folder in &tree.folders {
            levels.entry(folder.depth()).or_default().push(folder);
        }
        for level in levels.values() {
            each(level, |folder| folder.check(&root, stop, limit))?;
        }
        each(&tree.links, |link| {
            stop.check()?;
            link.check()
        })?;
        each(&tree.passed, |(path, before)| {
            stop.check()?;
            if lstat(path)? != *before {
                return Err(GitFailure::stale());
            }
            Ok(())
        })?;
        each(&tree.vacant, |path| {
            stop.check()?;
            match look(path)?.map(|meta| meta.kind) {
                None | Some(Kind::File) => Ok(()),
                Some(_) => Err(GitFailure::stale()),
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_answers;
