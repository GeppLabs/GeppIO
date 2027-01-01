//! Every numeric limit of the contract: identifiers, the manifest and what it contributes,
//! text tables, trees, scopes and frames. A later minor may raise one, gated by the minor that
//! raises it; none is ever lowered within the major. A manifest's size and depth,
//! [`MANIFEST_BYTES`] and [`MANIFEST_DEPTH`], are checked before its level is read, so they
//! belong to the major: no minor changes them.

use core::ops::RangeInclusive;

// ---- Files ----------------------------------------------------------------------------------

/// The largest manifest read, in bytes (a leading byte-order mark included). What a plugin adds
/// to the interface is what makes one grow, and no minor can raise this: every list of 1.1 full,
/// with each name, path and ASCII text at its longest, takes 51,055 bytes, and later minors add
/// lists of their own. The programs that a plugin of GeppIO's own table declares share the room.
pub const MANIFEST_BYTES: usize = 65_536;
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
/// The path of a plugin's file (its entry, a data file): this many segments.
pub const ENTRY_SEGMENTS: RangeInclusive<usize> = 1..=4;
/// The path of a plugin's file: at most this many bytes.
pub const ENTRY_BYTES: usize = 128;
/// A text key: at most this many bytes.
pub const TEXT_KEY_BYTES: usize = 64;

// ---- Manifest -------------------------------------------------------------------------------

/// A plugin's name, a contribution's title or a status item's text, in UTF-16 units per text.
pub const NAME_UNITS: usize = 40;
/// A purpose or a widget's description, in UTF-16 units per text.
pub const PURPOSE_UNITS: usize = 120;
/// Capability declarations in one manifest.
pub const DECLARATIONS: usize = 32;
/// Exposures in one manifest.
pub const EXPOSURES: usize = 32;
/// Consumptions in one manifest.
pub const CONSUMPTIONS: usize = 32;
/// Widgets in one manifest.
pub const WIDGETS: usize = 32;
/// Panels in one manifest: each is a button of one rail.
pub const PANELS: usize = 8;
/// Status items in one manifest.
pub const STATUS_ITEMS: usize = 1;
/// A side of a widget's smallest or first size, in whole logical pixels: at most what the
/// workbench stores for a placed widget, so a widget the catalog lists can always be saved.
pub const WIDGET_SIDE: RangeInclusive<u64> = 1..=4_096;
/// The regions one widget may be placed in.
pub const REGIONS: RangeInclusive<usize> = 1..=3;

// ---- Text tables ----------------------------------------------------------------------------

/// The largest text table read, in bytes (a leading byte-order mark included).
pub const TEXT_TABLE_BYTES: usize = 65_536;
/// Texts in one table.
pub const TEXT_ENTRIES: usize = 1_024;
/// A text of a table, in UTF-16 units.
pub const TEXT_VALUE_UNITS: usize = 2_000;
/// The placeholders of one text of a table, each repetition counted. An argument may be as long
/// as [`TEXT_DATA_UNITS`], so without a limit a short text could stand for millions of units.
pub const TEXT_PLACEHOLDERS: usize = 16;

// ---- Trees ----------------------------------------------------------------------------------

/// The largest view file read, in bytes (a leading byte-order mark included): a tree a request
/// could also carry.
pub const VIEW_BYTES: usize = FRAME_BYTES;
/// Nodes in one tree, an option counting as one.
pub const TREE_NODES: usize = 4_096;
/// The levels of nodes in one tree. A request holds its root inside two containers and each
/// level is two more, so a node of the last level is container 33 of the [`FRAME_DEPTH`] a
/// frame may nest; the deepest value inside a node of 1.1 (the arguments of an option's label)
/// is four below it, and three stay free for the styles of a later minor.
pub const TREE_DEPTH: usize = 16;
/// Options of one `segmented`, which shows them all at once: more are for a `select`, which shows
/// a few at a time.
pub const SEGMENTS: usize = 32;
/// Tabs of one `tabs`, whose titles are all in one line: more are for a `list`.
pub const TABS: usize = 64;
/// A text a person or a program wrote, in UTF-16 units, and what a node draws of any text but
/// that of a `richText` or a `codeBlock`, which show all of a value ([`UI_TEXT_UNITS`]).
pub const TEXT_DATA_UNITS: usize = 4_096;
/// The blocks (paragraphs, items, parts of a code) that an area shows of all its texts with a format
/// of their own together. A line says so when there are more.
pub const AREA_BLOCKS: usize = 16_384;
/// The word that names the language of a code, in bytes.
pub const LANGUAGE_BYTES: usize = 32;
/// What takes the places of a text's placeholders, `{0}` to `{7}`.
pub const TEXT_ARGS: usize = 8;
/// The largest length, in logical pixels.
pub const LENGTH_MAX: f64 = 4_096.0;
/// The largest revision of a control's value: 2^53 - 1.
pub const REVISION_MAX: u64 = ID_MAX;

// ---- Scopes ---------------------------------------------------------------------------------

