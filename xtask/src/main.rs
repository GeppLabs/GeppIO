//! Repository checks for the GeppIO workspace, run as
//! `cargo run --locked -p xtask -- <command>` (see [`cli::USAGE`]).
//!
//! This file gathers the real inputs (files under the repository root, the tree, GeppUI's
//! folder beside it and `cargo metadata`) and hands them to the checks, which are pure
//! functions.

mod cli;
mod deps_hash;
mod error;
mod golden;
mod i18n;
mod inputs;
mod manifest;
mod metadata;
mod policy;
mod release_binary;
mod release_size;
mod repo;
mod report;
mod rust_source;
mod sibling;
mod size;
mod tree;

use std::collections::BTreeMap;
use std::io::{ErrorKind, Write as _};
use std::path::Path;
use std::process::ExitCode;

use cli::{Check, Command};
use error::Error;
use inputs::{read_bytes, read_selected, read_text};
use metadata::Metadata;
use report::Violation;
use tree::Entry;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::parse(&args).and_then(run) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            for (index, line) in error.to_string().lines().enumerate() {
                let prefix = if index == 0 { "xtask: " } else { "" };
                eprintln!("{prefix}{}", report::ascii(line));
            }
            ExitCode::from(2)
        }
    }
}

/// Runs `command`; `Ok(false)` when a rule is broken.
fn run(command: Command) -> Result<bool, Error> {
    let root = inputs::repository_root();
    match command {
        Command::Help => {
            println!("{}", cli::USAGE);
            Ok(true)
        }
        Command::Check(checks) => {
            let entries = tree::walk(&root)?;
            let libraries = inputs::library_entries(&root)?;
            let mut clean = true;
            for check in checks {
                let violations = match check {
                    Check::Geppui => geppui_violations(&root, &libraries)?,
                    Check::Policy => policy_violations(&root, &entries, &libraries)?,
                    Check::Repo => repo_violations(&root, &entries)?,
                    Check::Size => size_violations(&root, &entries, &libraries)?,
                    Check::I18n => i18n_violations(&root, &entries, &libraries)?,
                    Check::Golden => {
                        let files =
                            read_selected(&root, &entries, |e| golden::is_recorded(&e.path))?;
                        golden::check(&files)
                    }
                };
                print_group(&format!("check {}", check.name()), &violations);
                clean &= violations.is_empty();
            }
            Ok(clean)
        }
        Command::ReleaseBinary(path) => release_binary_check(&root, &path),
        Command::RecordReleaseSize(bytes) => {
            let previous = read_text(&root, release_size::RECORD)?
                .and_then(|text| release_size::parse_record(&text).ok().flatten());
            let record = release_size::format_record(Some(bytes));
            inputs::write_text(&root, release_size::RECORD, &record)?;
            match previous {
                Some(previous) => println!(
                    "{} now records {bytes} bytes (was {previous})",
                    release_size::RECORD
                ),
                None => println!("{} now records {bytes} bytes", release_size::RECORD),
            }
            Ok(true)
        }
        Command::SizeUpdate => size_update(&root),
        Command::SizeInit => size_init(&root),
        Command::Bless => bless(&root),
        Command::DepsHash => {
            let mut lockfiles = Vec::new();
            for path in policy::LOCKFILES {
                let text = read_text(&root, path)?
                    .ok_or_else(|| Error::io(path, ErrorKind::NotFound.into()))?;
                lockfiles.push((path, text));
            }
            let lockfiles: Vec<(&str, &str)> = lockfiles
                .iter()
                .map(|(path, text)| (*path, text.as_str()))
                .collect();
            println!("{}", deps_hash::deps_hash(&lockfiles));
            Ok(true)
        }
    }
}

/// `check release-binary <path>`: the test-only markers (a violation fails the check), then
/// the size against the record (a warning at most, never a failure). In CI the size also goes
/// to the job's summary.
fn release_binary_check(root: &Path, path: &str) -> Result<bool, Error> {
    let bytes = std::fs::read(root.join(path)).map_err(|e| Error::io(path, e))?;
    let mut violations = release_binary::check(path, &bytes);
    let recorded = match read_text(root, release_size::RECORD)? {
        Some(text) => match release_size::parse_record(&text) {
            Ok(recorded) => Some(recorded),
            Err(violation) => {
                violations.push(violation);
                None
            }
        },
        None => {
            violations.push(Violation::new(release_size::RECORD, "file not found"));
            None
        }
    };
    print_group("check release-binary", &violations);
    if let Some(recorded) = recorded {
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let report = release_size::report(path, size, release_size::compare(recorded, size));
        println!("{}", report.log);
        append_job_summary(&report.summary)?;
    }
    Ok(violations.is_empty())
}

/// Appends `markdown` to the CI job's summary, the file `GITHUB_STEP_SUMMARY` names; nothing
/// outside CI.
fn append_job_summary(markdown: &str) -> Result<(), Error> {
    const VARIABLE: &str = "GITHUB_STEP_SUMMARY";
    let Some(summary) = std::env::var_os(VARIABLE).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(summary)
        .and_then(|mut file| file.write_all(markdown.as_bytes()))
        .map_err(|error| Error::io(VARIABLE, error))
}

