//! The command line: `check [geppui|policy|repo|size|i18n|golden]`, `check release-binary <path>`,
//! `release-binary --record <bytes>`, `size --update`, `bless`, `deps-hash`, `help`.

use crate::error::Error;
use crate::release_size;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Geppui,
    Policy,
    Repo,
    Size,
    I18n,
    Golden,
}

impl Check {
    pub const ALL: [Self; 6] = [
        Self::Geppui,
        Self::Policy,
        Self::Repo,
        Self::Size,
        Self::I18n,
        Self::Golden,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Geppui => "geppui",
            Self::Policy => "policy",
            Self::Repo => "repo",
            Self::Size => "size",
            Self::I18n => "i18n",
            Self::Golden => "golden",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Check(Vec<Check>),
    /// The executable at the path holds no part of the automation channel; its size is
    /// compared with the recorded one.
    ReleaseBinary(String),
    /// Sets the recorded size of the release executable, in bytes.
    RecordReleaseSize(u64),
    /// Lowers the size allowances to the current counts.
    SizeUpdate,
    /// Writes the first size allowances; refused once the file exists.
    SizeInit,
    /// Rewrites the model's golden files from the model.
    Bless,
    DepsHash,
    Help,
}

pub const USAGE: &str = "\
Usage: cargo run --locked -p xtask -- <command>

Commands:
  check            run every check below
  check geppui     ../GeppUI is GeppUI's repository at the commit xtask/geppui-commit.txt
                   records, without uncommitted changes, with this workspace's UI framework
                   release; the root manifest takes the libraries from it
  check policy     crate directions, manifests, lockfile sources, unsafe and FFI location
                   (the libraries' files are GeppUI's, in ../GeppUI)
  check repo       required files, licence, changelog, Markdown links, symbolic links,
                   machine paths, Git authority paragraph
  check size       lines of code per file against the limit and xtask/size-allowances.txt;
                   test files and module test folders declared only for tests
  check i18n       the text catalogs: canonical, the same ids, no id twice, every id used
  check golden     the model's recorded results: a golden file per case file, an entry per
                   case in order, both in the stable layout
  check release-binary <path>
                   the executable holds no part of the test-only automation channel; its
                   size against xtask/release-size.txt (a warning, never a failure)
  release-binary --record <bytes>
                   record the size of the release executable the release job reports
  size --update    lower the size allowances to the current counts
  bless            rewrite the model's golden files from the model (the recorded-result
                   tests with GEPPIO_BLESS=1), then list the golden files that changed
  deps-hash        SHA-256 of the lockfile entries that are not workspace members
  help             this text

Exit status: 0 clean, 1 violations, 2 the command could not run.";

pub fn parse(args: &[String]) -> Result<Command, Error> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["check"] => Ok(Command::Check(Check::ALL.to_vec())),
        ["check", "geppui"] => Ok(Command::Check(vec![Check::Geppui])),
        ["check", "policy"] => Ok(Command::Check(vec![Check::Policy])),
        ["check", "repo"] => Ok(Command::Check(vec![Check::Repo])),
        ["check", "size"] => Ok(Command::Check(vec![Check::Size])),
        ["check", "i18n"] => Ok(Command::Check(vec![Check::I18n])),
        ["check", "golden"] => Ok(Command::Check(vec![Check::Golden])),
        ["check", "release-binary", path] => Ok(Command::ReleaseBinary((*path).to_owned())),
        ["release-binary", "--record", bytes] => release_size::parse_bytes(bytes)
            .map(Command::RecordReleaseSize)
            .ok_or_else(|| {
                Error::Usage(format!(
                    "`{bytes}` is not a size in bytes: plain digits above zero, as the release \
                     job reports it"
                ))
            }),
        ["size", "--update"] => Ok(Command::SizeUpdate),
        ["size", "--init"] => Ok(Command::SizeInit),
        ["deps-hash"] => Ok(Command::DepsHash),
        ["bless"] => Ok(Command::Bless),
        [] | ["help"] | ["--help"] | ["-h"] => Ok(Command::Help),
        _ => Err(Error::Usage(format!(
            "unknown command `{}`\n\n{USAGE}",
            words.join(" ")
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(words: &[&str]) -> Result<Command, Error> {
        let args: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        parse(&args)
    }

    #[test]
    fn every_command_parses() {
        assert_eq!(
            parse_words(&["check"]).unwrap(),
            Command::Check(Check::ALL.to_vec())
        );
        assert_eq!(
            parse_words(&["check", "geppui"]).unwrap(),
            Command::Check(vec![Check::Geppui])
        );
        assert_eq!(
            parse_words(&["check", "policy"]).unwrap(),
            Command::Check(vec![Check::Policy])
        );
        assert_eq!(
            parse_words(&["check", "repo"]).unwrap(),
            Command::Check(vec![Check::Repo])
        );
        assert_eq!(
            parse_words(&["check", "size"]).unwrap(),
            Command::Check(vec![Check::Size])
        );
        assert_eq!(
            parse_words(&["check", "i18n"]).unwrap(),
            Command::Check(vec![Check::I18n])
        );
        assert_eq!(
            parse_words(&["size", "--update"]).unwrap(),
            Command::SizeUpdate
        );
        assert_eq!(parse_words(&["size", "--init"]).unwrap(), Command::SizeInit);
        assert_eq!(parse_words(&["deps-hash"]).unwrap(), Command::DepsHash);
        assert_eq!(
            parse_words(&["check", "golden"]).unwrap(),
            Command::Check(vec![Check::Golden])
        );
        assert_eq!(parse_words(&["bless"]).unwrap(), Command::Bless);
        assert_eq!(
            parse_words(&["check", "release-binary", "target/release/geppio.exe"]).unwrap(),
            Command::ReleaseBinary("target/release/geppio.exe".into())
        );
        assert_eq!(
            parse_words(&["release-binary", "--record", "27749888"]).unwrap(),
            Command::RecordReleaseSize(27_749_888)
        );
        assert_eq!(parse_words(&[]).unwrap(), Command::Help);
    }

    #[test]
    fn unknown_commands_are_refused() {
        for words in [
            &["check", "all"][..],
            &["check", "policy", "repo"],
            &["size"],
            &["size", "--raise"],
            &["deps"],
            &["check", "release-binary"],
            &["check", "release-binary", "a", "b"],
            &["release-binary"],
            &["release-binary", "--record"],
            &["release-binary", "--record", "0"],
            &["release-binary", "--record", "27,749,888"],
            &["release-binary", "--record", "target/release/geppio.exe"],
            &["release-binary", "--record", "1", "2"],
            &["bless", "layout"],
            &["check", "golden", "layout"],
            &["check", "geppui", "policy"],
        ] {
            assert!(
                matches!(parse_words(words), Err(Error::Usage(_))),
                "{words:?}"
            );
        }
    }
}
