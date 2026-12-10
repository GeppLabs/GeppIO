//! The per-window record of the elements on screen, by automation id (`automation` feature).
//!
//! `.automation_id(id)` adds [`probe`], an invisible child whose prepaint records the
//! parent's bounds and whose paint marks the record as drawn. Every prepaint of a frame
//! comes before its first paint, so the first prepaint after a paint starts the window's
//! next frame and forgets the previous one: [`elements`] lists what the last frame drew.
//! [`describe`] keeps what [`super::Accessible`] set for an id while its element is built;
//! `.automation_id(id)` starts that description afresh, so a state an element stops setting
//! does not linger.
//!
//! All of it lives on the UI thread, which builds, lays out and paints every window.
use std::{cell::RefCell, collections::HashMap};

use gpui::{
    Bounds, IntoElement, Pixels, Role, SharedString, Styled, Toggled, Window, WindowId, canvas,
};

use super::Description;

/// Records or descriptions kept at most. A frame never draws this many automation ids, so
/// reaching the bound means frames stopped being told apart; the record starts over.
const MAX_ENTRIES: usize = 8192;

/// An element the last frame drew, with what its element set for assistive technology.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The automation id.
    pub id: SharedString,
    /// The element's padding box in window coordinates, logical pixels.
    pub bounds: Bounds<Pixels>,
    /// The accessibility role, when the element set one.
    pub role: Option<Role>,
    /// The accessible name, when the element set one.
    pub name: Option<SharedString>,
    /// The accessible description, when the element set one.
    pub description: Option<SharedString>,
    /// The states the element set: `selected`, `expanded` or `collapsed`, `on`, `off` or
    /// `mixed` (a toggle), and `disabled`.
    pub states: Vec<&'static str>,
    /// The depth the element set (a tree's row), the top level being 1.
    pub level: Option<usize>,
    /// The position in its set (from 1) and the set's size, when the element set them.
    pub position: Option<(usize, usize)>,
    /// The element is the active one inside a container that keeps the focus.
    pub active_descendant: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Prepaint,
    Paint,
}

struct Record {
    id: SharedString,
    bounds: Bounds<Pixels>,
    description: Description,
    painted: bool,
}

#[derive(Default)]
struct WindowRecord {
    phase: Phase,
    records: Vec<Record>,
}

#[derive(Default)]
struct Registry {
    described: HashMap<SharedString, Description>,
    windows: HashMap<WindowId, WindowRecord>,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::default();
}

/// Starts the description of `id`: its element is being built.
pub(super) fn begin(id: &SharedString) {
    REGISTRY.with_borrow_mut(|registry| {
        if registry.described.len() >= MAX_ENTRIES {
            registry.described.clear();
        }
        registry
            .described
            .insert(id.clone(), Description::default());
    });
}

/// Updates the description of `id`.
pub(super) fn describe(id: SharedString, f: impl FnOnce(&mut Description)) {
    REGISTRY.with_borrow_mut(|registry| f(registry.described.entry(id).or_default()));
}

/// The invisible child that records its parent's bounds for `id` every frame.
pub(super) fn probe(id: SharedString) -> impl IntoElement {
    canvas(
        move |bounds, window, _| record(window, id, bounds),
        |_, index, window, _| painted(window, index),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn record(window: &Window, id: SharedString, bounds: Bounds<Pixels>) -> usize {
    let window = window.window_handle().window_id();
    REGISTRY.with_borrow_mut(|registry| {
        let description = registry.described.get(&id).cloned().unwrap_or_default();
        let frame = registry.windows.entry(window).or_default();
        if frame.phase != Phase::Prepaint || frame.records.len() >= MAX_ENTRIES {
            frame.records.clear();
            frame.phase = Phase::Prepaint;
        }
        frame.records.push(Record {
            id,
            bounds,
            description,
            painted: false,
        });
        frame.records.len() - 1
    })
}

fn painted(window: &Window, index: usize) {
    let window = window.window_handle().window_id();
    REGISTRY.with_borrow_mut(|registry| {
        if let Some(frame) = registry.windows.get_mut(&window) {
            frame.phase = Phase::Paint;
            if let Some(record) = frame.records.get_mut(index) {
                record.painted = true;
            }
        }
    });
}

/// The elements with an automation id that the window's last frame drew, in paint order.
/// An id that appears twice is a duplicate on screen.
pub fn elements(window: &Window) -> Vec<Shown> {
    let window = window.window_handle().window_id();
    REGISTRY.with_borrow(|registry| {
        registry
            .windows
            .get(&window)
            .map(|frame| {
                frame
                    .records
                    .iter()
                    .filter(|record| record.painted)
                    .map(shown)
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn shown(record: &Record) -> Shown {
    let d = &record.description;
    let mut states = Vec::new();
    if d.selected == Some(true) {
        states.push("selected");
    }
    match d.expanded {
        Some(true) => states.push("expanded"),
        Some(false) => states.push("collapsed"),
        None => {}
    }
    match d.toggled {
        Some(Toggled::True) => states.push("on"),
        Some(Toggled::False) => states.push("off"),
        Some(Toggled::Mixed) => states.push("mixed"),
        None => {}
    }
    if d.disabled {
        states.push("disabled");
    }
    Shown {
        id: record.id.clone(),
        bounds: record.bounds,
        role: d.role,
        name: d.name.clone(),
        description: d.description.clone(),
        states,
        level: d.level,
        position: d.position,
        active_descendant: d.active_descendant,
    }
}

/// A role as a kebab-case name, for example `button`, `check-box` or `list-box-option`.
pub fn role_name(role: Role) -> String {
    let mut name = String::new();
    for (i, c) in format!("{role:?}").chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                name.push('-');
            }
            name.push(c.to_ascii_lowercase());
        } else {
            name.push(c);
        }
    }
    name
}
