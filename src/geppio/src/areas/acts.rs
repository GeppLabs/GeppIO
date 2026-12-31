//! The count of what the person does in the window: every key, whether or not something is bound to
//! it, and every press of the mouse, wherever it is. An answer of a plugin moves the focus only
//! while the act that it answers is the last. The wheel is not counted, since it takes nobody
//! anywhere; that it turned after the last act is known, for an answer that would scroll. None of
//! this asks for a frame.

use gpui::{
    App, DispatchPhase, Global, IntoElement, MouseDownEvent, ScrollEvent, Styled, Subscription,
    canvas,
};

/// What the person did.
#[derive(Default)]
struct Acts {
    /// The number of the last act.
    last: u64,
    /// Whether the wheel turned since.
    scrolled: bool,
}

impl Global for Acts {}

/// Counts an act of the person and says its number: from 1, each higher than those before it.
pub(super) fn count(cx: &mut App) -> u64 {
    let acts = cx.default_global::<Acts>();
    acts.last += 1;
    acts.scrolled = false;
    acts.last
}

/// The number of the last act; 0 before the first.
pub(super) fn last(cx: &App) -> u64 {
    cx.try_global::<Acts>().map_or(0, |acts| acts.last)
}

/// Whether the person turned the wheel since the last act.
pub(super) fn scrolled(cx: &App) -> bool {
    cx.try_global::<Acts>().is_some_and(|acts| acts.scrolled)
}

/// Counts every key from here on, before anything takes it: one that is bound to a command never
/// comes to who listens for keys.
pub(super) fn count_keys(cx: &mut App) -> Subscription {
    cx.intercept_keystrokes(|_, _, cx| {
        count(cx);
    })
}

/// Draws nothing, and counts every press in the window that it is drawn in, and knows of every turn
/// of the wheel there, before anything takes it. The window itself is asked, not an element: what
/// stands over that one would keep the press.
pub(super) fn presses() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    count(cx);
                }
            });
            window.on_mouse_event(|_: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    cx.default_global::<Acts>().scrolled = true;
                }
            });
        },
    )
    .absolute()
    .size_0()
}
