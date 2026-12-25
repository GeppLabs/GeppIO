//! What Git said that need not be asked again ([`super`]): its version, a configuration as it
//! reads it, the formats it takes a private configuration for, that an object is a commit, and
//! whether it ignores a folder that the index does not have.
//!
//! One rule holds for all of it: an answer is kept only together with everything that decided it,
//! and stands only while all of that is equal: a program by its files' identities, attributes and
//! change times, an object folder by its path and identities, an ignore answer by the rules that
//! reach the folder, anything else by its content. Its age and the project it came from do not
//! count. Only the last answers are kept: those of another project take their place. Where what
//! decides an answer cannot be told, Git is asked again, and an index write asks for all of it
//! again.
//!
//! The branch and the commit that `HEAD` names, and the rows of a status, are never kept here.
use geppio_core::git::config::{RefStorage, RepositoryConfig};
use geppio_core::git::format::ObjectFormat;
use geppio_core::git::left_out::LeftOut;
use geppio_core::git::limits::{ANSWERS, OUTPUT};
use geppio_core::git::version::supported_version;
use geppio_core::git::{GitError, GitFailure, GitReason, status as git_status};
use geppio_fs::path::native as paths;
use geppio_platform::{Stamp, file_stamp};

use super::objects::ObjectFolder;
use super::walk::Answers;
use super::{R, Run, exists, host, join, list, write_new};
use crate::git_process::Io;

/// See the module documentation.
#[derive(Clone, Debug, Default)]
pub(super) struct Known {
    /// The version, by the programs that printed it.
    pub(super) version: Option<(Program, String)>,
    /// The checked configuration, by the version and the bytes it was read from.
    pub(super) config: Option<(String, Vec<u8>, RepositoryConfig)>,
    /// The version and the private configuration whose formats Git last confirmed, for a whole
    /// status and for one about some files, whose configuration names no `reftable`.
    pub(super) formats: [Option<(String, String)>; 2],
    /// The object Git last read as a commit, and the folder it read it from: its name is its
    /// content's, as long as the folder says the truth.
    pub(super) commit: Option<(ObjectFolder, String)>,
    /// Whether Git ignores each folder that the last whole status asked about or already knew, by
    /// what decides it ([`super::walk`]).
    pub(super) answers: Answers,
}

impl Known {
    /// Keeps `answers` in the place of the ones there, up to [`ANSWERS`] bytes of names, the
    /// shortest first: the others are asked about again.
    pub(super) fn keep(&mut self, answers: Answers) {
        let mut answers: Vec<_> = answers.into_iter().collect();
        answers.sort_unstable_by(|(a, _), (b, _)| (a.len(), a).cmp(&(b.len(), b)));
        let mut left = ANSWERS;
        let fits = |(name, _): &(String, _)| match left.checked_sub(name.len()) {
            Some(less) => {
                left = less;
                true
            }
            None => false,
        };
        self.answers = answers.into_iter().filter(fits).collect();
    }

    /// The folders among the answers that Git looks at nothing of.
    pub(super) fn left_out(&self) -> LeftOut {
        let ignored = self.answers.iter().filter(|(_, (_, ignored))| *ignored);
        LeftOut::of(ignored.map(|(name, _)| name.as_str()))
    }
}

/// The files of Git's program, with what tells each from any other: the launcher that is
/// started, and every program that it may start in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Program(pub(super) Vec<(String, Stamp)>);

impl Program {
    /// The program of the launcher `<Git>\cmd\git.exe`. Git itself is at `bin\git.exe` in a
    /// folder of `<Git>` whose name depends on the machine, and is replaced on its own while an
    /// installer runs. Refuses where there is none.
    pub(super) fn of(launcher: &str) -> R<Program> {
        let stamp = |path: String| match file_stamp(&host(&path)?) {
            Some(stamp) => Ok((path, stamp)),
            None => Err(GitFailure::new(GitError::Unavailable)),
        };
        let mut files = vec![stamp(launcher.to_owned())?];
        let home = paths::parent(launcher).and_then(paths::parent);
        let home = home.ok_or(GitFailure::new(GitError::Invalid))?;
        for name in list(home)? {
            let Some(folder) = name?.as_str().map(str::to_owned) else {
                continue;
            };
            let program = join(home, &format!("{folder}/bin/git.exe"));
            if exists(&program)? {
                files.push(stamp(program)?);
            }
        }
        if files.len() < 2 {
            return Err(GitFailure::new(GitError::Unavailable));
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(Program(files))
    }
}

impl Run<'_> {
    /// Git's version, one of those that may run. `program`: [`Program::of`] just before.
    pub(super) fn version(&self, known: &mut Known, program: Option<&Program>) -> R<String> {
        if let Some((kept, version)) = &known.version
            && Some(kept) == program
        {
            return Ok(version.clone());
        }
        let printed = self.invoke(&["--version"], OUTPUT, Io::default())?;
        let version = git_status::decode(&printed)?.to_owned();
        if !supported_version(&version) {
            return Err(GitError::Version.into());
        }
        known.version = program.map(|program| (program.clone(), version.clone()));
        Ok(version)
    }

    /// The configuration whose file holds `bytes`, read by Git as data only from a copy put at
    /// `copy`, and checked.
    pub(super) fn configuration(
        &self,
        known: &mut Known,
        version: &str,
        bytes: Vec<u8>,
        copy: &str,
    ) -> R<RepositoryConfig> {
        if let Some((by, from, checked)) = &known.config
            && by == version
            && *from == bytes
        {
            return Ok(checked.clone());
        }
        write_new(copy, &bytes)?;
        let list = [
            "config",
            "--no-includes",
            "--null",
            "--file",
            copy,
            "--list",
        ];
        let records = self.invoke(&list, OUTPUT, Io::default())?;
        let checked = RepositoryConfig::parse(git_status::decode(&records)?)?;
        known.config = Some((version.to_owned(), bytes, checked.clone()));
        Ok(checked)
    }

    /// Refuses unless Git, of `version`, takes the private configuration `private` for one of
    /// `format` and `storage`, as it was made. `alone`: it is the one of a status about some
    /// files.
    pub(super) fn formats(
        &self,
        known: &mut Known,
        (version, private): (&str, &str),
        (format, storage): (ObjectFormat, RefStorage),
        alone: bool,
    ) -> R<()> {
        let kept = |slot: &Option<(String, String)>| {
            slot.as_ref()
                .is_some_and(|(by, given)| by == version && given == private)
        };
        if known.formats.iter().any(kept) {
            return Ok(());
        }
        let ask = ["rev-parse", "--show-object-format", "--show-ref-format"];
        let shown = self.invoke(&ask, 256, Io::default())?;
        let named = [format.value(), storage.value()];
        if !git_status::decode(&shown)?.lines().eq(named) {
            return Err(GitFailure::with(
                GitError::Unsupported,
                GitReason::Configuration,
            ));
        }
        known.formats[usize::from(alone)] = Some((version.to_owned(), private.to_owned()));
        Ok(())
    }
}
