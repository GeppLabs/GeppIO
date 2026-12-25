//! What the parts of GeppIO's interface share. It knows no window of the application and holds no
//! part's state; what needs either stays with the part.
#![forbid(unsafe_code)]
#![deny(clippy::too_many_lines)]

/// What a test sets, for the parts to read in the place of what they would do.
pub mod hooks;
/// Fresh ids, and the automation id of a model's id.
pub mod identity;
/// What is drawn above everything in the window during a drag.
pub mod layers;
/// Elements placed by the shell's geometry.
pub mod place;
/// Questions in the system's own windows: a message box, and the dialog that picks a folder.
pub mod questions;
/// A wake-up for a task, from any thread.
pub mod signal;
/// The interface's texts in the current language.
pub mod text;
/// Small controls that a part needs beside GeppUI's.
pub mod ui;
