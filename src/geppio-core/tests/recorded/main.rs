//! Recorded results and invariants of the model. Each area replays the cases of
//! `tests/cases/<file>.json` and compares what the model produces with
//! `tests/golden/<file>.json`: rectangles within the tolerance their rules name, statuses,
//! counters, texts and serialized bytes exactly. `cargo run --locked -p xtask -- bless` (or
//! `GEPPIO_BLESS=1`) rewrites the golden files from the model instead; a blessed diff is
//! reviewed like code (`docs/development/testing.md`). [`invariants`] checks what must hold
//! for any input, over the case inputs and generated ones.
// The whole crate is test code; this lets its helpers unwrap and panic like the tests do.
#![cfg(test)]

mod common;

mod alignment;
mod codec;
mod commands;
mod compositions;
mod contributors;
mod documents;
mod explorer;
mod groups;
mod history;
mod invariants;
mod layout;
mod presentations;
mod projection;
mod projects;
mod recovery;
mod registry;
mod session;
mod workspace;
