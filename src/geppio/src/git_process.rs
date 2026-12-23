//! The fixed, isolated `git.exe`.
//!
//! - **Executable**: only `%ProgramW6432%` (else `%ProgramFiles%`, else `C:\Program Files`)
//!   `\Git\cmd\git.exe`, an ordinary file whose folder chain is a plain directory chain and
//!   whose canonical spelling is that same path. Never `PATH`, the current folder, a
//!   repository or anything a view supplies. Git for Windows hardlinks its launchers, so the
//!   link count is not checked for this one fixed file.
//! - **Environment**: exactly [`environment`]: a private temporary home, no system or global
//!   configuration, no system attributes, no optional locks, no replace objects, no prompt,
//!   no network protocol, no fetch of a missing object, literal pathspecs and the C locale;
//!   only `SystemRoot`, `WINDIR`, `TEMP` and `TMP` are inherited. `GIT_INDEX_FILE` and
//!   `GIT_OBJECT_DIRECTORY` are added only for destinations the caller validated ([`Io`]), and
//!   `GIT_ALTERNATE_OBJECT_DIRECTORIES` only for a command that reads ([`READS`]) and an
//!   object folder the caller checked: Git reads objects there and writes none.
//! - **Invocation**: [`run`] starts `git.exe --no-optional-locks --no-pager <args>` with
//!   exactly that environment, no shell, no window and the temporary home as its folder
//!   ([`geppio_platform::Child`]). Its piped standard streams are the only handles it
//!   inherits. Output is capped (stdout and stderr together), a deadline and a cancellation
//!   stop it, stderr is discarded unread by any view, and any exit code but 0 (or 1 for the
//!   one `check-ignore` query, and a [`query`]'s own code without output, which answers none)
//!   is a refusal. So is a pipe that cannot be read to its end. A command that reads may be
//!   asked for the first part of its output alone ([`first_part`]): past the cap the rest is
//!   read and dropped, and Git ends by itself.
//! - **Process tree**: the launcher starts suspended and joins a job before it runs, so a
//!   stop ends the real Git it starts too; when no job can be made nothing runs. A result is
//!   returned once both pipes closed, within the remaining time. A read's job is killed if
//!   the app closes; the index write's is not, and the caller gives the write its own bound
//!   instead of the operation's cancellation and deadline.
//! - **Memory**: the job also bounds what the whole tree commits ([`Bounds::memory`]). Git
//!   then ends by itself; a run the bound refused memory is a limit whatever its exit code,
//!   since the launcher answers 1, Git's "none", when it cannot start the real Git.
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use geppio_core::explorer::store;
use geppio_core::git::limits::QUESTION;
use geppio_core::git::{GitError, GitFailure};
use geppio_core::host::Expect;
use geppio_fs::path::native as paths;
use geppio_platform::{Child, ChildSpec, ProcessError};

use crate::host_fs::{HostFs, plain_path, verbatim};

/// The arguments every invocation starts with.
pub const FIXED_ARGS: [&str; 2] = ["--no-optional-locks", "--no-pager"];

/// The trailing arguments of the only query that reads pathname records from stdin and
/// may exit with 1 (no match).
pub const IGNORE_QUERY: [&str; 4] = ["check-ignore", "--no-index", "--stdin", "-z"];

/// The commands that may be told where the repository's objects are ([`Io::reads`]): each only
/// reads. A command that writes objects would refresh the times of those it finds there.
pub const READS: [&str; 10] = [
    "cat-file",
    "diff-tree",
    "for-each-ref",
    "log",
    "ls-files",
    "ls-tree",
    "rev-parse",
    "show-ref",
    "status",
    "symbolic-ref",
];

/// The fixed executable's path from the environment (`resolveGitExecutable`'s join).
pub fn executable_path(lookup: impl Fn(&str) -> Option<String>) -> String {
    let base = lookup("ProgramW6432")
        .or_else(|| lookup("ProgramFiles"))
        .unwrap_or_else(|| r"C:\Program Files".to_owned());
    let base = base.trim_end_matches(['\\', '/']);
    format!(r"{base}\Git\cmd\git.exe")
}

