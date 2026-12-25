//! The scenarios timed from an input to the first frame that shows its result, which the
//! application times itself (`stats`' `since_input`): a save to the Git result that follows
//! it, Refresh to the status it brings, and a file opened from the Explorer to its text.
//! Between the input and that frame the runner reads only `stats`, which draws nothing, so
//! every frame counted is one the application drew for the input; how often it reads changes
//! nothing in the number, which the application's own clock gives.
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{Run, SAMPLES, drive, fixtures};
use crate::{
    Failure,
    cases::{element_named, experience_code, git_missing, id_with},
    launch::{Launch, Prepare},
    measuring::Reached,
    session::Session,
};

/// The saves and opens a run sets aside, then measures.
pub const ASIDE: usize = 1;
pub const MEASURED: usize = 5;
/// Frames further apart than this at rest, just before an input, come late: the system's
/// compositor has a window draw at each refresh of the display, and only a few times a second
/// while the display sleeps. A time to a frame then says more of that wait than of the
/// application.
pub const LATE_US: u64 = 50_000;
/// What a run says of an application that does not say `noted_us`.
const UNNOTED: &str = "this application does not say when it had a result to show (noted_us)";
/// How long a run waits for a result to show: longer than Git's own deadline of 15 s.
const LIMIT: Duration = Duration::from_secs(30);
/// How long it waits for the status that follows a change by itself: that one begins only after ten
/// times what the last one took.
const FOLLOWS: Duration = Duration::from_secs(180);
/// And for the rest after a status, ten times what the longest one takes.
const RESTS: Duration = Duration::from_secs(160);
/// How often `stats` is read meanwhile, as the waits for rest read it.
const POLL: Duration = Duration::from_millis(50);

/// The phases of a Git run as the state names them, with their readings.
const PHASES: [(&str, &str); 11] = [
    ("witness", "witness_us"),
    ("copy", "copy_us"),
    ("objects", "objects_us"),
    ("setup", "setup_us"),
    ("walk", "walk_us"),
    ("ignore", "ignore_us"),
    ("status", "status_us"),
    ("parse", "parse_us"),
    ("verify", "verify_us"),
    ("unfinished", "unfinished_us"),
    ("cleanup", "cleanup_us"),
];
/// The rest of a Git run's numbers in the state, with their readings.
const RUN: [(&str, &str); 7] = [
    ("waitUs", "wait_us"),
    ("runUs", "run_us"),
    ("deliverUs", "deliver_us"),
    ("applyUs", "apply_us"),
    ("programs", "programs"),
    ("copiedFiles", "copied_files"),
    ("copiedBytes", "copied_bytes"),
];

/// Reads `stats` until the frames since the last input showed `what`, for at most [`LIMIT`].
pub(super) fn shown(s: &mut Session, what: &str) -> Result<Reached, Failure> {
    let started = Instant::now();
    loop {
        let since = s.since_input()?;
        if let Some(reached) = since.as_ref().and_then(|since| since.shown.get(what)) {
            return Ok(*reached);
        }
        if started.elapsed() > LIMIT {
            return Err(Failure::new(format!(
                "nothing showed `{what}` within {} s of the input: {since:?}",
                LIMIT.as_secs()
            )));
        }
        thread::sleep(POLL);
    }
}

/// Reads the state, which draws nothing, until `until` holds, for at most [`LIMIT`]: what a
/// wait for idle cannot wait for, a Git check longer than its 10 s.
pub(super) fn settled(
    s: &mut Session,
    what: &str,
    until: impl Fn(&Value) -> bool,
) -> Result<Value, Failure> {
    settled_within(s, what, LIMIT, until)
}

/// The same for at most `limit`.
pub(super) fn settled_within(
    s: &mut Session,
    what: &str,
    limit: Duration,
    until: impl Fn(&Value) -> bool,
) -> Result<Value, Failure> {
    let started = Instant::now();
    loop {
        let state = s.state()?;
        if until(&state) {
            return Ok(state);
        }
        if started.elapsed() > limit {
            return Err(Failure::new(format!(
                "{what}: not reached within {} s",
                limit.as_secs()
            )));
        }
        thread::sleep(POLL);
    }
}

/// Whether Git runs nothing in `state`, and is to be asked nothing: no status is to follow by
/// itself either.
fn git_rests(state: &Value) -> bool {
    state["git"]["busy"] == Value::Bool(false)
        && !state["gitRun"]["pending"].as_bool().unwrap_or(true)
}

