//! The bounds of a Git operation and of the history.

/// The most changes the panel lists. Where there are more, it says how many.
pub const LISTED: usize = 512;
/// Changes one snapshot holds, each counted and with its badge. Past them it only says that
/// there are more.
pub const CHANGES: usize = 10_000;
/// Bytes of one Git command's combined output (stdout and stderr).
pub const OUTPUT: usize = 512 * 1024;
/// Bytes of one status's output: for each of the [`CHANGES`] of a snapshot, some 600 for its
/// path beside its modes and object names.
pub const STATUS_OUTPUT: usize = 8 * 1024 * 1024;
/// Bytes per compared or staged text.
pub const TEXT: usize = 256 * 1024;
/// Bytes of the metadata one operation reads: what it copies, and the index.
pub const METADATA: usize = 64 * 1024 * 1024;
/// Bytes of the names of an index's entries and of the folders they are in, each folder once:
/// what an operation keeps of them; and, on their own, of the names of the folders and links it
/// finds in the working tree, and of the names of a snapshot's changes with the badges of the
/// folders they are in. At the most entries of an operation ([`NODES`]) it is 167 bytes for each,
/// folders included, more than a project's take; a small index can stand for gigabytes.
pub const NAMES: usize = 32 * 1024 * 1024;
/// Bytes that the badge of a folder with changes takes beside the folder's name, counted with the
/// names: its place among the badges, its number and its description.
pub const BADGE: usize = 200;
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