/// `resolveGitExecutable`: the fixed path, checked; anything else is [`GitError::Missing`].
pub fn resolve_executable() -> Result<String, GitFailure> {
    if !cfg!(windows) {
        return Err(GitError::Missing.into());
    }
    let path = executable_path(|key| std::env::var(key).ok());
    let missing = || GitFailure::new(GitError::Missing);
    if !paths::lexical(&path) {
        return Err(missing());
    }
    let folder = paths::parent(&path).ok_or_else(missing)?;
    store::inspect(folder, Expect::Directory, &mut HostFs).map_err(|_| missing())?;
    let host = verbatim(&path).map_err(|_| missing())?;
    let meta = std::fs::symlink_metadata(&host).map_err(|_| missing())?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(missing());
    }
    let canonical = std::fs::canonicalize(&host)
        .ok()
        .and_then(|c| plain_path(&c))
        .ok_or_else(missing)?;
    if canonical.to_lowercase() != path.to_lowercase() {
        return Err(missing());
    }
    Ok(path)
}

/// `gitEnvironment(home)`: the whole environment of a Git process.
pub fn environment(home: &str, lookup: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = [
        ("HOME", home),
        ("USERPROFILE", home),
        ("XDG_CONFIG_HOME", home),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_SYSTEM", "NUL"),
        ("GIT_CONFIG_GLOBAL", "NUL"),
        ("GIT_ATTR_NOSYSTEM", "1"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_ALLOW_PROTOCOL", ""),
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_LITERAL_PATHSPECS", "1"),
        ("LC_ALL", "C"),
        ("LANG", "C"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP"] {
        if let Some(value) = lookup(key).filter(|v| !v.is_empty()) {
            env.push((key.to_owned(), value));
        }
    }
    env
}

/// What one invocation may use before it is stopped.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// Bytes of output, stdout and stderr together.
    pub output: usize,
    pub time: Duration,
    /// Bytes of memory the launcher and what it starts commit together.
    pub memory: usize,
}

/// What a command reads and where it may write besides the private metadata: the stdin
/// bytes, the checked object folder a reading command finds the repository's objects in, and
/// the validated real index and object folder of the one index write.
#[derive(Clone, Copy, Debug, Default)]
pub struct Io<'a> {
    pub input: &'a [u8],
    /// Only for one of [`READS`], and never with a destination of the write.
    pub reads: Option<&'a str>,
    pub index: Option<&'a str>,
    pub objects: Option<&'a str>,
    /// The `check-ignore` pathname query (exit 1 allowed, no literal pathspecs).
    pub ignore_query: bool,
}

/// An invocation's full argument list and environment.
pub type Invocation = (Vec<String>, Vec<(String, String)>);

/// Whether `command` is one of [`READS`] without what would make it write: an output file, or
/// a reference to change. What follows a `--` is a path, whatever it looks like.
fn only_reads(command: &[&str]) -> bool {
    let Some((name, rest)) = command.split_first() else {
        return false;
    };
    let mut options = rest.iter().take_while(|arg| **arg != "--");
    READS.contains(name)
        && !options.any(|arg| arg.starts_with("--out"))
        && (*name != "symbolic-ref" || rest == ["-q", "HEAD"])
}

