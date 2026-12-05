//! Modal task dialogs: the restore consent ([`confirm`]) and the document and Explorer
//! questions ([`choose`]), owned by the application's window ([`active_window`]).
//!
//! A dialog blocks until it closes: the caller runs it on a thread of its own, never on the
//! UI thread. Its texts are NUL-terminated copies that live for the whole call (an interior NUL
//! is dropped rather than ending a text early); the result is a plain value, the pressed
//! button's index checked against the button count.
#[cfg(windows)]
mod windows;

/// A window of this application that may own a dialog, captured on the UI thread with
/// [`active_window`]. It is only ever passed back to the system, which checks that it still
/// names a window before it owns anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window(
    /// The window handle's value (`HWND`).
    #[cfg_attr(not(windows), allow(dead_code))]
    isize,
);

/// The UI thread's active window (the application's window while the user works in it), the
/// owner of the dialogs. The UI framework does not expose its window handle, so the
/// application captures this on the UI thread when an action starts.
pub fn active_window() -> Option<Window> {
    #[cfg(windows)]
    {
        windows::active_window().map(Window)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// A modal task dialog owned by `owner` (disabled while it shows) with the window `title`,
/// the main `instruction`, the `content`, and two buttons, `yes` and `no`, where `no` is the
/// default and Escape or closing answers it. Blocks until the dialog closes: call it on a
/// thread of its own, never on the UI thread. True only for `yes`.
pub fn confirm(
    owner: Option<Window>,
    title: &str,
    instruction: &str,
    content: &str,
    yes: &str,
    no: &str,
) -> bool {
    choose(owner, title, instruction, content, &[yes, no], 1, false) == Some(0)
}

/// A modal task dialog owned by `owner` with the window `title`, the main `instruction`, the
/// `content` and one button per label, `default` focused, with the warning icon when
/// `warning`, else the information icon. Blocks until the dialog closes: call it on a thread
/// of its own, never on the UI thread. The pressed button's index; `None` for Escape, the
/// close button or a failure (the caller answers its cancel choice).
pub fn choose(
    owner: Option<Window>,
    title: &str,
    instruction: &str,
    content: &str,
    labels: &[&str],
    default: usize,
    warning: bool,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        windows::choose(
            owner.map(|window| window.0),
            &windows::Texts {
                title,
                instruction,
                content,
                labels,
            },
            default,
            warning,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, title, instruction, content, default, warning);
        None
    }
}
