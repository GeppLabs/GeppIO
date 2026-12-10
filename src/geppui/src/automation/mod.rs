//! Automation ids: the stable, language-independent name of an interactive element.
//!
//! `.automation_id(id)` exposes `id` to assistive technology as the element's accessibility
//! id (the platform's automation id) and names the element for view tests, which find it
//! by that id (`crate::testing`). Ids are kebab-case names unique within a window, such as
//! `edit-undo` or `rail-home` ([`well_formed`]). They are the tests' contract: an existing id
//! never changes.
//!
//! The primitives that receive an element id from their caller use it as their automation
//! id. On a plain `div()` the call also sets the element id, so a raw interactive element
//! writes `div().automation_id("rail-home")` instead of `div().id("rail-home")`.
//!
//! [`Accessible`] sets the element's accessibility role, name, description and states. They
//! reach assistive technology as the framework's own setters do and, with the `automation`
//! feature, the per-window record of the elements on screen (`elements`): with that
//! feature `.automation_id(id)` also adds an invisible child that records the element's
//! window bounds every frame. The child is absolutely positioned, paints nothing and takes
//! no pointer input, so layout, painting and hit-testing are unchanged; it is the element's
//! padding box. An element that scrolls its own content keeps its automation id on a
//! wrapper that does not scroll, because the child would join its scrolled content. Builds
//! without the feature contain neither the child nor the record.
#[cfg(any(test, feature = "automation"))]
mod registry;
#[cfg(test)]
mod tests;

use gpui::{
    Div, Element, InteractiveElement, ParentElement, Role, SharedString, Stateful,
    StatefulInteractiveElement, Toggled,
};

#[cfg(any(test, feature = "automation"))]
pub use registry::{Shown, elements, role_name};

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
    E: Element + ParentElement,
    Self: StatefulInteractiveElement,
{
    type Output = Self;

    fn automation_id(self, id: impl Into<SharedString>) -> Self {
        let id: SharedString = id.into();
        let named = name_only(self, &id);
        #[cfg(any(test, feature = "automation"))]
        let named = named.child(registry::probe(id));
        named
    }
}

impl AutomationId for Div {
    type Output = Stateful<Div>;

    fn automation_id(self, id: impl Into<SharedString>) -> Stateful<Div> {
        let id: SharedString = id.into();
        self.id(id.clone()).automation_id(id)
    }
}

/// Names `element` for assistive technology and view tests without recording its bounds:
/// for an element that scrolls its own content, whose non-scrolling wrapper takes
/// [`bounds_probe`].
pub(crate) fn name_only<E: StatefulInteractiveElement>(element: E, id: &SharedString) -> E {
    #[cfg(any(test, feature = "test-support"))]
    crate::testing::note_id(id);
    #[cfg(any(test, feature = "automation"))]
    registry::begin(id);
    // The framework records selectors only in debug test builds; elsewhere the closure
    // never runs.
    let selector = id.clone();
    element
        .debug_selector(move || selector.to_string())
        .accessibility_id(id.clone())
}

/// The invisible child that records its parent's bounds as those of `id`, in builds with
/// the `automation` feature; nothing otherwise. The parent must not scroll.
#[cfg(any(test, feature = "automation"))]
pub(crate) fn bounds_probe(id: SharedString) -> Option<gpui::AnyElement> {
    use gpui::IntoElement;
    Some(registry::probe(id).into_any_element())
}

/// The invisible child that records its parent's bounds as those of `id`, in builds with
/// the `automation` feature; nothing otherwise. The parent must not scroll.
#[cfg(not(any(test, feature = "automation")))]
pub(crate) fn bounds_probe(_: SharedString) -> Option<gpui::AnyElement> {
    None
}

/// Whether `id` is a well-formed automation id: lowercase ASCII words of letters and
/// digits joined by single hyphens, such as `edit-undo` or `catalog-tile-clock-2`.
pub fn well_formed(id: &str) -> bool {
    !id.is_empty()
        && id.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// `raw`, a consumer's model id, as words of an automation id: ASCII letters lowercased and
/// digits kept, every other run of characters one hyphen, none at either end; `x` when
/// nothing is left. `host:notes:view:main` becomes `host-notes-view-main`.
pub fn id_part(raw: &str) -> String {
    let mut part = String::with_capacity(raw.len());
    let mut gap = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            if gap && !part.is_empty() {
                part.push('-');
            }
            gap = false;
            part.push(c.to_ascii_lowercase());
        } else {
            gap = true;
        }
    }
    if part.is_empty() {
        part.push('x');
    }
    part
}