/// `budget.memory`: the memory a grant raises the cap to, in MiB.
pub const MEMORY_MIB: RangeInclusive<u64> = 33..=128;
/// `budget.time`: the computation per turn a grant raises the cap to, in ms.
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
/// Programs in one scope.
pub const PROGRAMS: RangeInclusive<usize> = 1..=8;
/// A program's name: at most this many bytes.
pub const PROGRAM_NAME_BYTES: usize = 64;
/// The variables one program gets, and those it does not: at most this many in each list.
pub const PROGRAM_VARIABLES: usize = 16;
/// A variable's name: at most this many bytes.
pub const VARIABLE_NAME_BYTES: usize = 64;
/// A variable's value: this many UTF-16 units.
pub const VARIABLE_VALUE_UNITS: RangeInclusive<usize> = 1..=256;
/// The variables of one program: at most this many bytes, both lists as written. With it every
/// program the grants file may hold fits there.
pub const PROGRAM_VARIABLES_BYTES: usize = 4_096;

// ---- Frames ---------------------------------------------------------------------------------

/// The largest frame, in bytes; a longer one is not admitted.
pub const FRAME_BYTES: usize = 262_144;
/// The deepest nesting of a frame.
pub const FRAME_DEPTH: usize = 40;
/// The most values of a frame (every scalar, array and object).
pub const FRAME_VALUES: usize = 65_536;
/// The deepest nesting of a plugin value.
pub const VALUE_DEPTH: usize = 32;
/// The deliveries whose requests wait for the pace ([`HeldId`](crate::protocol::HeldId)) that an
/// instance may have open at once: more than the shipped prelude ever has.
pub const HELD_OPEN: usize = 128;
/// The most values of a plugin value, counted as a frame's: of [`FRAME_VALUES`], what stays beside
/// those of the frame that carries it, twelve at most (`endpoints.call`).
pub const VALUE_PARTS: usize = FRAME_VALUES - 16;
/// The largest plugin value, as the host encodes it, in bytes.
pub const VALUE_BYTES: usize = 253_952;
/// What each value of a plugin value weighs in the instance that is given it, beside its text, in
/// bytes ([`Json::weight`](crate::Json::weight); `measure_what_a_value_takes`); and what a control
/// character that is written by its number does, each time, for the time that takes.
pub const PART_WEIGHT: usize = 24;
/// What each that takes a block of memory of its own weighs beside that, in bytes: a text, an
/// array, an object; and the first time a value has it, a key, as a text, and a set of keys.
pub const BLOCK_WEIGHT: usize = 88;
/// What a number whose text has an exponent weighs beside that, in bytes: it takes no more memory,
/// but twenty times as long to read or write.
pub const EXPONENT_WEIGHT: usize = 448;
/// What one of 1e250 or more weighs instead, and one that is not zero and under
/// [`f64::MIN_POSITIVE`]: the engine looks for the shortest text, which for these takes it up to 45
/// times as long as for one like `1e-7`.
pub const EXTREME_WEIGHT: usize = 2_800;
/// From here on, 2^53, a whole number takes a plugin as long to write as one with a fraction. Both
/// weigh as much more as another value ([`PART_WEIGHT`]).
pub const LONG_NUMBER: f64 = 9_007_199_254_740_992.0;
/// The most that a value for another plugin (a call's input, an event's payload, a provider's
/// result) may weigh, in bytes: more than any text within [`VALUE_BYTES`] does.
pub const VALUE_WEIGHT: usize = 524_288;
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
/// `ui.values`: the fields one request sets or removes. A request holds what changed, not all a
/// source has, and the frame's size bounds it before this when the texts are long.
pub const UI_VALUES: RangeInclusive<usize> = 1..=64;
/// A text that `ui.values` sets, in UTF-16 units: a long answer whole. One request brings what fits
/// its frame.
pub const UI_TEXT_UNITS: usize = 262_144;
/// The fields a plugin holds a value for, in all its sources: as many as the keys of its data.
/// Past it, or past [`UI_VALUES_BYTES`], the host answers `uiValues`.
pub const UI_VALUES_HELD: usize = 1_024;
/// A plugin's values with the names of their sources and fields, in bytes: 1 MiB, as its data.
pub const UI_VALUES_BYTES: usize = 1_048_576;
/// The whole texts that the pieces of `ui.append` make in one delivery, in bytes: each piece makes
/// the whole anew. It is what the 16 requests that the library leaves unanswered can make. Past it
/// the host answers `uiValues` and makes none.
pub const UI_APPENDED_BYTES: usize = 16 * UI_VALUES_BYTES;
/// The latest trees of all of a plugin's surfaces, in the bytes of the requests that brought
/// them: four of the largest. Past it the host answers `uiTrees`, as it does once it read as much
/// in one delivery. A tree takes up to 17 times as much memory as its request
/// (`measure_the_largest_trees`), so all of them about 18 MB.
pub const UI_TREES_BYTES: usize = 1_048_576;
/// `ui.focus` and `ui.show`: how long after the person did something they are accepted, in ms.
pub const UI_ACT_MS: u64 = 2_000;
/// What the person did in one surface and its plugin has not taken: one more drops the oldest.
pub const UI_ACTS: usize = 16;
/// `storage.set`: the largest value, as the host encodes it, in bytes.
pub const STORAGE_VALUE_BYTES: usize = 65_536;
/// The most storage keys of one plugin.
pub const STORAGE_KEYS: usize = 1_024;
/// A plugin's own data, keys plus encoded values, in bytes.
pub const STORAGE_BYTES: usize = 1_048_576;
