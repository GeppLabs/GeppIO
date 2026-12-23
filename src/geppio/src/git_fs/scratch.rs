//! The temporary folders of the operations ([`super`]): where they are made, and the ones that an
//! earlier run left behind.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use geppio_core::git::{GitError, GitFailure};
use geppio_fs::path::native as paths;

use super::{R, host, write_new};
use crate::host_fs::plain_path;

/// The host's temporary folder as a canonical drive path.
pub(super) fn scratch_base() -> R<String> {
    let temp = std::fs::canonicalize(std::env::temp_dir())
        .map_err(|_| GitFailure::new(GitError::Unavailable))?;
    plain_path(&temp).ok_or(GitFailure::unsupported())
}

/// A new folder in `base`, created exclusively: [`COPY_PREFIX`] and ten hexadecimal digits.
pub(super) fn make_temporary(base: &str) -> R<String> {
    use std::hash::{BuildHasher as _, Hasher as _};
    for attempt in 0..16u32 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u32(attempt);
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        let suffix: String = format!("{:016x}", hasher.finish())[..10].to_owned();
        let path = paths::join(base, &format!("{COPY_PREFIX}{suffix}"));
        match std::fs::create_dir(host(&path)?) {
            Ok(()) => {
                #[cfg(test)]
                super::LAST_TEMPORARY.with(|t| *t.borrow_mut() = Some(path.clone()));
                // The marker lets a later run recognise this folder as its own leftover.
                if write_new(&paths::join(&path, COPY_MARKER), COPY_MARKER_TEXT).is_err() {
                    let _ = std::fs::remove_dir_all(host(&path)?);
                    return Err(GitError::Unavailable.into());
                }
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(GitError::Unavailable.into()),
        }
    }
    Err(GitError::Unavailable.into())
}

/// The private copies' folder prefix, marker file and its exact content.
const COPY_PREFIX: &str = "geppio-git-read-";
const COPY_MARKER: &str = "geppio-git-copy";
const COPY_MARKER_TEXT: &[u8] = b"geppio-git-copy v1\n";
/// A leftover is only removed once it is this old (an operation of another running instance
/// lasts at most its deadline plus the write's bound).
const STALE_AGE: Duration = Duration::from_secs(120);

/// When this process started using Git (set by the window's session at startup): copies
/// created before it can only be leftovers of earlier runs.
static STARTED: std::sync::OnceLock<std::time::SystemTime> = std::sync::OnceLock::new();
static SWEPT: AtomicBool = AtomicBool::new(false);

/// Records the process start for [`sweep_stale`] (first call wins).
pub fn note_start() {
    STARTED.get_or_init(std::time::SystemTime::now);
}

/// Removes, once per process, the private copies earlier runs left in `base` (a crash or a
/// forced exit skips the cleanup).
pub(super) fn sweep_once(base: &str) {
    if SWEPT.swap(true, Ordering::SeqCst) {
        return;
    }
    let started = *STARTED.get_or_init(std::time::SystemTime::now);
    sweep_stale(base, started, std::time::SystemTime::now());
}

/// The sweep: only direct `geppio-git-read-*` folders that are plain directories (never a
/// link or junction, which is not followed), carry this code's marker file with its exact
/// content, were created before `started` and were last written [`STALE_AGE`] before `now`.
/// Removal never follows links. Returns how many were removed.
pub(super) fn sweep_stale(
    base: &str,
    started: std::time::SystemTime,
    now: std::time::SystemTime,
) -> usize {
    let Some(entries) = host(base).ok().and_then(|b| std::fs::read_dir(b).ok()) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| n.starts_with(COPY_PREFIX)) else {
            continue;
        };
        let path = paths::join(base, name);
        let Ok(target) = host(&path) else {
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(&target) else {
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let old = |time: std::io::Result<std::time::SystemTime>, limit: std::time::SystemTime| {
            time.is_ok_and(|t| t < limit)
        };
        let fresh_limit = now.checked_sub(STALE_AGE).unwrap_or(std::time::UNIX_EPOCH);
        if !old(meta.created(), started) || !old(meta.modified(), fresh_limit) {
            continue;
        }
        let marker = paths::join(&path, COPY_MARKER);
        let plain = host(&marker)
            .ok()
            .and_then(|m| std::fs::symlink_metadata(m).ok())
            .is_some_and(|m| m.is_file() && !m.file_type().is_symlink() && m.len() < 64);
        let ours = plain
            && host(&marker)
                .ok()
                .and_then(|m| std::fs::read(m).ok())
                .is_some_and(|text| text == COPY_MARKER_TEXT);
        if ours && std::fs::remove_dir_all(&target).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
#[cfg(windows)]
mod tests {
    use super::super::exists;
    use super::super::tests::Fixture;
    use super::*;

    /// Only this code's own leftovers are swept: a marked plain folder created before the
    /// process started; never an unmarked or wrongly marked folder, never through a link.
    #[test]
    fn stale_private_copies_are_swept_without_following_links() {
        let Some(fixture) = Fixture::new("sweep") else {
            return;
        };
        let base = paths::join(&fixture.base, "temp");
        std::fs::create_dir(&base).unwrap();
        let folder = |name: &str, marker: Option<&[u8]>| {
            let path = paths::join(&base, name);
            std::fs::create_dir(&path).unwrap();
            if let Some(text) = marker {
                std::fs::write(paths::join(&path, COPY_MARKER), text).unwrap();
            }
            path
        };
        let ours = folder("geppio-git-read-ours", Some(COPY_MARKER_TEXT));
        let unmarked = folder("geppio-git-read-unmarked", None);
        let forged = folder("geppio-git-read-forged", Some(b"not ours\n"));
        let other = folder("outro-ours", Some(COPY_MARKER_TEXT));
        // A junction named like a copy, to a marked folder elsewhere: never entered.
        let elsewhere = paths::join(&fixture.base, "elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(paths::join(&elsewhere, COPY_MARKER), COPY_MARKER_TEXT).unwrap();
        let junction = paths::join(&base, "geppio-git-read-link");
        let linked = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J", &junction, &elsewhere])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        let now = std::time::SystemTime::now();
        // Created after this process started: nothing is touched.
        assert_eq!(sweep_stale(&base, now - Duration::from_secs(3600), now), 0);
        // As seen by a later process, an hour on.
        let later = now + Duration::from_secs(3600);
        assert_eq!(sweep_stale(&base, later, later), 1);
        assert!(!exists(&ours).unwrap());
        for kept in [&unmarked, &forged, &other] {
            assert!(exists(kept).unwrap(), "{kept}");
        }
        if linked {
            let _ = std::process::Command::new("cmd")
                .args(["/c", "rmdir", &junction])
                .status();
            assert!(exists(&paths::join(&elsewhere, COPY_MARKER)).unwrap());
        }
        // The copies the store makes carry the marker.
        let copy = make_temporary(&base).unwrap();
        assert_eq!(
            std::fs::read(paths::join(&copy, COPY_MARKER)).unwrap(),
            COPY_MARKER_TEXT
        );
    }
}
