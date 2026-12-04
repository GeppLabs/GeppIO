//! GeppIO's pure Rust model. No GPUI, no window and no platform services: every behaviour
//! here is testable headless.
//!
//! - [`geometry`] and [`shell`]: the shell rectangles the app draws every frame.
//! - [`layout`]: the three regions on the continuous widget engine (clearance, reflow,
//!   alignment) of the GeppUI Board ([`geppui_board`]).
//! - [`freeform`]: region policy, viewport projection, the freeform codec and transfers.
//! - [`workbench`]: the widget registry, the `geppio:workbench:v1` envelope, edit commands,
//!   history and the [`workbench::EditSession`] transaction the app drives.
//! - [`explorer`]: the Explorer: name and path rules, ordering, listing budgets, the
//!   navigation grant behind an injected filesystem, write targets, the shared session and
//!   the tree.
//! - [`terminal`]: the first-party terminal's session contract, budgets, launch configuration
//!   and keyboard encoding.
//! - [`workspace`]: the remembered project file (`workspace-session.v1.json`): schema,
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
pub mod json;
pub mod layout;
/// The plugin inventory without a runtime: manifest rules, the persisted inventory, the
/// visible activation phases and the notification diff. No plugin code is ever run.
pub mod plugins;
/// Project search and Quick Open: budgets, matching, the traversal over an injected file
/// system, the jobs, the ranking and the texts.
pub mod search;
pub mod shell;
/// The first-party terminal: phases, labels, budgets, launch configuration and keys.
pub mod terminal;
pub mod workbench;
pub mod workspace;
/// The project reports (`.geppio/tools.json`): the strict parser, its limits, the session
/// and the window's texts.
pub mod workspace_tools;

pub use geometry::Rect;
/// ECMAScript numeric and string semantics of the algorithms (from the GeppUI Board).
pub use geppui_board::js;