/// The full argument list and environment of one invocation, after the fixed checks.
pub fn invocation(
    args: &[String],
    home: &str,
    io: &Io<'_>,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<Invocation, GitFailure> {
    if io.ignore_query {
        let tail = args.len().checked_sub(4).map(|at| &args[at..]);
        let exact = tail.is_some_and(|tail| tail.iter().map(String::as_str).eq(IGNORE_QUERY));
        if !exact || io.index.is_some() || io.objects.is_some() || io.input.len() > QUESTION {
            return Err(GitError::Invalid.into());
        }
    }
    if let Some(folder) = io.reads {
        // The command is what follows the options that hold their value (`--git-dir=…`): the
        // value of any other option (`-C <folder>`) could pass for it.
        let options = args
            .iter()
            .take_while(|arg| arg.starts_with("--") && arg.contains('='));
        let command: Vec<&str> = args[options.count()..].iter().map(String::as_str).collect();
        let reads = only_reads(&command);
        let writes = io.index.is_some() || io.objects.is_some();
        if !reads || writes || io.ignore_query || folder.contains(['"', '\n', '\0']) {
            return Err(GitError::Invalid.into());
        }
    }
    let mut env = environment(home, lookup);
    if io.ignore_query {
        // check-ignore reads literal pathname records, not pathspecs; Git refuses
        // GIT_LITERAL_PATHSPECS for this command. Every other command keeps it.
        env.retain(|(k, _)| k != "GIT_LITERAL_PATHSPECS");
    }
    if let Some(folder) = io.reads {
        // One quoted entry, so a `;` in the path does not end it; `/` needs no escape there.
        env.push((
            "GIT_ALTERNATE_OBJECT_DIRECTORIES".to_owned(),
            format!("\"{}\"", folder.replace('\\', "/")),
        ));
    }
    if let Some(index) = io.index {
        env.push(("GIT_INDEX_FILE".to_owned(), index.to_owned()));
    }
    if let Some(objects) = io.objects {
        env.push(("GIT_OBJECT_DIRECTORY".to_owned(), objects.to_owned()));
    }
    let mut full: Vec<String> = FIXED_ARGS.iter().map(|a| (*a).to_owned()).collect();
    full.extend(args.iter().cloned());
    Ok((full, env))
}

/// Reads a pipe to its end, keeping what comes before the combined `total` reaches `cap`
/// bytes; past the cap it raises `over`. A read that fails is not the end: what came before it
/// could pass for all that Git printed.
fn drain(
    mut pipe: impl std::io::Read,
    keep: bool,
    total: Arc<AtomicUsize>,
    cap: usize,
    over: Arc<AtomicBool>,
) -> io::Result<Vec<u8>> {
    let mut kept = Vec::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => return Ok(kept),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
            Ok(n) => {
                let before = total.fetch_add(n, Ordering::SeqCst);
                let room = cap.saturating_sub(before);
                if n > room {
                    over.store(true, Ordering::SeqCst);
                }
                if keep {
                    kept.extend_from_slice(&buffer[..n.min(room)]);
                }
            }
        }
    }
}

/// `runGit`: one invocation of the fixed executable (see the module documentation). The
/// output is stdout; stderr is counted against the cap and dropped.
pub fn run(
    executable: &str,
    args: &[String],
    home: &Path,
    cancelled: &dyn Fn() -> bool,
    bounds: Bounds,
    io: Io<'_>,
) -> Result<Vec<u8>, GitFailure> {
    let ignore_query = io.ignore_query;
    let (status, stdout, _) = execute(executable, args, home, cancelled, bounds, (io, false))?;
    if accepted(status, ignore_query) {
        Ok(stdout)
    } else {
        Err(GitError::Unavailable.into())
    }
}

/// [`run`] for a command that only reads, with no input and the object folder it reads in
/// (`reads`, as [`Io::reads`]), whose output may pass its bound ([`Bounds::output`]): the
/// first part of it, and whether that is not all. Git ends by itself either way, and its exit
/// code still decides.
pub fn first_part(
    executable: &str,
    args: &[String],
    home: &Path,
    cancelled: &dyn Fn() -> bool,
    bounds: Bounds,
    reads: &str,
) -> Result<(Vec<u8>, bool), GitFailure> {
    let io = Io {
        reads: Some(reads),
        ..Io::default()
    };
    match execute(executable, args, home, cancelled, bounds, (io, true))? {
        (Some(0), stdout, cut) => Ok((stdout, cut)),
        _ => Err(GitError::Unavailable.into()),
    }
}

