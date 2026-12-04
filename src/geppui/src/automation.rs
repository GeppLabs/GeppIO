//! Automation ids: the stable, language-independent name of an interactive element.
//!
//! `.automation_id(id)` exposes `id` to assistive technology as the element's accessibility
//! id (the platform's automation id) and names the element for view tests, which find it
//! by that id ([`crate::testing`]). Ids are kebab-case names unique within a window, such as
//! `edit-undo` or `rail-home`. They are the tests' contract: an existing id never changes.
//!
//! The primitives that receive an element id from their caller use it as their automation
//! id. On a plain `div()` the call also sets the element id, so a raw interactive element
//! writes `div().automation_id("rail-home")` instead of `div().id("rail-home")`.
use gpui::{Div, Element, InteractiveElement, SharedString, Stateful, StatefulInteractiveElement};

/// Names an interactive element for assistive technology and view tests.
pub trait AutomationId: Sized {
    /// The element with its automation id: the same element, or the stateful element a
    /// plain `div()` becomes once it has an id.
    type Output;

    /// Sets the automation id (and, on a plain `div()`, the element id).
    fn automation_id(self, id: impl Into<SharedString>) -> Self::Output;
}

impl<E> AutomationId for Stateful<E>
where
    E: Element,
    Self: StatefulInteractiveElement,
{
    type Output = Self;

    fn automation_id(self, id: impl Into<SharedString>) -> Self {
        let id: SharedString = id.into();
        #[cfg(any(test, feature = "test-support"))]
        crate::testing::note_id(&id);
        // The framework records selectors only in debug test builds; elsewhere the closure
        // never runs.
        let selector = id.clone();
        self.debug_selector(move || selector.to_string())
            .accessibility_id(id)
    }
}

impl AutomationId for Div {
    type Output = Stateful<Div>;

    fn automation_id(self, id: impl Into<SharedString>) -> Stateful<Div> {
        let id: SharedString = id.into();
        self.id(id.clone()).automation_id(id)
    }
}
