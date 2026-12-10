//! Input injected through the window's own event dispatch, the path the platform's input
//! takes: pointer events at an element's centre, scroll steps and drags from it, keystrokes
//! and typed characters. Nothing reaches the operating system or another window.
use gpui::{
    App, Bounds, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent, Size, Window, point, px,
};

use super::protocol::Held;

/// The pointer moves over `bounds`' centre.
pub fn hover(bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    move_to(bounds.center(), window, cx);
}

/// The pointer moves to `bounds`' centre and clicks there with the primary button, the
/// `held` modifier keys down.
pub fn click(bounds: Bounds<Pixels>, held: Held, window: &mut Window, cx: &mut App) {
    let position = bounds.center();
    move_to(position, window, cx);
    let modifiers = Modifiers {
        control: held.control,
        shift: held.shift,
        alt: held.alt,
        ..Modifiers::none()
    };
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        }),
        cx,
    );
}

/// The pointer moves to `position`.
pub fn move_to(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Modifiers::none(),
        }),
        cx,
    );
}

/// One scroll step at `position`: `delta` logical pixels on each axis, as a pointing device
/// that scrolls by pixels reports it. A negative `y` scrolls down: the content moves up.
pub fn wheel(position: Point<Pixels>, delta: Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(delta),
            modifiers: Modifiers::none(),
            ..ScrollEvent::default()
        }),
        cx,
    );
}

/// Where the pointer rests for a scroll at `centre`: `offset` logical pixels from it, when
/// that point is inside a window of `size`; `None` otherwise.
pub fn resting_point(
    centre: Point<Pixels>,
    offset: (i32, i32),
    size: Size<Pixels>,
) -> Option<Point<Pixels>> {
    let at = point(
        centre.x + px(offset.0 as f32),
        centre.y + px(offset.1 as f32),
    );
    Bounds::new(Point::default(), size)
        .contains(&at)
        .then_some(at)
}

/// One scroll step at `position` ([`wheel`]), which takes the pointer there; then, when it
/// rests elsewhere, the pointer back to `rest`.
pub fn wheel_resting(
    position: Point<Pixels>,
    delta: Point<Pixels>,
    rest: Option<Point<Pixels>>,
    window: &mut Window,
    cx: &mut App,
) {
    wheel(position, delta, window, cx);
    if let Some(at) = rest {
        move_to(at, window, cx);
    }
}

/// A drag begins: the pointer moves to `position` and the primary button goes down there.
pub fn drag_start(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    move_to(position, window, cx);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
}

/// The pointer moves to `position` with the primary button held.
pub fn drag_move(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::none(),
        }),
        cx,
    );
}

/// A drag ends: the primary button is released at `position`.
pub fn drag_end(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::none(),
            click_count: 1,
        }),
        cx,
    );
}

/// The keystrokes of `keys`, space-separated in the framework's syntax (`ctrl-z`,
/// `shift-tab`, `enter`). `None` when one of them is not a keystroke.
pub fn keystrokes(keys: &str, cx: &App) -> Option<Vec<Keystroke>> {
    let os = cx.platform_info().os;
    keys.split_whitespace()
        .map(|source| Keystroke::parse_with_os(source, os).ok())
        .collect()
}

/// `keystroke` pressed, then released.
pub fn press(keystroke: Keystroke, window: &mut Window, cx: &mut App) {
    key_down(keystroke.clone(), window, cx);
    key_up(keystroke, window, cx);
}

/// `keystroke` goes down: its key binding runs, or its character goes to the focused
/// element's text input.
pub fn key_down(keystroke: Keystroke, window: &mut Window, cx: &mut App) {
    window.dispatch_keystroke(keystroke, cx);
}

/// `keystroke` comes back up. A key event that finds the window changed draws it before it
/// is dispatched (the framework keeps what it dispatches through current that way), so a
/// release right after a press that changed something draws a frame.
pub fn key_up(keystroke: Keystroke, window: &mut Window, cx: &mut App) {
    window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
}

/// The keystroke that types `c`: the character itself, delivered to the focused element's
/// text input when no key binding takes it.
pub fn typed(c: char) -> Keystroke {
    let key = match c {
        ' ' => "space".to_owned(),
        c => c.to_lowercase().collect(),
    };
    Keystroke {
        modifiers: Modifiers::none(),
        key,
        key_char: Some(c.to_string()),
    }
}
