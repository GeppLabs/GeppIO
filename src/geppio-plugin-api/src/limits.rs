//! Every numeric limit of the contract: identifiers, the manifest, scopes and frames. A later
//! minor may raise one, gated by the minor that raises it; none is ever lowered within the
//! major. A manifest's size and depth, [`MANIFEST_BYTES`] and [`MANIFEST_DEPTH`], are checked
//! before its level is read, so they belong to the major: no minor changes them.

use core::ops::RangeInclusive;

// ---- Files ----------------------------------------------------------------------------------

/// The largest manifest read, in bytes (a leading byte-order mark included).
pub const MANIFEST_BYTES: usize = 16_384;
/// The deepest nesting of a manifest.
pub const MANIFEST_DEPTH: usize = geppio_format::MAX_DEPTH;
/// The largest entry file (the plugin's bundle), in bytes.
pub const BUNDLE_BYTES: usize = 2_097_152;

// ---- Identifiers ----------------------------------------------------------------------------

/// A segment of a plugin id or name: `[a-z][a-z0-9-]*`, at most this many bytes.
pub const SEGMENT_BYTES: usize = 32;
/// A plugin id: this many segments.
pub const PLUGIN_ID_SEGMENTS: RangeInclusive<usize> = 2..=4;
/// A plugin id: this many bytes.
pub const PLUGIN_ID_BYTES: RangeInclusive<usize> = 3..=64;
/// An endpoint or timer name: this many segments.
pub const NAME_SEGMENTS: RangeInclusive<usize> = 1..=4;
/// An endpoint or timer name: at most this many bytes.
pub const NAME_BYTES: usize = 64;
/// A capability name: this many segments of `[a-z][a-z0-9]*`.
pub const CAPABILITY_SEGMENTS: RangeInclusive<usize> = 1..=3;
/// A capability name: at most this many bytes.
pub const CAPABILITY_BYTES: usize = 32;
/// A storage key: this many bytes of UTF-8.
pub const STORAGE_KEY_BYTES: RangeInclusive<usize> = 1..=128;
/// The largest component of a plugin version (nine digits).
pub const VERSION_COMPONENT_MAX: u32 = 999_999_999;
/// A plugin version: at most this many bytes.
pub const PLUGIN_VERSION_BYTES: usize = 29;
/// The largest component of an API level (three digits).
pub const LEVEL_COMPONENT_MAX: u16 = 999;
/// An API level: at most this many bytes.
pub const LEVEL_BYTES: usize = 7;
/// An endpoint version.
pub const ENDPOINT_VERSIONS: RangeInclusive<u64> = 1..=255;
/// An entry path: this many segments.
pub const ENTRY_SEGMENTS: RangeInclusive<usize> = 1..=4;
/// An entry path: at most this many bytes.
pub const ENTRY_BYTES: usize = 128;

// ---- Manifest -------------------------------------------------------------------------------

/// A plugin's name, in UTF-16 units per text.
pub const NAME_UNITS: usize = 40;
/// A purpose, in UTF-16 units per text.
pub const PURPOSE_UNITS: usize = 120;
/// Capability declarations in one manifest.
pub const DECLARATIONS: usize = 32;
/// Exposures in one manifest.
pub const EXPOSURES: usize = 32;
/// Consumptions in one manifest.
pub const CONSUMPTIONS: usize = 32;

// ---- Scopes ---------------------------------------------------------------------------------

/// `budget.memory`: the memory a grant raises the cap to, in MiB.
pub const MEMORY_MIB: RangeInclusive<u64> = 33..=128;
/// `budget.time`: the computation per event a grant raises the cap to, in ms.
pub const EVENT_MS: RangeInclusive<u64> = 2_001..=10_000;
/// `budget.storage` (reserved): the own data a grant raises the quota to, in MiB.
pub const STORAGE_MIB: RangeInclusive<u64> = 2..=64;
/// Origins in one scope.
pub const ORIGINS: RangeInclusive<usize> = 1..=16;
/// An origin's host: at most this many bytes.
pub const HOST_BYTES: usize = 253;
/// A label of a host: at most this many bytes.
pub const LABEL_BYTES: usize = 63;
/// Project prefixes in one scope.
pub const PREFIXES: RangeInclusive<usize> = 1..=16;
/// A project prefix: at most this many names.
pub const PREFIX_NAMES: usize = 32;
/// A project prefix: at most this many bytes.
pub const PREFIX_BYTES: usize = 1_024;

// ---- Frames ---------------------------------------------------------------------------------

/// The largest frame, in bytes; a longer one is not admitted.
pub const FRAME_BYTES: usize = 262_144;
/// The deepest nesting of a frame.
pub const FRAME_DEPTH: usize = 40;
/// The most values of a frame (every scalar, array and object).
pub const FRAME_VALUES: usize = 65_536;
/// The deepest nesting of a plugin value.
pub const VALUE_DEPTH: usize = 32;
/// The largest plugin value, as the host encodes it, in bytes.
pub const VALUE_BYTES: usize = 253_952;
/// The largest request or call id: 2^53 - 1.
pub const ID_MAX: u64 = (1 << 53) - 1;
/// The largest drop count of an event: 2^53 - 1.
pub const DROPPED_MAX: u64 = ID_MAX;
/// A log line, in UTF-16 units.
pub const LOG_UNITS: usize = 2_000;
/// The exception text of a failed start, in UTF-16 units.
pub const START_FAILED_UNITS: usize = 2_000;
/// The message of a `failed` error, in UTF-16 units.
pub const FAILED_UNITS: usize = 1_000;
/// The `field` of an `invalid` error, in bytes.
pub const FIELD_BYTES: usize = 256;
/// `timer.set`: `afterMs` and `everyMs`.
pub const TIMER_MS: RangeInclusive<u64> = 1_000..=86_400_000;
/// `endpoints.call`: `timeoutMs`.
pub const CALL_TIMEOUT_MS: RangeInclusive<u64> = 1..=5_000;
/// `storage.set`: the largest value, as the host encodes it, in bytes.
pub const STORAGE_VALUE_BYTES: usize = 65_536;
/// The most storage keys of one plugin.
pub const STORAGE_KEYS: usize = 1_024;
/// A plugin's own data, keys plus encoded values, in bytes.
pub const STORAGE_BYTES: usize = 1_048_576;
