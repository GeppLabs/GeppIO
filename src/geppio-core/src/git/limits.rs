//! `GIT_LIMITS` and `GIT_HISTORY_LIMITS`.

/// Changed files in one snapshot.
pub const ENTRIES: usize = 512;
/// Bytes of one Git command's combined output (stdout and stderr).
pub const OUTPUT: usize = 512 * 1024;
/// Bytes per compared or staged text.
pub const TEXT: usize = 256 * 1024;
/// Bytes of copied metadata.
pub const METADATA: usize = 64 * 1024 * 1024;
/// Combined metadata and working-tree entries.
pub const NODES: usize = 20_000;
/// The whole operation's deadline in milliseconds.
pub const TIMEOUT_MS: u64 = 15_000;
/// Bytes of memory one Git command may commit with the programs it starts. The largest run
/// measured on a repository within the limits above took 307 MiB; a small prepared one can
/// make Git ask for gigabytes a second.
pub const MEMORY: usize = 1024 * 1024 * 1024;

/// Files one status asked about some files alone takes.
pub const SCOPED_PATHS: usize = 64;
/// UTF-16 units of their names on its command line; the system takes 32,767 of a whole line.
pub const SCOPED_UNITS: usize = 24_000;
/// The largest index kept in memory for those questions, in bytes, and written to the private
/// folder of each. At the most files that Git's listing may name here it takes about 1 MiB; what
/// makes it larger is an extension.
pub const BASE_INDEX: usize = 8 * 1024 * 1024;

/// Commits per history page.
pub const HISTORY_PAGE: usize = 50;
/// Commits in one history snapshot.
pub const HISTORY_COMMITS: usize = 500;
/// Bytes of one commit object.
pub const HISTORY_COMMIT_BYTES: usize = 64 * 1024;
/// Changed files of an expanded commit.
pub const HISTORY_FILES: usize = 512;
/// Bytes of one serialized page.
pub const HISTORY_PAGE_BYTES: usize = 512 * 1024;
/// Bytes of retained history.
pub const HISTORY_RETAINED_BYTES: usize = 2 * 1024 * 1024;
