//! GeppIO's operating-system services, behind safe, typed functions. This is the workspace's
//! only crate with `unsafe` code or FFI (`cargo run --locked -p xtask -- check policy` refuses
//! both anywhere else). It depends on no other crate: the system functions it calls are
//! declared by hand, from their documented signatures, in the module that calls them, and
//! nothing beyond the operating system's own libraries is linked.
//!
//! - [`identity`]: the identity and stamp of a file system object, by path or by open file.
//! - [`files`]: reads opened as the object itself, for a grant-bound read.
//! - [`pin`]: a folder held open for a write, and the renames and exclusive creations checked
//!   against it.
//! - [`dialogs`]: modal task dialogs and the window that owns them.
//! - [`system`]: the display language, the reduced-motion setting and local time.
//! - [`process`]: child processes with explicit handles and environment; whether they end
//!   with their owner is the caller's explicit choice.
//! - [`pty`]: the terminal's pseudoconsole and its shell.
//!
//! User-derived input reaches the system only as paths, dialog text and the terminal's input
//! bytes. A path or text becomes a NUL-terminated UTF-16 string through one checked type (a
//! path or name with an interior NUL is refused before any call); every handle is owned by a
//! value that closes it exactly once; no public function takes or returns a raw handle. The
//! modules offer services and report outcomes: what to do with them is the caller's policy.
//!
//! Off Windows each service compiles to a stub that reports it unavailable (`None`, `false`,
//! a refusal or [`process::ProcessError::Unsupported`]).

// The workspace denies `unsafe_code`; this crate is the one place that lifts it, because a
// system call through FFI is an `unsafe` operation. Each block states why it is sound, and the
// lint below makes a missing statement an error.
#![allow(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

pub mod dialogs;
pub mod files;
pub mod identity;
pub mod pin;
pub mod process;
pub mod pty;
pub mod system;

#[cfg(windows)]
mod os;
#[cfg(test)]
mod tests;
mod wide;

pub use dialogs::{Window, active_window, choose, confirm};
pub use files::{GrantedOpen, open_read, open_read_granted};
pub use identity::{
    Identity, NOT_LOCAL, REPARSE_POINT, Stamp, file_identity, file_stamp, handle_identity,
    handle_stamp, name_surrogate,
};
pub use pin::{
    CreateOutcome, FolderPin, PinnedFile, RenameOutcome, create_in, pin_child, pin_folder,
    rename_no_replace,
};
pub use process::{Child, ChildSpec, PipeReader, PipeWriter, ProcessError, TERMINATED_EXIT_CODE};
pub use pty::{Pty, PtySpec};
pub use system::{LocalTime, local_hour_minute, local_time, portuguese_ui, reduced_motion};
