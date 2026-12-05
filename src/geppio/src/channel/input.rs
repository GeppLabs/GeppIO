//! Input injected through the window's own event dispatch, the path the platform's input
//! takes: pointer events at an element's centre, keystrokes and typed characters. Nothing
//! reaches the operating system or another window.
use gpui::{
    App, Bounds, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, PlatformInput, Point, Window,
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

fn move_to(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Modifiers::none(),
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
    window.dispatch_keystroke(keystroke.clone(), cx);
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
