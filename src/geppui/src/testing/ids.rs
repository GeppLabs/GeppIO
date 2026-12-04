//! The automation ids the views have rendered, so a failing lookup can list the ids on
//! screen.
//!
//! The test platform looks an element up by a `'static` name, so each distinct id is
//! stored once, for the life of the test process. The table only ever holds the ids views
//! rendered: a bounded vocabulary, not one entry per frame or per lookup.
use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
};

static IDS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

/// Records `id` as rendered (called by `automation_id`).
pub(crate) fn note_id(id: &str) {
    let mut ids = IDS.lock().unwrap_or_else(PoisonError::into_inner);
    if !ids.contains(id) {
        ids.insert(Box::leak(id.to_owned().into_boxed_str()));
    }
}

/// The stored name of `id`, when some view rendered it.
pub(super) fn interned(id: &str) -> Option<&'static str> {
    IDS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(id)
        .copied()
}

/// Every id rendered so far, in order.
pub(super) fn known() -> Vec<&'static str> {
    IDS.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .copied()
        .collect()
}
