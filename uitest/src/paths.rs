//! Where the runner finds the application and keeps its results.
use std::path::{Path, PathBuf};

/// The command that builds the automation build the runner drives.
pub const BUILD_COMMAND: &str =
    "cargo build --locked --profile uitest -p geppio --features automation";

/// The command that builds the optimised test build that `perf` drives.
pub const PERF_BUILD_COMMAND: &str =
    "cargo build --locked --profile perf -p geppio --features automation";

/// The optimised test build of the repository at `root`, which `perf` drives.
pub fn perf_executable(root: &Path) -> PathBuf {
    root.join("target").join("perf").join("geppio.exe")
}

/// The ignored folder of the results of `perf`.
pub fn perf_results(root: &Path) -> PathBuf {
    root.join(".local").join("perf")
}

/// The repository's folders the runner reads and writes.
#[derive(Clone, Debug)]
pub struct Paths {
    /// The automation build of the application.
    pub executable: PathBuf,
    /// The tracked semantic baselines: `<case>/<name>.json`.
    pub baselines: PathBuf,
    /// The ignored folder of this run's captures, `<case>/<name>.png`, when the run takes
    /// them (`--captures`).
    pub captures: Option<PathBuf>,
}

impl Paths {
    /// The paths of the repository at `root`; `run` names this run's capture folder when it
    /// takes captures.
    pub fn new(root: &Path, run: Option<&str>) -> Self {
        Self {
            executable: root.join("target").join("uitest").join("geppio.exe"),
            baselines: root.join("tests").join("ui").join("baselines"),
            captures: run.map(|run| root.join(".local").join("ui").join(run)),
        }
    }

    /// The repository this runner was built from.
    pub fn repository() -> PathBuf {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        manifest.parent().unwrap_or(manifest).to_path_buf()
    }
}

/// This run's name: `run-<seconds since 1970>`, so runs sort by time.
pub fn run_name() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("run-{seconds}")
}

/// Capture folders kept under `.local/ui`. A capture is about 4 MB and a full run takes more
/// than a hundred, so only the newest two runs stay: enough to compare one tree with another.
pub const RUNS_KEPT: usize = 2;

/// Removes the oldest `run-*` folders beside this run's, keeping the newest [`RUNS_KEPT`]
/// (this run included). The names sort by time. Failures are ignored: it is housekeeping.
pub fn prune_runs(captures: &Path) {
    let Some(parent) = captures.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let mut runs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("run-"))
        })
        .collect();
    runs.sort();
    let excess = runs.len().saturating_sub(RUNS_KEPT.saturating_sub(1));
    for path in runs.into_iter().take(excess) {
        if path != captures {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}