/// Waits for that: the next status is the one that the next input or change has asked then.
pub(super) fn git_at_rest(s: &mut Session) -> Result<Value, Failure> {
    settled_within(s, "Git at rest", FOLLOWS, git_rests)
}

/// [`git_at_rest`], and no status that follows would wait for the rest of the last one.
pub(super) fn git_rested(s: &mut Session) -> Result<Value, Failure> {
    settled_within(s, "the rest after Git's last status", RESTS, |state| {
        git_rests(state) && !state["gitRun"]["rests"].as_bool().unwrap_or(false)
    })
}

/// How many results of Git the window took until `state`.
pub(super) fn applied(state: &Value) -> u64 {
    state["gitRun"]["applied"].as_u64().unwrap_or(0)
}

/// How many statuses began until `state`, with or without a result that the window took.
pub(super) fn begun(state: &Value) -> u64 {
    state["gitRun"]["begun"].as_u64().unwrap_or(0)
}

/// Opens the case's project through "Abrir pasta" and waits until the Explorer lists the
/// `entries` of its folder and the first Git check of the folder ended ([`settled`]), which the
/// run notes, with how long it waited for the watch of the folder. There must be no other.
pub(super) fn open_repository(
    s: &mut Session,
    run: &mut Run,
    entries: usize,
) -> Result<Value, Failure> {
    s.click("explorer-pick")?;
    let opened = settled(s, "the project listed and its first Git check", |st| {
        !st["project"].is_null()
            && st["explorer"]["busy"] == Value::Bool(false)
            && st["explorer"]["rows"]
                .as_array()
                .is_some_and(|r| r.len() == entries + 1)
            && git_rests(st)
            && (st["git"]["repo"] == Value::Bool(true) || !st["git"]["error"].is_null())
    })?;
    // An application from before the count says none.
    if begun(&opened) > 1 {
        return Err(Failure::new(format!(
            "the project was asked about more than once as it opened: {}",
            opened["gitRun"]
        )));
    }
    run.notes.push(format!(
        "the first Git check of the project, at its opening, which begins once the watch of its \
         folder is open (`waitUs`): {}",
        opened["gitRun"]["last"]
    ));
    Ok(opened)
}

/// Adds `value` to the reading `name` of `run`.
pub(super) fn read(run: &mut Run, name: &'static str, value: u64) {
    match run.readings.iter_mut().find(|(key, _)| *key == name) {
        Some((_, values)) => values.push(value),
        None => run.readings.push((name, vec![value])),
    }
}

/// Keeps when the application had the result of `reached`, in the reading `noted`, beside the
/// time to its frame, which `name` names, and whether that time was taken while frames came late
/// ([`LATE_US`]).
fn read_noted(run: &mut Run, [name, noted]: [&'static str; 2], reached: &Reached) {
    match reached.noted_us {
        Some(us) => read(run, noted, us),
        None if run.notes.iter().any(|note| note == UNNOTED) => {}
        None => run.notes.push(UNNOTED.to_owned()),
    }
    let apart = run.pace_us;
    if apart <= LATE_US {
        return;
    }
    match run.late.iter_mut().find(|(late, _)| *late == name) {
        Some((_, most)) => *most = apart.max(*most),
        None => run.late.push((name, apart)),
    }
}

/// Keeps a time to a frame in the first of the readings `names`, with what [`read_noted`] says
/// of it, in the second.
pub(super) fn read_reached(run: &mut Run, names: [&'static str; 2], reached: &Reached) {
    read(run, names[0], reached.us);
    read_noted(run, names, reached);
}

/// The sample of one input: set aside for the first [`ASIDE`] of them, then measured, with
/// what [`read_noted`] says of it (`noted_us`), the frames to it and the longest of them.
pub(super) fn sample(run: &mut Run, index: usize, reached: &Reached) {
    if index < ASIDE {
        run.warmup_us.push(reached.us);
        return;
    }
    run.samples_us.push(reached.us);
    read_noted(run, [SAMPLES, "noted_us"], reached);
    read(run, "frames_to_shown", reached.frames);
    read(run, "longest_frame_us", reached.longest_frame_us);
}

/// The object store of the repository at `project`: its files and bytes, read from disk.
fn objects(project: &Path) -> (u64, u64) {
    fn walk(path: &Path, totals: &mut (u64, u64)) {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&entry.path(), totals),
                Ok(kind) if kind.is_file() => {
                    totals.0 += 1;
                    totals.1 += entry.metadata().map_or(0, |m| m.len());
                }
                _ => {}
            }
        }
    }
    let mut totals = (0, 0);
    walk(&project.join(".git").join("objects"), &mut totals);
    totals
}