/// [`run`] for a query that reads only and may answer none, with no input and the object
/// folder it may read in (`reads`, as [`Io::reads`]): its output, or `None` when it exits
/// with `none` (never 0) and prints nothing on its output (`symbolic-ref -q HEAD` on a
/// detached `HEAD` and `rev-parse --verify -q HEAD` on an unborn branch exit with 1,
/// `show-ref --exists` of a missing reference with 2).
pub fn query(
    executable: &str,
    args: &[String],
    home: &Path,
    cancelled: &dyn Fn() -> bool,
    bounds: Bounds,
    none: i32,
    reads: Option<&str>,
) -> Result<Option<Vec<u8>>, GitFailure> {
    let io = Io {
        reads,
        ..Io::default()
    };
    let (status, stdout, _) = execute(executable, args, home, cancelled, bounds, (io, false))?;
    answer(status, stdout, none)
}

/// A [`query`]'s answer: its output on 0, none on `none` without output, else a refusal.
fn answer(code: Option<i32>, stdout: Vec<u8>, none: i32) -> Result<Option<Vec<u8>>, GitFailure> {
    match code {
        Some(0) => Ok(Some(stdout)),
        Some(code) if code == none && stdout.is_empty() => Ok(None),
        _ => Err(GitError::Unavailable.into()),
    }
}

