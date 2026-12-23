//! The bounds of a Git operation and of the history.

/// Changed files in one snapshot.
pub const ENTRIES: usize = 512;
/// Bytes of one Git command's combined output (stdout and stderr).
pub const OUTPUT: usize = 512 * 1024;
/// Bytes of one status's output: as many of its rows as may be shown, each with its modes and
/// object names, beside the [`OUTPUT`] of their paths.
pub const STATUS_OUTPUT: usize = OUTPUT + ENTRIES * 256;
/// Bytes per compared or staged text.
pub const TEXT: usize = 256 * 1024;
/// Bytes of the metadata one operation reads: what it copies, and the index.
pub const METADATA: usize = 64 * 1024 * 1024;
/// Bytes of the names of an index's entries and of the folders they are in, each folder once:
/// what an operation keeps of them; and, on their own, of the names of the folders and links it
/// finds in the working tree. At the most entries of an operation ([`NODES`]) it is 167 bytes
/// for each, folders included, more than a project's take; a small index can stand for
/// gigabytes.
pub const NAMES: usize = 32 * 1024 * 1024;
/// Bytes of Git's listing of such an index: each row has its mark, its mode, its object's name
/// and its stage beside the name.
pub const LISTING: usize = NAMES + NODES * 128;
/// Entries of the metadata and of the working tree together; and, on their own, of an index.
pub const NODES: usize = 200_000;
/// Bytes of the names Git is asked about at once, whether it ignores them: as many as the walk
/// of the working tree may find, each with the zero that ends it.
pub const QUESTION: usize = NAMES + NODES;
/// The whole operation's deadline in milliseconds.
pub const TIMEOUT_MS: u64 = 15_000;
/// Bytes of memory one Git command may commit with the programs it starts. A status that converts
/// the line ends of a text of 300 MiB takes 307 MiB; a small prepared repository can make Git
/// ask for gigabytes a second.
pub const MEMORY: usize = 1024 * 1024 * 1024;

/// Files one status asked about some files alone takes.
pub const SCOPED_PATHS: usize = 64;
/// UTF-16 units of their names on its command line; the system takes 32,767 of a whole line.
pub const SCOPED_UNITS: usize = 24_000;
/// The largest index kept in memory for those questions, in bytes, and written to the private
/// folder of each: at the most entries of an operation ([`NODES`]) it holds names of 95 bytes
/// with SHA-1 objects, and of 83 with SHA-256 ones.
pub const BASE_INDEX: usize = 32 * 1024 * 1024;
/// Bytes of the names whose ignore answers are kept from one status for the next: some 10,000
/// folders that Git does not know, each `node_modules` one of them.
pub const ANSWERS: usize = 1024 * 1024;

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