/// The accessibility role, name, description and states of an element. Each call sets the
/// framework's accessibility property of the same meaning and, with the `automation`
/// feature, records it for the element's automation id, so call it after
/// `.automation_id(id)`.
pub trait Accessible: StatefulInteractiveElement {
    /// The element's role and name.
    fn accessible(self, role: Role, name: impl Into<SharedString>) -> Self {
        self.accessible_role(role).accessible_name(name)
    }

    /// The element's role.
    fn accessible_role(self, role: Role) -> Self {
        describe(self, |d| d.role = Some(role)).role(role)
    }

    /// The element's name, announced by assistive technology.
    fn accessible_name(self, name: impl Into<SharedString>) -> Self {
        let name: SharedString = name.into();
        let label = name.clone();
        describe(self, move |d| d.name = Some(name)).aria_label(label)
    }

    /// The element's description, announced by assistive technology after its name.
    fn accessible_description(self, description: impl Into<SharedString>) -> Self {
        let description: SharedString = description.into();
        let text = description.clone();
        describe(self, move |d| d.description = Some(description)).aria_description(text)
    }

    /// Whether the element is the selected one of its set.
    fn accessible_selected(self, selected: bool) -> Self {
        describe(self, |d| d.selected = Some(selected)).aria_selected(selected)
    }

    /// Whether the element's content is shown.
    fn accessible_expanded(self, expanded: bool) -> Self {
        describe(self, |d| d.expanded = Some(expanded)).aria_expanded(expanded)
    }

    /// The pressed or checked state of a toggle.
    fn accessible_toggled(self, toggled: Toggled) -> Self {
        describe(self, |d| d.toggled = Some(toggled)).aria_toggled(toggled)
    }

    /// The element is disabled. The framework has no accessibility property for it at this
    /// revision, so only the automation record reports it.
    fn accessible_disabled(self) -> Self {
        describe(self, |d| d.disabled = true)
    }

    /// The element's depth in a hierarchy (a tree's row), the top level being 1.
    fn accessible_level(self, level: usize) -> Self {
        describe(self, |d| d.level = Some(level)).aria_level(level)
    }

    /// The element is the active one inside a container that keeps the focus (the cursor's
    /// row of a list): assistive technology announces it as the focused element while the
    /// container holds the focus.
    fn accessible_active_descendant(self) -> Self {
        describe(self, |d| d.active_descendant = true).aria_active_descendant()
    }

    /// The element's position in its set (from 1) and the set's size, so assistive
    /// technology knows both while the set's other elements are not built (a virtual list).
    fn accessible_position(self, position: usize, size: usize) -> Self {
        describe(self, |d| d.position = Some((position, size)))
            .aria_position_in_set(position)
            .aria_size_of_set(size)
    }
}

impl<T: StatefulInteractiveElement> Accessible for T {}

/// What [`Accessible`] recorded for one automation id in the frame being built. Without the
/// `automation` feature no value is ever made: the setters' closures are never called.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(not(any(test, feature = "automation")), allow(dead_code))]
pub(crate) struct Description {
    pub role: Option<Role>,
    pub name: Option<SharedString>,
    pub description: Option<SharedString>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub toggled: Option<Toggled>,
    pub disabled: bool,
    pub level: Option<usize>,
    pub position: Option<(usize, usize)>,
    pub active_descendant: bool,
}

#[cfg(any(test, feature = "automation"))]
fn describe<E: InteractiveElement>(mut element: E, f: impl FnOnce(&mut Description)) -> E {
    if let Some(gpui::ElementId::Name(id)) = element.interactivity().element_id.clone() {
        registry::describe(id, f);
    }
    element
}

#[cfg(not(any(test, feature = "automation")))]
fn describe<E: InteractiveElement>(element: E, _: impl FnOnce(&mut Description)) -> E {
    element
}