fn print_group(label: &str, violations: &[Violation]) {
    for line in report::group(label, violations) {
        println!("{line}");
    }
}

fn is_rust_source(entry: &Entry) -> bool {
    entry.extension() == Some("rs")
        && policy::SOURCE_FOLDERS
            .iter()
            .any(|folder| entry.path.starts_with(folder))
}

fn is_rust_file(entry: &Entry) -> bool {
    entry.extension() == Some("rs")
}

/// `check geppui`: GeppUI's folder beside the repository, as the libraries' source.
fn geppui_violations(root: &Path, libraries: &[Entry]) -> Result<Vec<Violation>, Error> {
    let record = read_text(root, sibling::RECORD)?;
    let folder = inputs::sibling_folder(root)?;
    let links = inputs::sibling_links(root)?;
    let root_manifest = read_text(root, policy::ROOT_MANIFEST)?;
    let geppui_manifest = match folder {
        sibling::Folder::Repository { .. } => read_text(root, sibling::ROOT_MANIFEST)?,
        _ => None,
    };
    Ok(sibling::check(&sibling::Inputs {
        record: record.as_deref(),
        folder: &folder,
        root_manifest: root_manifest.as_deref(),
        geppui_manifest: geppui_manifest.as_deref(),
        entries: libraries,
        links: &links,
    }))
}

/// `check policy`. The manifests are those of every crate built from a path, the libraries'
/// from GeppUI included, and the Rust sources include the libraries'.
fn policy_violations(
    root: &Path,
    entries: &[Entry],
    libraries: &[Entry],
) -> Result<Vec<Violation>, Error> {
    let metadata = Metadata::parse(&inputs::cargo_metadata(root)?)?;
    let mut member_manifests = Vec::new();
    for package in metadata.path_packages() {
        let text = read_text(root, &package.manifest)?;
        member_manifests.push((package.manifest.clone(), text));
    }
    let mut lockfiles = Vec::new();
    for path in policy::LOCKFILES {
        lockfiles.push((path.to_owned(), read_text(root, path)?));
    }
    let root_manifest = read_text(root, policy::ROOT_MANIFEST)?;
    let mut engine_manifests = Vec::new();
    let engine_paths = std::iter::once(policy::ENGINE_MODULE_MANIFEST)
        .chain(policy::ENGINE_MODULE_MEMBERS.iter().map(|(path, _)| *path));
    for path in engine_paths {
        engine_manifests.push((path.to_owned(), read_text(root, path)?));
    }
    let mut rust_sources = read_selected(root, entries, is_rust_source)?;
    rust_sources.extend(read_selected(root, libraries, is_rust_file)?);
    let is_test_manifest = |entry: &Entry| release_binary::is_test_manifest(&entry.path);
    let test_manifests = read_selected(root, entries, is_test_manifest)?;
    Ok(policy::check(&policy::Inputs {
        metadata: &metadata,
        root_manifest: root_manifest.as_deref(),
        member_manifests: &member_manifests,
        engine_manifests: &engine_manifests,
        lockfiles: &lockfiles,
        entries,
        library_entries: libraries,
        rust_sources: &rust_sources,
        test_manifests: &test_manifests,
    }))
}

fn repo_violations(root: &Path, entries: &[Entry]) -> Result<Vec<Violation>, Error> {
    let root_manifest = read_text(root, policy::ROOT_MANIFEST)?;
    let license = read_bytes(root, "LICENSE")?;
    let changelog = read_text(root, "CHANGELOG.md")?;
    let agents = read_text(root, "AGENTS.md")?;
    let markdown = read_selected(root, entries, repo::reads_links)?;
    let text_files = read_selected(root, entries, repo::reads_machine_paths)?;
    let rust_sources = read_selected(root, entries, is_rust_source)?;
    let declaration = read_text(root, geppio_plugin_api::dts::PATH)?;
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok();
    Ok(repo::check(&repo::Inputs {
        entries,
        root_manifest: root_manifest.as_deref(),
        license: license.as_deref(),
        changelog: changelog.as_deref(),
        agents: agents.as_deref(),
        markdown: &markdown,
        text_files: &text_files,
        rust_sources: &rust_sources,
        user: user.as_deref(),
        declaration: declaration.as_deref(),
        rendered_declaration: &geppio_plugin_api::dts::render(),
    }))
}

fn i18n_violations(
    root: &Path,
    entries: &[Entry],
    libraries: &[Entry],
) -> Result<Vec<Violation>, Error> {
    let en = read_text(root, i18n::EN)?;
    let pt_br = read_text(root, i18n::PT_BR)?;
    let allowlist = read_text(root, i18n::ALLOWLIST)?;
    let mut rust_sources = read_selected(root, entries, |entry| {
        is_rust_file(entry) && entry.path.starts_with(i18n::SOURCE_FOLDER)
    })?;
    rust_sources.extend(read_selected(root, libraries, is_rust_file)?);
    Ok(i18n::check(&i18n::Inputs {
        en: en.as_deref(),
        pt_br: pt_br.as_deref(),
        rust_sources: &rust_sources,
        allowlist: allowlist.as_deref(),
        contract: geppio_plugin_api::messages::ALL,
    }))
}

