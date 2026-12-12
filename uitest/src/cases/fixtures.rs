//! The folders cases open: the plain project, the project with reports and the Git
//! repository the runner builds with the system `git`, in either object format and ref
//! storage.
use std::{ffi::OsString, path::Path, process::Command};

use crate::Failure;

/// The plain project: a few small text files, one in a subfolder.
pub const PROJECT: &[(&str, &str)] = &[
    (
        "README.md",
        "# Fixture\n\nA small project for the application cases.\n",
    ),
    ("notes.txt", "alpha\nbeta\ngamma\n"),
    ("src/main.txt", "first line\nsecond line with gamma\n"),
];

/// The plain project with two reports in `.geppio/tools.json`.
pub const PROJECT_WITH_REPORTS: &[(&str, &str)] = &[
    (
        "README.md",
        "# Fixture\n\nA small project for the application cases.\n",
    ),
    ("notes.txt", "alpha\nbeta\ngamma\n"),
    ("src/main.txt", "first line\nsecond line with gamma\n"),
    (".geppio/tools.json", REPORTS),
];

/// Two reports: one of text and a list, one with a table.
const REPORTS: &str = r#"{
  "kind": "geppio-project-reports",
  "version": 1,
  "reports": [
    {
      "id": "summary",
      "title": "Summary",
      "blocks": [
        { "type": "text", "text": "Three files in two folders." },
        { "type": "list", "items": ["README.md", "notes.txt", "src/main.txt"] }
      ]
    },
    {
      "id": "sizes",
      "title": "Sizes",
      "blocks": [
        {
          "type": "table",
          "columns": ["File", "Lines"],
          "rows": [["README.md", "3"], ["notes.txt", "3"], ["src/main.txt", "2"]]
        }
      ]
    }
  ]
}
"#;

/// The repository's files: committed first, then changed by [`prepare_repository`].
pub const REPOSITORY: &[(&str, &str)] = &[
    ("README.md", "# Fixture\n\nA small repository.\n"),
    ("notes.txt", "alpha\nbeta\ngamma\n"),
    ("src/main.txt", "first line\nsecond line\n"),
];

