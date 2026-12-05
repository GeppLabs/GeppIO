//! The folders cases open: the plain project, the project with reports and the Git
//! repository the runner builds with the system `git`.
use std::{path::Path, process::Command};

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

fn git(folder: &Path, args: &[&str]) -> Result<(), Failure> {
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let output = Command::new("git")
        .args(GIT_CONFIG)
        .args(args)
        .current_dir(folder)
        .envs(GIT_ENV.iter().copied())
        .env("GIT_CONFIG_GLOBAL", null)
        .output()
        .map_err(|e| Failure::new(format!("git {}: {e}", args.join(" "))))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Failure::new(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

/// `skipped: git not found` when no `git` runs from `PATH`.
pub fn git_missing() -> Option<String> {
    let found = Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    (!found).then(|| "git not found".to_owned())
}

/// Turns the folder holding [`REPOSITORY`] into a repository with one commit on `main`,
/// then leaves `README.md` committed, `notes.txt` modified, `src/main.txt` modified and
/// staged and `draft.txt` untracked.
pub fn prepare_repository(folder: &Path) -> Result<(), Failure> {
    let write = |relative: &str, text: &str| {
        let path = relative
            .split('/')
            .fold(folder.to_path_buf(), |path, part| path.join(part));
        std::fs::write(&path, text).map_err(|e| Failure::new(format!("{relative}: {e}")))
    };
    git(folder, &["init", "--quiet"])?;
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