/// The counts of the measured files of the repository and of GeppUI's libraries.
fn measured_counts(
    root: &Path,
    entries: &[Entry],
    libraries: &[Entry],
) -> Result<BTreeMap<String, usize>, Error> {
    let measured = |entry: &Entry| size::is_measured(&entry.path);
    let mut sources = read_selected(root, entries, measured)?;
    sources.extend(read_selected(root, libraries, measured)?);
    Ok(size::measure(&sources))
}

/// The counts against the limit and the allowances, then the test files and test folders
/// that their parents do not declare only for tests; GeppUI's libraries included.
fn size_violations(
    root: &Path,
    entries: &[Entry],
    libraries: &[Entry],
) -> Result<Vec<Violation>, Error> {
    let mut sources = read_selected(root, entries, is_rust_file)?;
    sources.extend(read_selected(root, libraries, is_rust_file)?);
    let counts = size::measure(&sources);
    let (allowances, mut violations) = match read_text(root, size::ALLOWANCES)? {
        Some(text) => size::parse_allowances(&text),
        None => (
            BTreeMap::new(),
            vec![Violation::new(size::ALLOWANCES, "file not found")],
        ),
    };
    violations.extend(size::check(&counts, &allowances));
    let manifests: Vec<&str> = entries
        .iter()
        .chain(libraries)
        .filter(|entry| entry.is_file() && entry.path.rsplit('/').next() == Some("Cargo.toml"))
        .map(|entry| entry.path.as_str())
        .collect();
    violations.extend(size::undeclared(&sources, &manifests));
    Ok(violations)
}

/// Lowers the allowances to the current counts. A malformed allowances file is reported and
/// left as it is.
fn size_update(root: &Path) -> Result<bool, Error> {
    let entries = tree::walk(root)?;
    let libraries = inputs::library_entries(root)?;
    let counts = measured_counts(root, &entries, &libraries)?;
    let current = read_text(root, size::ALLOWANCES)?
        .ok_or_else(|| Error::io(size::ALLOWANCES, ErrorKind::NotFound.into()))?;
    let (allowances, malformed) = size::parse_allowances(&current);
    if !malformed.is_empty() {
        print_group("size --update", &malformed);
        return Ok(false);
    }
    let (lowered, violations) = size::update(&counts, &allowances);
    let updated = size::format_allowances(&lowered);
    if updated == current {
        println!("{} is up to date", size::ALLOWANCES);
    } else {
        inputs::write_text(root, size::ALLOWANCES, &updated)?;
        println!("{} now lists {} files", size::ALLOWANCES, lowered.len());
    }
    print_group("size --update", &violations);
    Ok(violations.is_empty())
}

/// Writes the first allowances; refused once the file exists.
fn size_init(root: &Path) -> Result<bool, Error> {
    if read_bytes(root, size::ALLOWANCES)?.is_some() {
        return Err(Error::AllowancesExist);
    }
    let entries = tree::walk(root)?;
    let libraries = inputs::library_entries(root)?;
    let initial = size::initial(&measured_counts(root, &entries, &libraries)?);
    inputs::write_text(root, size::ALLOWANCES, &size::format_allowances(&initial))?;
    println!("{} now lists {} files", size::ALLOWANCES, initial.len());
    Ok(true)
}

/// Reruns the recorded-result tests of the model and of the plugin contract with the bless
/// variable set, which rewrites the golden files (and the declaration file) from the crates,
/// then lists the files that changed.
fn bless(root: &Path) -> Result<bool, Error> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args(golden::BLESS_ARGS)
        .env(golden::BLESS_VARIABLE, "1")
        .current_dir(root)
        .status()
        .map_err(|source| Error::Spawn {
            program: "cargo",
            source,
        })?;
    if !status.success() {
        println!("bless: the recorded-result tests failed; fix them before reviewing the goldens");
        return Ok(false);
    }
    let output = std::process::Command::new("git")
        .args(["status", "--short", "--"])
        .args(golden::BLESSED)
        .current_dir(root)
        .output()
        .map_err(|source| Error::Spawn {
            program: "git",
            source,
        })?;
    let changed = String::from_utf8_lossy(&output.stdout);
    if changed.trim().is_empty() {
        println!("bless: the golden files are unchanged");
    } else {
        println!(
            "bless: the golden files that differ from Git (`git status --short`); review \
             `git diff -- {}` like code and explain an intended change in the Issue:",
            golden::BLESSED.join(" ")
        );
        for line in changed.lines() {
            println!("{}", report::ascii(line));
        }
    }
    Ok(true)
}
