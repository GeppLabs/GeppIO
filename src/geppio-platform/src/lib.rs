//! GeppIO's operating-system services, behind safe, typed functions. This is the workspace's
//! only crate with `unsafe` code or FFI (`cargo run --locked -p xtask -- check policy` refuses
//! both anywhere else). Without its `engine` feature it depends on no other crate: the system
//! functions it calls are declared by hand, from their documented signatures, in the module
//! that calls them, and nothing beyond the operating system's own libraries is linked. Two of
//! those functions are in the native library (`ntdll`), the only ones that start from an open
//! folder ([`listing`]): one tells by its name what an entry of it is, without opening it, and
//! one opens a file of it to read. With `engine`, the crate also depends on the WebAssembly
//! runtime (without a compiler), to load the plugin engine's pinned module.
//!
//! - [`identity`]: the identity, stamp and status of a file system object, by path or by open
//!   file.
//! - [`files`]: reads opened as the object itself, for a grant-bound read.
//! - [`listing`]: a folder listed through its own handle, with the status of each entry asked
//!   by its name there, and its files opened to read by their names there.
//! - [`held`]: a folder held open while something said about it holds, which hinders nobody in
//!   it, and whether its drive's numbers tell folders apart for good.
//! - [`pin`]: a folder held open for a write, and the renames, removals and exclusive
//!   creations checked against it.
//! - [`watch`]: a folder watched for changes, whoever makes them, reported as names to look at
//!   again.
//! - [`dialogs`]: modal task dialogs and the window that owns them.
//! - [`system`]: the display language, the reduced-motion setting, local time and the
//!   current thread's stack limit.
//! - [`environment`]: the variables the process adds to its own environment, so that the UI
//!   framework's time library opens no file another account chose, and what a program it
//!   starts inherits.
//! - [`process`]: child processes with explicit handles and environment; whether they end
//!   with their owner is the caller's explicit choice.
//! - [`pty`]: the terminal's pseudoconsole and its shell.
//! - [`digest`]: the SHA-256 of a byte string, by the system's cryptography library.
//! - [`random`]: random numbers from the system's cryptographic generator.
//! - [`clock`]: the monotonic clock and the processor time of the current thread, which the
//!   plugin host schedules and measures by.
//! - [`memory`]: the private bytes and the working set of the own process, read-only, for
//!   the test-only automation channel.
//! - [`engine`]: the plugin engine's shared configuration, the SHA-256 of its one trusted
//!   precompiled module, and (with the `engine` feature) loading that module and nothing
//!   else.
//!
//! User-derived input reaches the system only as paths, dialog text and the terminal's input
//! bytes. A path or text becomes a NUL-terminated UTF-16 string through one checked type (a
//! path or name with an interior NUL is refused before any call); every handle is owned by a
//! value that closes it exactly once; no public function takes or returns a raw handle. The
//! modules offer services and report outcomes: what to do with them is the caller's policy.
//! The names the system gives, of a listed folder's entries and of a watched folder's changes,
//! are read as data, with every length and distance checked; a listed one goes back to the
//! system only as one bare component, and a reported one is only compared, never opened.
//!
//! Off Windows each service compiles to a stub that reports it unavailable (`None`, `false`,
//! a refusal or [`process::ProcessError::Unsupported`]).

// The workspace denies `unsafe_code`; this crate is the one place that lifts it, because a
// system call through FFI is an `unsafe` operation. Each block states why it is sound, and the
// lint below makes a missing statement an error.
#![allow(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

pub mod clock;
pub mod dialogs;
pub mod digest;
pub mod engine;
pub mod environment;
pub mod files;
pub mod held;
pub mod identity;
pub mod listing;
pub mod memory;
pub mod pin;
pub mod process;
pub mod pty;
pub mod random;
pub mod system;
pub mod watch;

#[cfg_attr(not(windows), allow(dead_code))]
mod answer;
#[cfg(windows)]
mod os;
#[cfg(test)]
mod tests;
mod wide;

pub use dialogs::{Window, active_window, choose, confirm};
pub use files::{GrantedOpen, open_read, open_read_granted};
pub use held::{HeldFolder, hold_folder};
pub use identity::{
    DIRECTORY, Identity, NOT_LOCAL, QueryFailed, REPARSE_POINT, Stamp, Status, file_identity,
    file_stamp, file_status, handle_identity, handle_stamp, handle_status, name_surrogate,
};
pub use listing::{FolderListing, ListRefusal, list_folder};
pub use memory::{MemoryError, ProcessMemory, process_memory};
pub use pin::{
    ChildError, CreateOutcome, FolderPin, PinnedFile, RemoveOutcome, RenameOutcome, create_in,
    open_read_in, pin_child, pin_folder, remove_in, rename_no_replace, rename_replace, status_in,
};
pub use process::{Child, ChildSpec, PipeReader, PipeWriter, ProcessError, TERMINATED_EXIT_CODE};
pub use pty::{Pty, PtySpec};
pub use system::{
    LocalTime, local_hour_minute, local_time, portuguese_ui, reduced_motion, stack_limit,
};
pub use watch::{FolderWatch, WatchRefusal, WatchStop, Watched, watch_folder};