/// A save to the Git result that follows it, in the repository of 1,000 files.
pub fn git_save(executable: &Path) -> Result<Run, Failure> {
    git_save_in(executable, fixtures::git_small, fixtures::GIT_SMALL)
}

/// The same in the repository of 10,000 files.
pub fn git_save_large(executable: &Path) -> Result<Run, Failure> {
    git_save_in(executable, fixtures::git_large, fixtures::GIT_LARGE)
}

/// The same in the repository of 1,000 files in the SHA-256 object format.
pub fn git_save_sha256(executable: &Path) -> Result<Run, Failure> {
    git_save_in(
        executable,
        fixtures::git_small_sha256,
        fixtures::GIT_SMALL_SHA256,
    )
}

/// The same in the repository of 900 files in 225 folders, the saved one five folders down.
pub fn git_save_deep(executable: &Path) -> Result<Run, Failure> {
    git_save_in(executable, fixtures::git_deep, fixtures::GIT_DEEP)
}

/// Refresh to the status of the whole project it brings, in the repository of 1,000 files.
pub fn git_refresh(executable: &Path) -> Result<Run, Failure> {
    git_refresh_in(executable, fixtures::git_small, fixtures::GIT_SMALL)
}

/// The same in the repository of 10,000 files.
pub fn git_refresh_large(executable: &Path) -> Result<Run, Failure> {
    git_refresh_in(executable, fixtures::git_large, fixtures::GIT_LARGE)
}

/// The same in the repository of 10,500 files in 1,500 folders.
pub fn git_refresh_folders(executable: &Path) -> Result<Run, Failure> {
    git_refresh_in(executable, fixtures::git_folders, fixtures::GIT_FOLDERS)
}

/// The same in the repository of 100,000 files.
pub fn git_refresh_huge(executable: &Path) -> Result<Run, Failure> {
    git_refresh_in(executable, fixtures::git_huge, fixtures::GIT_HUGE)
}

/// A save to the Git result that follows it, in the repository of 100,000 files.
pub fn git_save_huge(executable: &Path) -> Result<Run, Failure> {
    git_save_in(executable, fixtures::git_huge, fixtures::GIT_HUGE)
}

/// The same as [`git_refresh`] in the repository of 900 files in 225 folders.
pub fn git_refresh_deep(executable: &Path) -> Result<Run, Failure> {
    git_refresh_in(executable, fixtures::git_deep, fixtures::GIT_DEEP)
}

/// Refuses the status `last` of a save (`gitRun.last`) unless one Git program answered it,
/// asked about the saved file alone. An application from before `scope` says neither, and is
/// timed as it is.
pub(super) fn about_the_file(last: &Value) -> Result<(), Failure> {
    match last["scope"].as_str() {
        Some("paths") if last["programs"] == 1 => Ok(()),
        None => Ok(()),
        Some(_) => Err(Failure::new(format!(
            "the save's status was not one program's answer about the saved file: {last}"
        ))),
    }
}

/// The application with its Code experience open, its case's project the generated `repository`
/// ([`open_repository`] opens it), what that repository holds noted.
pub(super) fn repository_in(
    executable: &Path,
    prepare: Prepare,
    repository: fixtures::Repository,
    run: &mut Run,
) -> Result<Session, Failure> {
    if let Some(why) = git_missing() {
        return Err(Failure::new(format!("it needs Git: {why}")));
    }
    let launch = Launch {
        prepare: Some(prepare),
        ..Launch::PLAIN
    };
    let mut s = drive::open(executable, launch, run)?;
    let (files, bytes) = s.project_folder().map_or((0, 0), objects);
    run.notes.push(format!(
        "{} tracked files of {} bytes of generated text in {} folders; {files} object files \
         of {bytes} bytes in all ({}); one commit, {} tags; the saved file is {}; init {} {}",
        repository.tracked(),
        repository.bytes,
        repository.folders,
        if repository.packed {
            "one pack"
        } else {
            "loose, as committing leaves them"
        },
        repository.references,
        repository.saved(),
        repository.format,
        crate::cases::FILES,
    ));
    experience_code(&mut s)?;
    Ok(s)
}

/// The numbers of the status `last` (`gitRun.last`), each in its reading.
pub(super) fn read_status(run: &mut Run, last: &Value) -> Result<(), Failure> {
    let number = |value: &Value, key: &str| {
        value[key].as_u64().ok_or_else(|| {
            Failure::new(format!(
                "the state's `gitRun` has no number `{key}`: {last}"
            ))
        })
    };
    for (key, name) in PHASES {
        read(run, name, number(&last["phasesUs"], key)?);
    }
    for (key, name) in RUN {
        read(run, name, number(last, key)?);
    }
    Ok(())
}

