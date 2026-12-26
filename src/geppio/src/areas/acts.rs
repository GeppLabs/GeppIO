//! The count of what the person does in the window: every key, whether or not something is bound to
//! it, and every press of the mouse, wherever it is. An answer of a plugin moves the focus only
//! while the act that it answers is the last. The wheel is not counted: it takes nobody anywhere.
//! Counting asks for no frame.

use gpui::{App, DispatchPhase, Global, IntoElement, MouseDownEvent, Styled, Subscription, canvas};

/// The number of the last act.
#[derive(Default)]
struct Acts(u64);

impl Global for Acts {}

/// Counts an act of the person and says its number: from 1, each higher than those before it.
pub(super) fn count(cx: &mut App) -> u64 {
    let acts = cx.default_global::<Acts>();
    acts.0 += 1;
    acts.0
}

/// The number of the last act; 0 before the first.
pub(super) fn last(cx: &App) -> u64 {
    cx.try_global::<Acts>().map_or(0, |acts| acts.0)
}

/// Counts every key from here on, before anything takes it: one that is bound to a command never
/// comes to who listens for keys.
pub(super) fn count_keys(cx: &mut App) -> Subscription {
    cx.intercept_keystrokes(|_, _, cx| {
        count(cx);
    })
}

/// Draws nothing, and counts every press in the window that it is drawn in, before anything takes
/// it. The window itself is asked, not an element: what stands over that one would keep the press.
pub(super) fn presses() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    count(cx);
                }
            });
        },
    )
    .absolute()
    .size_0()
}
