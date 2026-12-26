//! Which parts of the window heard that something changed, in the order in which they did: each one
//! notes it when it is told, on the thread of its test.
use std::cell::RefCell;

thread_local! {
    static HEARD: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn note(part: &'static str) {
    HEARD.with_borrow_mut(|heard| heard.push(part));
}

/// Who heard since the last call. The documents several times in a row count once, since they lock
/// their editors again at each step of what they do; any other part is there as often as it heard.
pub(crate) fn take() -> Vec<&'static str> {
    let mut heard = HEARD.take();
    heard.dedup_by(|again, before| again == before && *again == "documents");
    heard
}