/// One invocation to its end: its exit code, its stdout and whether that is not all of it, or
/// the failure that stopped it. An output past its bound is a limit, unless its `first` part
/// was asked for.
fn execute(
    executable: &str,
    args: &[String],
    home: &Path,
    cancelled: &dyn Fn() -> bool,
    bounds: Bounds,
    (io, first): (Io<'_>, bool),
) -> Result<(Option<i32>, Vec<u8>, bool), GitFailure> {
    let Bounds {
        output: cap,
        time: timeout,
        memory,
    } = bounds;
    if cancelled() {
        return Err(GitFailure::stale());
    }
    let home_text = home.to_str().ok_or(GitFailure::new(GitError::Invalid))?;
    let (args, env) = invocation(args, home_text, &io, |key| std::env::var(key).ok())?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // The index write's job is not killed when the app closes: a started write finishes
    // (bounded by its own timeout). Without a job nothing runs (fail closed).
    let write = io.index.is_some();
    let mut child = Child::spawn(&ChildSpec {
        application: executable,
        arguments: &args,
        environment: &env,
        directory: home_text,
        ends_with_owner: !write,
        memory: Some(memory),
    })
    .map_err(|_| GitFailure::new(GitError::Unavailable))?;
    let total = Arc::new(AtomicUsize::new(0));
    let over = Arc::new(AtomicBool::new(false));
    let (stdin, stdout, stderr) = (child.take_input(), child.take_output(), child.take_errors());
    let input = io.input.to_vec();
    // An early refusal can close stdin before the input is written: the exit decides.
    let writer = stdin.map(|mut pipe| {
        std::thread::spawn(move || {
            let _ = pipe.write_all(&input);
        })
    });
    let reader = |pipe: Option<_>, keep: bool| {
        let (total, over) = (total.clone(), over.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        if let Some(pipe) = pipe {
            std::thread::spawn(move || {
                let _ = sender.send(drain(pipe, keep, total, cap, over));
            });
        } else {
            let _ = sender.send(Ok(Vec::new()));
        }
        receiver
    };
    let out = reader(
        stdout.map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
        true,
    );
    let err = reader(
        stderr.map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
        false,
    );
    let started = Instant::now();
    let mut failure: Option<GitError> = None;
    let mut wait = Duration::from_millis(1);
    let status = loop {
        let stop = if cancelled() {
            Some(GitError::Stale)
        } else if !first && over.load(Ordering::SeqCst) {
            Some(GitError::Limit)
        } else if started.elapsed() > timeout {
            Some(GitError::Timeout)
        } else {
            None
        };
        let stop_tree = |child: &Child| {
            // The whole tree: the launcher alone would leave the real Git running.
            child.terminate();
            child.kill();
            child.wait().ok()
        };
        if let Some(kind) = stop {
            failure = Some(kind);
            break stop_tree(&child);
        }
        match child.try_wait() {
            Ok(Some(code)) => break Some(code),
            Ok(None) => {
                std::thread::sleep(wait);
                wait = (wait * 2).min(Duration::from_millis(8));
            }
            Err(_) => {
                failure = Some(GitError::Unavailable);
                break stop_tree(&child);
            }
        }
    };
    // The result waits for both pipes to close, i.e. for the
    // whole tree to end (the job ended it on a stop), within the remaining time (at least a
    // short grace for a tree that was just ended). Past it the tree is ended: a timeout.
    let bound = |started: Instant| {
        timeout
            .saturating_sub(started.elapsed())
            .max(Duration::from_secs(2))
    };
    let stdout = out.recv_timeout(bound(started));
    let stderr = err.recv_timeout(bound(started));
    let (Ok(stdout), Ok(stderr)) = (stdout, stderr) else {
        child.terminate();
        child.kill();
        return Err(failure.unwrap_or(GitError::Timeout).into());
    };
    let refused = child.memory_refused();
    // A read's tree ends with its owner: anything of it still running ends now. A write's is
    // left to finish.
    drop(child);
    if let Some(writer) = writer
        && writer.is_finished()
    {
        let _ = writer.join();
    }
    let over = over.load(Ordering::SeqCst);
    if over && !first {
        failure.get_or_insert(GitError::Limit);
    }
    let read = stderr.and(stdout);
    ended(failure, refused, status, read).map(|(code, stdout)| (code, stdout, over))
}

/// How a run whose pipes closed ended: what stopped it, a limit when it was `refused` memory,
/// whatever its code, or its code and what was `read` of its output. Without an answer on the
/// memory, or with a pipe that was not read to its end, there is none on the run.
fn ended(
    failure: Option<GitError>,
    refused: Result<bool, ProcessError>,
    code: Option<i32>,
    read: io::Result<Vec<u8>>,
) -> Result<(Option<i32>, Vec<u8>), GitFailure> {
    match (failure, refused, read) {
        (Some(kind), ..) => Err(kind.into()),
        (None, Ok(true), _) => Err(GitFailure::limit()),
        (None, Ok(false), Ok(stdout)) => Ok((code, stdout)),
        (None, Err(_), _) | (None, _, Err(_)) => Err(GitError::Unavailable.into()),
    }
}

/// Whether Git's exit code is a result: 0, or 1 (no match) for the `check-ignore` query. A
/// process the application terminated ([`geppio_platform::TERMINATED_EXIT_CODE`]), a missing
/// code and anything else are refusals.
fn accepted(code: Option<i32>, ignore_query: bool) -> bool {
    match code {
        Some(0) => true,
        Some(1) => ignore_query,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(key: &str) -> Option<String> {
        match key {
            "SystemRoot" => Some(r"C:\Windows".into()),
            "WINDIR" => Some(r"C:\Windows".into()),
            "TEMP" => Some(r"C:\T".into()),
            "TMP" => Some(String::new()),
            "PATH" | "GIT_DIR" | "GIT_CONFIG_PARAMETERS" | "HOME" => Some("leak".into()),
            "ProgramW6432" => Some(r"D:\Programas\".into()),
            "ProgramFiles" => Some(r"E:\x86".into()),
            _ => None,
        }
    }

    #[test]
    fn only_git_results_are_accepted() {
        assert!(accepted(Some(0), false) && accepted(Some(0), true));
        assert!(accepted(Some(1), true));
        assert!(!accepted(Some(1), false));
        for ignore_query in [false, true] {
            assert!(!accepted(
                Some(geppio_platform::TERMINATED_EXIT_CODE),
                ignore_query
            ));
            assert!(!accepted(Some(128), ignore_query));
            assert!(!accepted(None, ignore_query));
        }
        // A query answers none only on its own code, without output.
        assert_eq!(
            answer(Some(0), b"x\n".to_vec(), 1),
            Ok(Some(b"x\n".to_vec()))
        );
        assert_eq!(answer(Some(0), Vec::new(), 1), Ok(Some(Vec::new())));
        assert_eq!(answer(Some(1), Vec::new(), 1), Ok(None));
        assert_eq!(answer(Some(2), Vec::new(), 2), Ok(None));
        let refused = Err(GitFailure::new(GitError::Unavailable));
        assert_eq!(answer(Some(1), b"x".to_vec(), 1), refused);
        assert_eq!(answer(Some(1), Vec::new(), 2), refused);
        assert_eq!(answer(Some(2), Vec::new(), 1), refused);
        for none in [1, 2] {
            assert_eq!(answer(Some(128), Vec::new(), none), refused);
            assert_eq!(
                answer(
                    Some(geppio_platform::TERMINATED_EXIT_CODE),
                    Vec::new(),
                    none
                ),
                refused
            );
            assert_eq!(answer(None, Vec::new(), none), refused);
        }
    }

    /// The launcher answers 1 when it has no memory to start the real Git, a write can say
    /// anything after a refusal: the refusal decides, not the code.
    #[test]
    fn a_refused_run_is_a_limit_whatever_its_code() {
        for code in [Some(0), Some(1), Some(2), Some(128), None] {
            let refused = ended(None, Ok(true), code, Ok(Vec::new()));
            assert_eq!(refused, Err(GitFailure::limit()), "{code:?}");
            let plain = ended(None, Ok(false), code, Ok(b"x".to_vec()));
            assert_eq!(plain, Ok((code, b"x".to_vec())));
            let unknown = ended(None, Err(ProcessError::Os(6)), code, Ok(Vec::new()));
            assert_eq!(unknown, Err(GitError::Unavailable.into()), "{code:?}");
            let unread = ended(None, Ok(false), code, Err(io::ErrorKind::Other.into()));
            assert_eq!(unread, Err(GitError::Unavailable.into()), "{code:?}");
        }
        // What stopped the run first is what it reports.
        for refused in [Ok(true), Ok(false), Err(ProcessError::Os(6))] {
            let unread = Err(io::ErrorKind::Other.into());
            let stopped = ended(Some(GitError::Stale), refused, Some(0), unread);
            assert_eq!(stopped, Err(GitFailure::stale()));
        }
        // Without the refusal, that 1 is an answer: none.
        let (code, stdout) = ended(None, Ok(false), Some(1), Ok(Vec::new())).unwrap();
        assert_eq!(answer(code, stdout, 1), Ok(None));
    }

    /// What is kept ends exactly at the cap, wherever the pipe's pieces end, so the first
    /// part of the same output is always the same.
    #[test]
    fn a_pipe_is_kept_up_to_the_cap() {
        /// Gives at most seven bytes at a time.
        struct Slow<'a>(&'a [u8]);
        impl std::io::Read for Slow<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                let most = buffer.len().min(7);
                std::io::Read::read(&mut self.0, &mut buffer[..most])
            }
        }
        let bytes: Vec<u8> = (0..100).collect();
        for (cap, passed) in [
            (0, true),
            (50, true),
            (99, true),
            (100, false),
            (101, false),
        ] {
            let (total, over) = (Arc::default(), Arc::default());
            let kept = drain(
                Slow(&bytes),
                true,
                Arc::clone(&total),
                cap,
                Arc::clone(&over),
            );
            assert_eq!(kept.unwrap(), bytes[..cap.min(100)], "{cap}");
            assert_eq!(over.load(Ordering::SeqCst), passed, "{cap}");
            assert_eq!(total.load(Ordering::SeqCst), 100, "read to its end");
        }
    }

    /// What came before a read that failed is never taken for the output, not even for its
    /// first part. A read that was only interrupted goes on.
    #[test]
    fn a_pipe_that_fails_is_not_at_its_end() {
        /// Gives each of these in turn, then the end.
        struct Told(Vec<Result<&'static [u8], io::ErrorKind>>);
        impl io::Read for Told {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                let bytes = self.0.remove(0)?;
                buffer[..bytes.len()].copy_from_slice(bytes);
                Ok(bytes.len())
            }
        }
        let read = |pieces: &[Result<&'static [u8], io::ErrorKind>], cap: usize| {
            let pipe = Told(pieces.to_vec());
            drain(pipe, true, Arc::default(), cap, Arc::default()).map_err(|error| error.kind())
        };
        let (other, interrupted) = (io::ErrorKind::Other, io::ErrorKind::Interrupted);
        for cap in [2, 100] {
            assert_eq!(read(&[Ok(b"one"), Err(other), Ok(b"two")], cap), Err(other));
        }
        let whole = read(&[Ok(b"one"), Err(interrupted), Ok(b"two")], 100);
        assert_eq!(whole, Ok(b"onetwo".to_vec()));
    }

    #[test]
    fn the_executable_is_only_the_fixed_installation() {
        assert_eq!(executable_path(lookup), r"D:\Programas\Git\cmd\git.exe");
        assert_eq!(
            executable_path(|k| (k == "ProgramFiles").then(|| r"C:\PF".to_owned())),
            r"C:\PF\Git\cmd\git.exe"
        );
        assert_eq!(
            executable_path(|_| None),
            r"C:\Program Files\Git\cmd\git.exe"
        );
    }

    #[test]
    fn the_environment_has_exactly_the_expected_variables() {
        let env = environment(r"C:\T\geppio-git-read-1", lookup);
        let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            [
                "HOME",
                "USERPROFILE",
                "XDG_CONFIG_HOME",
                "GIT_CONFIG_NOSYSTEM",
                "GIT_CONFIG_SYSTEM",
                "GIT_CONFIG_GLOBAL",
                "GIT_ATTR_NOSYSTEM",
                "GIT_OPTIONAL_LOCKS",
                "GIT_NO_REPLACE_OBJECTS",
                "GIT_TERMINAL_PROMPT",
                "GIT_ALLOW_PROTOCOL",
                "GIT_NO_LAZY_FETCH",
                "GIT_LITERAL_PATHSPECS",
                "LC_ALL",
                "LANG",
                "SystemRoot",
                "WINDIR",
                "TEMP",
            ]
        );
        let value = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(value("HOME"), Some(r"C:\T\geppio-git-read-1"));
        assert_eq!(value("GIT_CONFIG_GLOBAL"), Some("NUL"));
        assert_eq!(value("GIT_ALLOW_PROTOCOL"), Some(""));
        assert_eq!(value("GIT_NO_LAZY_FETCH"), Some("1"));
        assert_eq!(value("PATH"), None);
        assert_eq!(value("TMP"), None, "an empty inherited value is not passed");
    }

    #[test]
    fn invocations_add_only_validated_destinations() {
        let args: Vec<String> = ["status", "--porcelain=v1"].map(String::from).to_vec();
        let (full, env) = invocation(&args, r"C:\H", &Io::default(), lookup).unwrap();
        assert_eq!(
            full,
            [
                "--no-optional-locks",
                "--no-pager",
                "status",
                "--porcelain=v1"
            ]
        );
        assert!(
            !env.iter()
                .any(|(k, _)| k == "GIT_INDEX_FILE" || k == "GIT_OBJECT_DIRECTORY")
        );
        let write = Io {
            input: b"patch",
            index: Some(r"C:\r\.git\index"),
            objects: Some(r"C:\r\.git\objects"),
            ..Io::default()
        };
        let (_, env) = invocation(&args, r"C:\H", &write, lookup).unwrap();
        assert!(env.contains(&("GIT_INDEX_FILE".into(), r"C:\r\.git\index".into())));
        assert!(env.contains(&("GIT_OBJECT_DIRECTORY".into(), r"C:\r\.git\objects".into())));
        // The ignore query: exact tail, no destinations, bounded input, no literal pathspecs.
        let query: Vec<String> = ["-C", r"C:\r", "check-ignore", "--no-index", "--stdin", "-z"]
            .map(String::from)
            .to_vec();
        let ignore = Io {
            input: b"a\0",
            ignore_query: true,
            ..Io::default()
        };
        let (_, env) = invocation(&query, r"C:\H", &ignore, lookup).unwrap();
        assert!(!env.iter().any(|(k, _)| k == "GIT_LITERAL_PATHSPECS"));
        assert!(invocation(&args, r"C:\H", &ignore, lookup).is_err());
        let redirected = Io {
            index: Some("x"),
            ..ignore
        };
        assert!(invocation(&query, r"C:\H", &redirected, lookup).is_err());
        let big = vec![b'a'; QUESTION + 1];
        let oversized = Io {
            input: &big,
            ..ignore
        };
        assert!(invocation(&query, r"C:\H", &oversized, lookup).is_err());
    }

    /// The repository's object folder is named to the commands that only read, as one quoted
    /// entry whatever characters its path has, and never to a command that writes, to the
    /// ignore query or beside a destination of the write.
    #[test]
    fn only_reading_commands_are_told_where_the_objects_are() {
        const NAME: &str = "GIT_ALTERNATE_OBJECT_DIRECTORIES";
        let args = |command: &[&str]| -> Vec<String> {
            let base = [r"--git-dir=C:\H\repository", r"--work-tree=C:\r"];
            base.iter()
                .chain(command)
                .map(|a| (*a).to_owned())
                .collect()
        };
        let folder = r"C:\a;b\ação #1\.git\objects";
        let io = Io {
            reads: Some(folder),
            ..Io::default()
        };
        for command in [
            &["cat-file", "--batch"][..],
            &["cat-file", "-e", "HEAD"],
            &["diff-tree", "-r", "-z", "HEAD"],
            &["for-each-ref", "--format=%(refname)"],
            &["log", "--first-parent", "--format=%H"],
            &["ls-files", "-t", "--stage", "-z"],
            &["ls-tree", "-z", "HEAD", "--", "a.txt"],
            &["ls-tree", "-z", "HEAD", "--", "--output=a.txt"],
            &["rev-parse", "--verify", "-q", "HEAD^{commit}"],
            &["show-ref", "--exists", "refs/heads/main"],
            &["status", "--porcelain=v2", "--branch", "-z"],
            &["symbolic-ref", "-q", "HEAD"],
        ] {
            let (_, env) = invocation(&args(command), r"C:\H", &io, lookup).unwrap();
            let named: Vec<&str> = env
                .iter()
                .filter(|(k, _)| k == NAME)
                .map(|(_, v)| v.as_str())
                .collect();
            assert_eq!(named, ["\"C:/a;b/ação #1/.git/objects\""], "{command:?}");
            assert!(!env.iter().any(|(k, _)| k == "GIT_OBJECT_DIRECTORY"));
        }
        let refused = Err(GitFailure::new(GitError::Invalid));
        let invoke =
            |command: &[&str], io: &Io<'_>| invocation(&args(command), r"C:\H", io, lookup);
        for command in [
            &["hash-object", "-w", "--stdin"][..],
            &["-C", r"C:\r", "hash-object", "-w", "--stdin"],
            &["update-index", "--add"],
            &["update-index", "--add", "-z", "--stdin"],
            &["write-tree"],
            &["apply", "--cached"],
            &["-C", r"C:\r", "check-ignore", "--no-index", "--stdin", "-z"],
            &["-C", "status", "write-tree"],
            &["update-index", "--skip-worktree", "-z", "--stdin"],
            // Reading commands that would write a file or a reference.
            &["log", r"--output=C:\x"],
            &["log", r"--output=C:\x", "--", "a.txt"],
            &["diff-tree", "HEAD", "--output", r"C:\x"],
            &["symbolic-ref", "HEAD", "refs/heads/x"],
            &["symbolic-ref", "-q", "HEAD", "refs/heads/x"],
            &["symbolic-ref", "--delete", "HEAD"],
            &["--version"],
        ] {
            assert_eq!(invoke(command, &io), refused, "{command:?}");
        }
        for wrong in [
            Io {
                index: Some(r"C:\r\.git\index"),
                ..io
            },
            Io {
                objects: Some(folder),
                ..io
            },
            Io {
                reads: Some("C:\\a\"b"),
                ..io
            },
        ] {
            assert_eq!(invoke(&["status"], &wrong), refused, "{wrong:?}");
        }
        let (_, env) = invoke(&["status"], &Io::default()).unwrap();
        assert!(!env.iter().any(|(k, _)| k == NAME));
    }
}