/// `notes.txt` opened, then per sample: a character typed at its start or, in turn, deleted
/// again, the window at rest, Ctrl+S, and the time from that keystroke to the end of the first
/// frame painted after the window took the Git result that followed the save. The state's
/// `gitRun` gives how that status went: its wait, its run per phase, the Git programs it
/// started, its private copy. A result that is a snapshot must be about the saved file alone,
/// and show it modified after one save and no more after the next, so each save changes what
/// is shown; a refusal as a limit fails the run, and so does an `unsupported` one in the
/// SHA-256 repository; any other is noted. A sample begins once the status of the whole project
/// that follows the save before it was answered.
fn git_save_in(
    executable: &Path,
    prepare: Prepare,
    repository: fixtures::Repository,
) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = repository_in(executable, prepare, repository, &mut run)?;
    let opened = open_repository(&mut s, &mut run, repository.entries())?;
    // None of these repositories passes a limit. The SHA-256 scenario times what reading that
    // format made possible: a refusal of the format fails it. The state names a failure's kind
    // only, and in this generated repository `unsupported` comes only from the configuration,
    // the metadata or the index. Any other code (a timeout of the slow first check) is noted.
    let strict = repository.format == crate::cases::SHA256;
    let fails = |code: &str| code == "limit" || (strict && code == "unsupported");
    if let Some(code) = opened["git"]["error"].as_str().filter(|c| fails(c)) {
        return Err(Failure::new(format!(
            "Git refused the repository at its opening ({code}): {}",
            opened["git"]
        )));
    }
    for folder in repository.saved_in() {
        drive::open_row(&mut s, &folder)?;
    }
    drive::open_document(&mut s, fixtures::SAVED, 1)?;
    let editor = id_with(&mut s, "editor-left-")?;
    s.click(&editor)?;
    s.press("ctrl-home")?;
    let mut refused = Vec::new();
    for index in 0..ASIDE + MEASURED {
        let modified = index % 2 == 0;
        if modified {
            s.type_text("a")?;
        } else {
            s.press("backspace")?;
        }
        s.wait_for("the change in the document", |st| {
            st["documents"]["tabs"][0][1] == Value::Bool(true)
        })?;
        git_at_rest(&mut s)?;
        drive::at_rest(&mut s, &mut run, "before the save")?;
        let before = applied(&s.state()?);
        s.press("ctrl-s")?;
        let reached = shown(&mut s, "git")?;
        let state = s.state()?;
        let git_run = &state["gitRun"];
        if applied(&state) != before + 1 {
            return Err(Failure::new(format!(
                "the save's Git result was not the one the window took: {git_run}"
            )));
        }
        let last = &git_run["last"];
        match last["error"].as_str() {
            Some(code) if fails(code) => {
                return Err(Failure::new(format!(
                    "Git refused the repository after a save ({code})"
                )));
            }
            Some(code) => refused.push(code.to_owned()),
            None => {
                about_the_file(last)?;
                let row = format!(" M {}", repository.saved());
                let changes = state["git"]["changes"].as_array().cloned();
                let shows = changes.map(|c| c.iter().any(|c| c == row.as_str()));
                if shows != Some(modified) {
                    return Err(Failure::new(format!(
                        "the snapshot after the save does not show it (modified: {modified}): {}",
                        state["git"]
                    )));
                }
            }
        }
        sample(&mut run, index, &reached);
        if index >= ASIDE {
            read(&mut run, "modified", modified.into());
            read_status(&mut run, last)?;
        }
    }
    run.notes.push(if refused.is_empty() {
        format!(
            "the saves showed {} modified and unmodified in turn, each by one status about it \
             alone; samples from Ctrl+S to the end of the first frame painted after the window \
             took it",
            fixtures::SAVED
        )
    } else {
        format!(
            "Git refused the status after the saves ({}); samples from Ctrl+S to the end of \
             the first frame painted after the window took the refusal",
            refused.join(", ")
        )
    });
    s.close()?;
    Ok(run)
}

