//! GeppIO's pure Rust model. No GPUI, no window and no platform services: every behaviour
//! here is testable headless.
//!
//! - [`geometry`] and [`shell`]: the shell rectangles the app draws every frame.
//! - [`layout`]: the three regions on the continuous widget engine (clearance, reflow,
//!   alignment) of the GeppUI Board ([`geppui_board`]).
//! - [`freeform`]: region policy, viewport projection, the freeform codec and transfers.
//! - [`workbench`]: the widget registry its caller supplies (the product's types in
//!   [`workbench::product`]), the workbench document, edit commands, history and the
//!   [`workbench::EditSession`] transaction the app drives.
//! - [`explorer`]: the Explorer: ordering, listing budgets, the navigation grant behind an
//!   injected filesystem, write targets, the shared session and the tree. Its name and path
//!   rules are the path authority's (`geppio_fs::name`, `geppio_fs::path::native`).
//! - [`terminal`]: the first-party terminal's session contract, budgets, launch configuration
//!   and keyboard encoding.
//! - [`projects`]: the projects GeppIO knows (`projects.json`): which folder each one is, who
//!   created it, who may see it and whether it is trusted.
//! - [`workspace`]: the remembered project file (`workspace-session.json`): format,
//!   validation, serialization and the status the project popover shows.
//!
//! The differential tests in `tests/differential.rs` check the layout, freeform, workbench
//! and explorer modules against recorded expected results.
#![forbid(unsafe_code)]

/// The App Host: official Apps, the experience transition and GeppIO Code's presentation.
pub mod apps;
/// SHA-256 (FIPS 180-4), project-owned.
pub mod digest;
/// Text documents: codec, line endings, draft edits, history budget, languages, status,
/// editor groups and draft recovery.
pub mod document;
pub mod explorer;
pub mod freeform;
pub mod geometry;
/// The first-party Git pilot: status, index, history, labels and the comparison.
pub mod git;
/// What the features share about the host's file system: inspection targets and reply costs.
pub mod host;
pub mod layout;
/// The order of names in user-visible lists.
pub mod order;
pub mod projects;
/// Project search and Quick Open: budgets, matching, the traversal over an injected file
/// system, the jobs, the ranking and the texts.
pub mod search;
pub mod shell;
/// The rules every stored or exchanged file follows: envelope, limits, reading and writing.
pub mod stored;
/// The first-party terminal: phases, labels, budgets, launch configuration and keys.
pub mod terminal;
pub mod workbench;
pub mod workspace;
/// The project reports (`.geppio/tools.json`): the strict parser, its limits, the session
/// and the window's texts.
pub mod workspace_tools;

pub use geometry::Rect;
