//! One timed step of the measuring commands: an input dispatched to the window and one draw
//! of the window, both on the calling thread (the UI thread), between two readings of a clock
//! the caller supplies.
//!
//! The draw is the one the next frame would have made: it leaves the window drawn and not yet
//! presented, exactly as the frame handler leaves it between its own draw and its present. The
//! next frame the platform asks for therefore finds nothing to draw and presents this one: no
//! frame is presented twice and what is on screen is never older than it would have been. The
//! presentation itself (handing the drawn scene to the graphics device) happens there and is
//! not part of the time measured.
//!
//! The window is also drawn once before the clock starts, so the step begins with nothing
//! pending. A frame the application owed for its own reasons (a background result that
//! arrived since the last frame) would otherwise be drawn inside the time measured: by the
//! step's draw, or earlier still by a key event, which draws a changed window before it is
//! dispatched. For the same reason a key comes back up after the step's draw, as the
//! platform delivers it, and not before.
//!
//! The step's draw is made whether or not the input changed anything, so a step that
//! changes nothing costs one full draw: an upper bound of what its frame would have cost.
use gpui::{AnyWindowHandle, App, AppContext, Window};

/// Draws one frame of `window` now.
pub fn draw(window: &mut Window, cx: &mut App) {
    window.draw(cx).clear(cx);
}

/// Draws `window` so nothing is pending, then runs `dispatch` (the input, with the effects
/// it queues), draws `window` once, runs `release` (what of the input follows the frame that
/// shows its effect: a key coming back up), and returns what `clock` counted between its
/// reading before the dispatch and its reading after the release. An error when the window
/// is closed.
pub fn timed<C: AppContext>(
    cx: &mut C,
    window: AnyWindowHandle,
    clock: &dyn Fn() -> u64,
    dispatch: impl FnOnce(&mut C) -> gpui::Result<()>,
    release: impl FnOnce(&mut C) -> gpui::Result<()>,
) -> gpui::Result<u64> {
    cx.update_window(window, |_, window, cx| draw(window, cx))?;
    let before = clock();
    dispatch(cx)?;
    cx.update_window(window, |_, window, cx| draw(window, cx))?;
    release(cx)?;
    Ok(clock().saturating_sub(before))
}
