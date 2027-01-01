//! What the parts of GeppIO's interface share. It knows no window of the application and holds no
//! part's state; what needs either stays with the part.
#![forbid(unsafe_code)]
#![deny(clippy::too_many_lines)]

/// Who adds something to a window: GeppIO, or an installation of a plugin.
pub mod contributor;
/// What a test sets, for the parts to read in the place of what they would do.
pub mod hooks;
/// Fresh ids, and the automation id of a model's id.
pub mod identity;
/// What is drawn above everything in the window during a drag.
pub mod layers;
/// The notifications of the session, from GeppIO and from plugins: the list behind the bell.
pub mod notifications;
/// Elements placed by the shell's geometry.
pub mod place;
/// The plugins' thread, and how the interface talks to it.
pub mod plugins;
/// The window's project, and the one grant on its open folder.
pub mod project;
/// The questions by which a person allows something, and that only GeppIO asks.
pub mod protected;
/// Questions in the system's own windows: a message box, and the dialog that picks a folder.
pub mod questions;
/// A wake-up for a task, from any thread.
pub mod signal;
/// What the status bar of a window shows.
pub mod status;
/// What the window can show to work with, where, and what draws it.
pub mod surfaces;
/// The interface's texts in the current language.
pub mod text;
/// The messages of the window's toast, and the timer that ends them.
pub mod toasts;
/// Small controls that a part needs beside GeppUI's.
pub mod ui;
