//! Where a walk of a tree is: the steps from its start, each on the stack of the step that took
//! it. A pointer is written only for a problem, so walking a valid tree writes none.

use crate::error::{ApiError, Pointer, ViewProblem};

/// A place in a tree.
#[derive(Clone, Copy)]
pub(super) enum At<'a> {
    /// Where the tree is in its document.
    Start(&'a Pointer),
    /// A member of the object at a place: one of the contract's own names.
    Member(&'a At<'a>, &'static str),
    /// An item of the array at a place.
    Item(&'a At<'a>, usize),
}

impl At<'_> {
    /// The member `name` of the object here.
    pub(super) fn member(&self, name: &'static str) -> At<'_> {
        At::Member(self, name)
    }

    /// The item at `index` of the array here.
    pub(super) fn item(&self, index: usize) -> At<'_> {
        At::Item(self, index)
    }

    /// The pointer to here.
    pub(super) fn pointer(&self) -> Pointer {
        match self {
            At::Start(pointer) => (*pointer).clone(),
            At::Member(parent, name) => parent.pointer().key(name),
            At::Item(parent, index) => parent.pointer().index(*index),
        }
    }

    /// `problem`, here.
    pub(super) fn refuse(&self, problem: ViewProblem) -> ApiError {
        ApiError::View {
            path: self.pointer(),
            problem,
        }
    }
}