/// A fixed identity, date and configuration, so commit ids and dates never change.
const GIT_ENV: &[(&str, &str)] = &[
    ("GIT_AUTHOR_NAME", "Fixture Author"),
    ("GIT_AUTHOR_EMAIL", "author@example.invalid"),
    ("GIT_AUTHOR_DATE", "1767268800 +0000"),
    ("GIT_COMMITTER_NAME", "Fixture Author"),
    ("GIT_COMMITTER_EMAIL", "author@example.invalid"),
    ("GIT_COMMITTER_DATE", "1767268800 +0000"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("LC_ALL", "C"),
];

/// Settings that make the repository's bytes independent of the machine's configuration.
const GIT_CONFIG: &[&str] = &[
    "-c",
    "core.autocrlf=false",
    "-c",
    "core.fileMode=false",
    "-c",
    "commit.gpgSign=false",
    "-c",
    "init.defaultBranch=main",
];

/// Runs the system `git` in `folder` ([`git_command`], with the variables of this process).
pub(crate) fn git(folder: &Path, args: &[&str]) -> Result<(), Failure> {
    git_output(folder, args).map(|_| ())
}

/// [`git`], returning what it printed.
fn git_output(folder: &Path, args: &[&str]) -> Result<String, Failure> {
    let inherited = std::env::vars_os().map(|(name, _)| name);
    let output = git_command(folder, args, inherited)
        .output()
        .map_err(|e| Failure::new(format!("git {}: {e}", args.join(" "))))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(Failure::new(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// Creates the repository in `folder` with `init`'s object format `format` ([`SHA1`] or
/// [`SHA256`]) and ref storage `refs` ([`FILES`] or [`REFTABLE`]), and checks that Git made
/// it so.
pub(crate) fn init(folder: &Path, format: &str, refs: &str) -> Result<(), Failure> {
    git(folder, &["init", "--quiet", format, refs])?;
    let made = git_output(
        folder,
        &["rev-parse", "--show-object-format", "--show-ref-format"],
    )?;
    let expected = [
        format.strip_prefix("--object-format=").unwrap_or(format),
        refs.strip_prefix("--ref-format=").unwrap_or(refs),
    ];
    if !made.lines().eq(expected) {
        return Err(Failure::new(format!(
            "git made a repository in {}, not {}",
            made.trim().replace('\n', " and "),
            expected.join(" and ")
        )));
    }
    Ok(())
}

/// The system `git` with `args` for the fixture repository in `folder`, and nothing else:
/// every `GIT_*` variable among `inherited` (the names of the variables the runner itself
/// has: a hook or a shell can set `GIT_DIR`, `GIT_INDEX_FILE` or `GIT_CONFIG_PARAMETERS`)
/// is removed before the fixed identity, dates and configuration are set; the search for a
/// repository stops at `folder`'s parent; and but for `init`, which creates it, the
/// repository is named explicitly: `folder`'s `.git`, with `folder` as its working tree.
pub(crate) fn git_command(
    folder: &Path,
    args: &[&str],
    inherited: impl IntoIterator<Item = OsString>,
) -> Command {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut command = Command::new("git");
    for name in inherited {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(&name);
        }
    }
    command
        .envs(GIT_ENV.iter().copied())
        .env("GIT_CONFIG_GLOBAL", null);
    if let Some(parent) = folder.parent() {
        command.env("GIT_CEILING_DIRECTORIES", parent);
    }
    command.args(GIT_CONFIG);
    if args.first() != Some(&"init") {
        let mut git_dir = OsString::from("--git-dir=");
        git_dir.push(folder.join(".git"));
        let mut work_tree = OsString::from("--work-tree=");
        work_tree.push(folder);
        command.arg(git_dir).arg(work_tree);
    }
    command.args(args).current_dir(folder);
    command
}

/// `skipped: git not found` when no `git` runs from `PATH`.
pub fn git_missing() -> Option<String> {
    let found = Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    (!found).then(|| "git not found".to_owned())
}

/// Turns the folder holding [`REPOSITORY`] into a SHA-1 repository with its references in
/// files and one commit on `main`, then leaves `README.md` committed, `notes.txt` modified,
/// `src/main.txt` modified and staged and `draft.txt` untracked.
pub fn prepare_repository(folder: &Path) -> Result<(), Failure> {
    prepare_in(folder, SHA1, FILES)
}

/// The same repository with Git 3.0's defaults: the SHA-256 object format and `reftable`
/// references.
pub fn prepare_repository_sha256(folder: &Path) -> Result<(), Failure> {
    prepare_in(folder, SHA256, REFTABLE)
}

/// `init`'s object format: SHA-1, named so that Git's default never decides it.
pub(crate) const SHA1: &str = "--object-format=sha1";
/// The SHA-256 object format.
pub(crate) const SHA256: &str = "--object-format=sha256";
/// `init`'s ref storage: references in files, named so that Git's default never decides it.
pub(crate) const FILES: &str = "--ref-format=files";
/// References in `reftable`.
pub(crate) const REFTABLE: &str = "--ref-format=reftable";

/// [`prepare_repository`] with `init`'s object format `format` and ref storage `refs`.
fn prepare_in(folder: &Path, format: &str, refs: &str) -> Result<(), Failure> {
    let write = |relative: &str, text: &str| {
        let path = relative
            .split('/')
            .fold(folder.to_path_buf(), |path, part| path.join(part));
        std::fs::write(&path, text).map_err(|e| Failure::new(format!("{relative}: {e}")))
    };
    init(folder, format, refs)?;
    git(folder, &["add", "--all"])?;
    git(
        folder,
        &["commit", "--quiet", "--message", "Add the fixture files"],
    )?;
    write("notes.txt", "alpha\nbeta changed\ngamma\n")?;
    write("src/main.txt", "first line\nsecond line\nthird line\n")?;
    git(folder, &["add", "--", "src/main.txt"])?;
    write("draft.txt", "not tracked yet\n")
}
