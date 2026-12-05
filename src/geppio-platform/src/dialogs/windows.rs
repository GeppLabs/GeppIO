//! The Windows backend of [`super`]: `TaskDialogIndirect` with a `TASKDIALOGCONFIG` (packed,
//! as `commctrl.h` declares it) whose strings and button array are locals that outlive the
//! call; only the pressed button is written back.
use core::ffi::c_void;

use crate::wide::WideString;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetActiveWindow() -> *mut c_void;
    fn IsWindow(window: *mut c_void) -> i32;
}

// `comctl32.dll` version 6, which the application manifest selects (the UI framework's own
// prompts use the same entry point).
#[link(name = "comctl32")]
unsafe extern "system" {
    fn TaskDialogIndirect(
        config: *const TaskDialogConfig,
        button: *mut i32,
        radio: *mut i32,
        verification: *mut i32,
    ) -> i32;
}

/// `TASKDIALOG_BUTTON` (`commctrl.h` packs the task dialog structures to 1 byte).
#[repr(C, packed(1))]
struct TaskDialogButton {
    id: i32,
    text: *const u16,
}

/// `TASKDIALOGCONFIG`, packed like `commctrl.h`; the icon unions are their pointer form.
#[repr(C, packed(1))]
struct TaskDialogConfig {
    size: u32,
    parent: *mut c_void,
    instance: *mut c_void,
    flags: u32,
    common_buttons: u32,
    title: *const u16,
    main_icon: *const u16,
    main_instruction: *const u16,
    content: *const u16,
    button_count: u32,
    buttons: *const TaskDialogButton,
    default_button: i32,
    radio_count: u32,
    radios: *const TaskDialogButton,
    default_radio: i32,
    verification: *const u16,
    expanded_information: *const u16,
    expanded_control: *const u16,
    collapsed_control: *const u16,
    footer_icon: *const u16,
    footer: *const u16,
    callback: *const c_void,
    callback_data: isize,
    width: u32,
}

// The documented x64 size of `TASKDIALOGCONFIG`.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<TaskDialogConfig>() == 160);

const TDF_ALLOW_DIALOG_CANCELLATION: u32 = 0x0008;
const TDF_POSITION_RELATIVE_TO_WINDOW: u32 = 0x1000;
const TDF_SIZE_TO_CONTENT: u32 = 0x0100_0000;
/// `TD_INFORMATION_ICON` (`MAKEINTRESOURCEW(-3)`) and `TD_WARNING_ICON` (`-1`).
const TD_INFORMATION_ICON: usize = 0xFFFD;
const TD_WARNING_ICON: usize = 0xFFFF;
/// The first custom button's id (`IDOK` and friends stay below 100).
const FIRST_ID: i32 = 100;

/// A dialog's texts, as the caller gave them.
pub(crate) struct Texts<'a> {
    pub(crate) title: &'a str,
    pub(crate) instruction: &'a str,
    pub(crate) content: &'a str,
    pub(crate) labels: &'a [&'a str],
}

/// The calling thread's active window, if any.
pub(crate) fn active_window() -> Option<isize> {
    // SAFETY: takes no arguments and returns a window handle by value.
    let window = unsafe { GetActiveWindow() };
    (!window.is_null()).then_some(window as isize)
}

/// See [`super::choose`]; `labels` is not empty.
pub(crate) fn choose(
    owner: Option<isize>,
    texts: &Texts<'_>,
    default: usize,
    warning: bool,
) -> Option<usize> {
    // A window that closed meanwhile is not an owner.
    let parent = owner
        .map(|window| window as *mut c_void)
        // SAFETY: `IsWindow` accepts any value and only reports whether it names a window.
        .filter(|&window| unsafe { IsWindow(window) } != 0)
        .unwrap_or(core::ptr::null_mut());
    let title = WideString::lossy(texts.title);
    let instruction = WideString::lossy(texts.instruction);
    let content = WideString::lossy(texts.content);
    let labels: Vec<WideString> = texts.labels.iter().map(|l| WideString::lossy(l)).collect();
    let buttons: Vec<TaskDialogButton> = labels
        .iter()
        .enumerate()
        .map(|(i, text)| TaskDialogButton {
            id: FIRST_ID + i as i32,
            text: text.as_ptr(),
        })
        .collect();
    let default_id = FIRST_ID + default.min(labels.len().saturating_sub(1)) as i32;
    let icon = if warning {
        TD_WARNING_ICON
    } else {
        TD_INFORMATION_ICON
    };
    let config = TaskDialogConfig {
        size: core::mem::size_of::<TaskDialogConfig>() as u32,
        parent,
        instance: core::ptr::null_mut(),
        flags: TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_POSITION_RELATIVE_TO_WINDOW
            | TDF_SIZE_TO_CONTENT,
        common_buttons: 0,
        title: title.as_ptr(),
        main_icon: icon as *const u16,
        main_instruction: instruction.as_ptr(),
        content: content.as_ptr(),
        button_count: buttons.len() as u32,
        buttons: buttons.as_ptr(),
        default_button: default_id,
        radio_count: 0,
        radios: core::ptr::null(),
        default_radio: 0,
        verification: core::ptr::null(),
        expanded_information: core::ptr::null(),
        expanded_control: core::ptr::null(),
        collapsed_control: core::ptr::null(),
        footer_icon: core::ptr::null(),
        footer: core::ptr::null(),
        callback: core::ptr::null(),
        callback_data: 0,
        width: 0,
    };
    let mut pressed: i32 = 0;
    // SAFETY: `config` and `buttons` are live locals of the packed `commctrl.h` layouts; every
    // string they point to is a NUL-terminated `WideString` that outlives the call; the
    // instance is null (no resource strings are used); only the pressed button is written
    // back, to a live local; the radio and verification outputs are null.
    let result = unsafe {
        TaskDialogIndirect(
            &config,
            &mut pressed,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };
    // Escape, the close button and any failure answer none of the buttons.
    let index = usize::try_from(pressed.checked_sub(FIRST_ID)?).ok()?;
    (result >= 0 && index < labels.len()).then_some(index)
}