/// The project opened with one file changed on disk, its Git panel shown, then per sample, the
/// window at rest: Refresh clicked, and the time from that click to the end of the first frame
/// painted after the window took the status it brought. The status must be about the whole
/// project and show that file and no other as modified; a refusal as a limit fails, and any
/// other is noted with its code.
fn git_refresh_in(
    executable: &Path,
    prepare: Prepare,
    repository: fixtures::Repository,
) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = repository_in(executable, prepare, repository, &mut run)?;
    let changed = s
        .project_folder()
        .map(|folder| folder.join(repository.saved()))
        .ok_or_else(|| Failure::new("the case has no project folder"))?;
    std::fs::write(&changed, b"alpha\nbeta\ndelta\n")
        .map_err(|e| Failure::new(format!("{}: {e}", repository.saved())))?;
    open_repository(&mut s, &mut run, repository.entries())?;
    s.click("code-activity-git")?;
    s.wait_for("the Git panel", |st| st["codeActivity"] == "git")?;
    let row = format!(" M {}", repository.saved());
    let mut refused = Vec::new();
    for index in 0..ASIDE + MEASURED {
        git_at_rest(&mut s)?;
        drive::at_rest(&mut s, &mut run, "before the refresh")?;
        let before = applied(&s.state()?);
        s.click("git-code-refresh")?;
        let reached = shown(&mut s, "git")?;
        let state = s.state()?;
        let git_run = &state["gitRun"];
        let last = &git_run["last"];
        // An application from before `scope` says none, and only had this one.
        let whole = last["scope"].as_str().is_none_or(|scope| scope == "full");
        if applied(&state) != before + 1 || !whole {
            return Err(Failure::new(format!(
                "the window did not take the one status Refresh asked for: {git_run}"
            )));
        }
        match last["error"].as_str() {
            Some("limit") => {
                return Err(Failure::new("the status was refused as a limit"));
            }
            Some(code) => refused.push(code.to_owned()),
            None if state["git"]["changes"] == serde_json::json!([row]) => {}
            None => {
                return Err(Failure::new(format!(
                    "the status does not show {row:?} alone: {}",
                    state["git"]
                )));
            }
        }
        sample(&mut run, index, &reached);
        if index >= ASIDE {
            read_status(&mut run, last)?;
        }
    }
    run.notes.push(if refused.is_empty() {
        format!(
            "each status of the whole project showed {} modified and nothing else; samples \
             from the click on Refresh to the end of the first frame painted after the window \
             took it",
            repository.saved()
        )
    } else {
        format!(
            "Git refused the status ({}); samples from the click on Refresh to the end of the \
             first frame painted after the window took the refusal",
            refused.join(", ")
        )
    });
    s.close()?;
    Ok(run)
}

/// A 64 KiB file opened from the Explorer to its first frame with the text.
pub fn open_file(executable: &Path) -> Result<Run, Failure> {
    open_file_in(executable, fixtures::open_small, fixtures::OPEN_SMALL)
}

/// The same with a 1 MiB file.
pub fn open_file_large(executable: &Path) -> Result<Run, Failure> {
    open_file_in(executable, fixtures::open_large, fixtures::OPEN_LARGE)
}

/// Per sample, one of the project's documents (`doc0.rs`, `doc1.rs`…, each opened once, in a
/// new editor), clicked in the Explorer with the window at rest: the time from that click to
/// the end of the first frame painted after its text went into the editor.
fn open_file_in(executable: &Path, prepare: Prepare, bytes: usize) -> Result<Run, Failure> {
    let launch = Launch {
        prepare: Some(prepare),
        ..Launch::PLAIN
    };
    let mut run = Run::default();
    let mut s = drive::open(executable, launch, &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, fixtures::OPENED)?;
    for index in 0..ASIDE + MEASURED {
        let name = format!("doc{index}.rs");
        let tree = s.tree()?;
        let row = element_named(&tree, "explorer-tree-row-", &name)
            .ok_or_else(|| Failure::new(format!("the Explorer shows no {name}")))?;
        drive::at_rest(&mut s, &mut run, "before the open")?;
        s.click(&row)?;
        let reached = shown(&mut s, "text")?;
        let state = s.wait_for(&format!("{name} open"), |st| {
            st["documents"]["active"] == name.as_str()
                && st["documents"]["busy"] == Value::Bool(false)
        })?;
        let length = state["documents"]["textLength"].as_u64().unwrap_or(0);
        if length == 0 || length > bytes as u64 {
            return Err(Failure::new(format!(
                "{name} shows {length} characters, not its text of {bytes} bytes"
            )));
        }
        sample(&mut run, index, &reached);
    }
    run.notes.push(format!(
        "{} documents of {bytes} bytes, each opened once from the Explorer with a click; \
         samples from the click to the end of the first frame painted after the text went \
         into its new editor",
        super::fixtures::OPENED
    ));
    s.close()?;
    Ok(run)
}
