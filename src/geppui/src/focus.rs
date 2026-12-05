//! Focus handles of controls by id, one registry per window.
//!
//! A primitive's element state follows its place in the element tree, but focus has to
//! reach a control by its id from anywhere: a menu moves focus between its items from its
//! own key handler, a host returns focus to the control that opened a dialog. So each
//! window keeps one handle per control id, and every primitive that takes an id tracks
//! that handle ([`handle`]). Ids are unique within a window; the same id in two windows
//! names two controls. Code that draws without the window at hand (a host's render
//! helpers) keeps the window's [`Registry`] instead.
//!
//! The registry forgets what is gone. It holds an entry's handle while its control is
//! drawn, holds the focus or was asked for since the last sweep; after each frame in which
//! any control was asked for, a sweep lets go of the others (a closed menu's items, a
//! removed row). An entry whose handle a host still keeps (to return the focus to it later)
//! names the same handle until the host drops it too; then the entry goes. The entries of a
//! closed window go with it.
use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{
    AnyWindowHandle, App, FocusHandle, Global, SharedString, WeakFocusHandle, Window, WindowId,
};

struct Entry {
    /// Held while the control is drawn, focused or asked for.
    held: Option<FocusHandle>,
    /// The same handle, while anyone holds it.
    weak: WeakFocusHandle,
    /// Asked for since the last sweep.
    asked: bool,
}

impl Entry {
    /// The entry's handle while anyone holds it.
    fn live(&self) -> Option<FocusHandle> {
        self.held.clone().or_else(|| self.weak.upgrade())
    }
}

#[derive(Default)]
struct WindowFocus {
    entries: HashMap<SharedString, Entry>,
    /// A sweep waits for the next frame.
    sweep_due: bool,
}

/// Every window's registry. It lives on the UI thread, which draws every window; the
/// cell lets a lookup mark its entry without a mutable borrow of the application.
#[derive(Default)]
struct Registries {
    windows: RefCell<HashMap<WindowId, WindowFocus>>,
}

impl Global for Registries {}

/// The registries, installed on first use together with the forgetting of closed windows.
fn registries(cx: &mut App) -> &Registries {
    if !cx.has_global::<Registries>() {
        cx.set_global(Registries::default());
        cx.on_window_closed(|cx, closed| {
            if let Some(registries) = cx.try_global::<Registries>() {
                registries.windows.borrow_mut().remove(&closed);
            }
        })
        .detach();
    }
    cx.global::<Registries>()
}

/// One window's registry, held by value (it is `Copy`): for code that draws or handles
/// input without the window at hand, such as a host's render helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registry {
    window: AnyWindowHandle,
}

impl Registry {
    /// The registry of `window`.
    pub fn of(window: &Window) -> Self {
        Self {
            window: window.window_handle(),
        }
    }

    /// The focus handle of the control `id` in this registry's window, a tab stop; the same
    /// as [`handle`].
    pub fn handle(&self, id: impl Into<SharedString>, cx: &mut App) -> FocusHandle {
        let (handle, schedule) = lookup(self.window.window_id(), id.into(), cx);
        if schedule {
            // The window is drawn later, when it is free again.
            let window = self.window;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, _| window.on_next_frame(sweep));
            });
        }
        handle
    }
}

/// The focus handle of the control `id` in `window`, a tab stop. The same id gives the
/// same handle for as long as the control is drawn, focused or asked for, or the host keeps
/// the handle.
pub fn handle(id: impl Into<SharedString>, window: &Window, cx: &mut App) -> FocusHandle {
    let (handle, schedule) = lookup(window.window_handle().window_id(), id.into(), cx);
    if schedule {
        window.on_next_frame(sweep);
    }
    handle
}

/// The handle a control tracks: the host's own `handle` when it passes one (made a tab
/// stop), else the window's registered handle for `id` ([`handle`]).
pub fn control(
    id: impl Into<SharedString>,
    own: Option<FocusHandle>,
    window: &Window,
    cx: &mut App,
) -> FocusHandle {
    match own {
        Some(own) => own.tab_stop(true),
        None => handle(id, window, cx),
    }
}

/// The id of the registered control that holds `window`'s focus.
pub fn focused(window: &Window, cx: &App) -> Option<SharedString> {
    let registries = cx.try_global::<Registries>()?;
    let windows = registries.windows.borrow();
    windows
        .get(&window.window_handle().window_id())?
        .entries
        .iter()
        .find(|(_, entry)| entry.live().is_some_and(|handle| handle.is_focused(window)))
        .map(|(id, _)| id.clone())
}

/// The handle of `id` in the window `key` (made on first use) and whether a sweep must be
/// scheduled for that window.
fn lookup(key: WindowId, id: SharedString, cx: &mut App) -> (FocusHandle, bool) {
    let (found, schedule) = {
        let mut windows = registries(cx).windows.borrow_mut();
        let focus = windows.entry(key).or_default();
        let found = focus.entries.get_mut(&id).and_then(|entry| {
            let handle = entry.live()?;
            entry.held = Some(handle.clone());
            entry.asked = true;
            Some(handle)
        });
        (found, !std::mem::replace(&mut focus.sweep_due, true))
    };
    let handle = found.unwrap_or_else(|| {
        let handle = cx.focus_handle();
        let entry = Entry {
            held: Some(handle.clone()),
            weak: handle.downgrade(),
            asked: true,
        };
        if let Some(focus) = registries(cx).windows.borrow_mut().get_mut(&key) {
            focus.entries.insert(id, entry);
        }
        handle
    });
    (handle.tab_stop(true), schedule)
}

/// Lets go of the handles of `window` whose control the last frame did not draw, that do
/// not hold the focus and that nobody asked for since the previous sweep; an entry whose
/// handle nobody else holds then goes.
fn sweep(window: &mut Window, cx: &mut App) {
    let Some(registries) = cx.try_global::<Registries>() else {
        return;
    };
    let mut windows = registries.windows.borrow_mut();
    let Some(focus) = windows.get_mut(&window.window_handle().window_id()) else {
        return;
    };
    focus.sweep_due = false;
    focus.entries.retain(|_, entry| {
        let Some(handle) = entry.held.take().or_else(|| entry.weak.upgrade()) else {
            return false;
        };
        let asked = std::mem::replace(&mut entry.asked, false);
        if asked || handle.is_rendered(window) || handle.is_focused(window) {
            entry.held = Some(handle);
            return true;
        }
        drop(handle);
        entry.weak.upgrade().is_some()
    });
}

/// The ids registered in `window`, sorted (tests).
#[cfg(test)]
pub(crate) fn ids(window: &Window, cx: &App) -> Vec<SharedString> {
    let Some(registries) = cx.try_global::<Registries>() else {
        return Vec::new();
    };
    let windows = registries.windows.borrow();
    let mut ids: Vec<SharedString> = windows
        .get(&window.window_handle().window_id())
        .map(|focus| focus.entries.keys().cloned().collect())
        .unwrap_or_default();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests;
