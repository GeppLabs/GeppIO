//! The plugin contract: what a plugin declares, what it may ask of the host and how it talks to
//! it (`docs/architecture/plugin-api.md`). Version 1 of the manifest, API level `1.1`.
//!
//! - [`id`], [`level`], [`text`]: identifiers and their grammars, compared byte for byte;
//!   version numbers and API levels; localized display texts and their rules. [`Pinned`]:
//!   GeppIO's own table of plugins, where an official one comes from.
//! - [`manifest`]: the manifest file, `geppio-plugin.json`, read in a fixed order of checks,
//!   each refusal a typed problem at a JSON pointer ([`ApiError::Manifest`]).
//! - [`contribute`]: what a plugin adds to the interface (widgets, panels, a status item), with
//!   [`table`], its texts in one file per language, [`icon`], the icons it may name, and
//!   [`bind`], the place of a value it sets.
//! - [`view`]: what its area shows, a tree of components the host draws, read strictly into a
//!   checked, immutable form ([`Tree`]), each refusal a typed problem at a JSON pointer
//!   ([`ApiError::View`]).
//! - [`capability`] and [`scope`]: the closed capability vocabulary (known, reserved and never
//!   names), tiers, scope grammars and the pure [`Scope::within`].
//! - [`endpoint`]: what plugins share with one another.
//! - [`protocol`]: the frames between a plugin instance and the broker, a strict reader for
//!   the frames a plugin sends ([`Channel`]) and a writer for the host's; [`budget`]: the
//!   budgets every instance runs within.
//! - [`dts`]: the declaration file for authors, rendered from this crate's tables.
//! - [`messages`]: the ids of the owner-visible texts (the catalogs hold the texts).
//!
//! Every manifest and frame is read by the strict reading rules of `geppio-format`; a value of
//! a plugin is a [`Json`], held as a `geppio_format::Plain` and written canonically.
//!
//! Pure and deterministic: no I/O, no clock, no randomness (outside its tests the crate links
//! only `core` and `alloc`). Validated types have private fields, so nothing outside the crate
//! builds an unchecked one; problem enums are `#[non_exhaustive]`, the vocabulary enums are
//! not, so a crate that decides on them handles every name.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod bind;
pub mod budget;
pub mod capability;
pub mod contribute;
pub mod dts;
pub mod endpoint;
pub mod error;
mod file;
pub mod icon;
pub mod id;
pub mod level;
pub mod limits;
pub mod manifest;
pub mod messages;
mod pinned;
pub mod protocol;
pub mod scope;
pub mod table;
pub mod text;
pub mod view;

use geppio_format::Format;

pub use bind::{Binding, FieldName};
pub use budget::{Budget, Budgets};
pub use capability::{Capability, Lookup, Tier};
pub use contribute::{Contributions, Shown};
pub use endpoint::{CallKind, Consumption, EndpointKey, EndpointKind, Exposure};
pub use error::{
    ApiError, FrameProblem, GrammarProblem, ManifestProblem, Pointer, TextProblem, ViewProblem,
};
pub use icon::Icon;
pub use id::{
    DataPath, EntryPath, Fingerprint, Name, PluginId, PluginRef, ProjectKey, Publisher, StorageKey,
    SurfaceName,
};
pub use level::{ApiLevel, EndpointVersion, PluginVersion};
pub use manifest::{Activation, Declaration, Manifest};
pub use pinned::Pinned;
pub use protocol::{Channel, Json, Received, ReplyError, ToGuest, ToHost};
pub use scope::{Program, ProgramName, Scope, ScopeKind};
pub use table::{TextFiles, TextKey, Texts};
pub use text::{LocalText, Locale, PluginText};
pub use view::Tree;

/// The API major this build implements: manifests of `version` 1, levels `1.<minor>`.
pub const API_MAJOR: u16 = 1;
/// The highest minor of [`API_MAJOR`] this build implements.
pub const API_MINOR: u16 = 1;
/// The frame layout between the host and the prelude it ships (`init.protocol`). Host-internal:
/// it may change with any build, since both sides ship together.
pub const PROTOCOL: u64 = 1;
/// The manifest's file name in a plugin's folder.
pub const MANIFEST_FILE: &str = "geppio-plugin.json";
/// The manifest's format: `kind`, `version` and size limit.
pub const MANIFEST_FORMAT: Format = Format {
    kind: "geppio-plugin",
    version: 1,
    max_bytes: limits::MANIFEST_BYTES,
};
/// A text table's format: `kind`, `version` and size limit. The manifest names the files.
pub const TEXTS_FORMAT: Format = Format {
    kind: "geppio-plugin-texts",
    version: 1,
    max_bytes: limits::TEXT_TABLE_BYTES,
};
/// A view file's format: `kind`, `version` and size limit. The manifest names the files, and
/// its level says which vocabulary they use.
pub const VIEW_FORMAT: Format = Format {
    kind: "geppio-plugin-view",
    version: 1,
    max_bytes: limits::VIEW_BYTES,
};
