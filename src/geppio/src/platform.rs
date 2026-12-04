//! The host's only native calls:
//! - the Windows "Animation effects" setting, which maps to `prefers-reduced-motion`;
//! - the user's display language (`GetUserDefaultUILanguage`), which stands in for the
//!   language of "Idioma do sistema";
//! - the local wall-clock hour and minute of an instant (`SystemTimeToTzSpecificLocalTime`
//!   with the current time-zone rules), for the notification times;
//! - the identity of a file system object ([`file_identity`], and [`handle_identity`] for a
//!   file the host already opened: volume serial number, file index, creation time and hard
//!   link count), which the Explorer's navigation grant and the remembered-project file
//!   freeze and compare;
//! - the Explorer's one native write that the standard library cannot express:
//!   [`rename_no_replace`], a rename that never replaces an existing name, on a handle that
//!   is checked to be the expected file first;
//! - a document save's temporary and a Save As's new file: [`create_in`], an exclusive
//!   creation inside the pinned folder held as a [`PinnedFile`], renamed over the target
//!   through its own handle ([`PinnedFile::rename_replace`], the same checked handle rename
//!   with `ReplaceIfExists`) or deleted through it when the save does not commit;
//! - the restore consent ([`confirm`]) and the document dialogs ([`choose`]: unsaved
//!   changes, overwrite, reload), modal task dialogs owned by the app window, and the window
//!   that owns them ([`active_window`]);
//! - the plugin manager's pickers ([`pick`]): the common item dialog (`IFileOpenDialog`
//!   through `ole32` COM on a thread of its own) for "Carregar pasta local" (a folder) and
//!   "Instalar arquivo assinado" (one `.gpp` file). Only fixed titles, labels and the filter
//!   cross the boundary; the chosen path comes back and is never opened here. It is its own
//!   dialog (not GPUI's `prompt_for_paths`) because its title, OK label and
//!   `.gpp` filter are fixed;
//! - the terminal's pseudoconsole and shell process ([`Pty`]).
//! - the Git process tree's kill-on-close job ([`adopt_suspended`], [`ProcessJob`]).
//! - the SHA-256 of a remembered document's confirmed bytes ([`sha256`]): Windows CNG's
//!   default SHA-256 provider (`BCryptOpenAlgorithmProvider`), one `BCryptHash` call over
//!   the caller's slice into a 32-byte local, and `BCryptCloseAlgorithmProvider` by a guard.
//!   Only bytes the host already read cross the boundary; nothing is kept between calls.
//!
//! User-derived input crosses the boundary only as paths and dialog text. A path is a
//! folder the user picked or an entry the Explorer listed below it, in the verbatim
//! `\\?\C:\...` form the host uses for every Explorer call; it becomes a NUL-terminated
//! UTF-16 buffer (a path with an interior NUL is refused before any call). The terminal
//! passes a fixed absolute shell path and fixed arguments, the host's filtered environment
//! and its startup folder (the revalidated project root or the user's folder), all checked
//! here (absolute drive paths, no NUL, valid names and size); the user's keystrokes only ever
//! travel through the input pipe, as data.
//!
//! [`file_identity`] opens the object with `CreateFileW(path, 0, FILE_SHARE_READ |
//! FILE_SHARE_WRITE | FILE_SHARE_DELETE, null, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS |
//! FILE_FLAG_OPEN_REPARSE_POINT, null)`: no read, write or delete right is requested, nothing
//! is created or truncated, a link or junction is opened as itself rather than followed, and
//! sharing leaves every right to other processes. The one handle is queried with
//! `GetFileInformationByHandle` and always closed by its guard (`CloseHandle`), on success
//! and on failure.
//!
//! [`pin_folder`] holds the receiving folder of a write open as itself with the listing
//! right and without sharing delete access, so it cannot be renamed, moved or deleted while
//! held, after checking on that handle that it is a plain directory (not a reparse point)
//! with the expected identity.
//!
//! [`rename_no_replace`] requires a new name that is one bare component and a source that is
//! a direct child of the held folder. It opens the source like [`file_identity`] but with
//! the `DELETE` right (which a rename needs, and which fails with a sharing violation while
//! another process holds the file without `FILE_SHARE_DELETE`), checks on that very handle
//! that it is still the expected single-link regular file (same volume, index and creation
//! time, not a directory and not a reparse point) whose own name is the held folder's name
//! plus the source's, and only then renames that handle with
//! `SetFileInformationByHandle(FileRenameInfo)` and `ReplaceIfExists = FALSE`: an existing
//! destination, including one created after the Explorer's checks, fails with
//! `ERROR_ALREADY_EXISTS` and nothing is replaced. Win32 refuses a `RootDirectory` there
//! (`ERROR_INVALID_PARAMETER`), so the destination is the held folder's path plus the bare
//! name, built here; afterwards the renamed handle's name must be the held folder's current
//! name plus the new name, or the outcome is unconfirmed. The rename buffer is built on the
//! heap with its exact length.
//!
//! [`create_in`] builds the new name's path from the held folder's path and one bare
//! component and calls `CreateFileW(path, GENERIC_READ | GENERIC_WRITE | DELETE,
//! FILE_SHARE_READ, null, CREATE_NEW, FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
//! null)`: an existing name (a link included) fails, nothing is opened or truncated, and while
//! the handle is held nobody else can write, rename or delete the file. That handle must be a
//! single-link regular file whose own name is the held folder's current name plus the new
//! name; otherwise it is deleted through itself (`SetFileInformationByHandle(
//! FileDispositionInfo)`). A [`PinnedFile`] dropped before it is kept is deleted the same way,
//! never by path.
//!
//! [`PinnedFile::rename_replace`] runs the checks of [`rename_no_replace`] on the held handle
//! itself (no path is opened again) with the `ReplaceIfExists` byte set: the destination is
//! the pinned folder's path plus the target's bare name. A read-only target, or one another
//! process holds without delete sharing, refuses (`ERROR_ACCESS_DENIED`, a sharing
//! violation) and nothing is replaced; once the rename may have happened the file is kept.
//!
//! [`choose`] (and [`confirm`] through it) fills a `TASKDIALOGCONFIG` (packed, as
//! `commctrl.h` declares it) whose strings and button array live in local buffers for the
//! whole call, and blocks until the dialog closes; the host calls it on a thread of its own,
//! never on the UI thread. Every other buffer is a fixed-size struct on the caller's stack,
//! and the results are plain values (the pressed button's index, checked against the
//! button count).
//!
//! [`Pty`] is the terminal's pseudoconsole, kernel32's ConPTY only (no `conpty.dll` and
//! nothing from the executable's folder is loaded): two anonymous pipes (`CreatePipe`), the
//! pseudoconsole on their far ends (`CreatePseudoConsole`, whose copies of those ends are
//! closed at once), and the shell started by `CreateProcessW` with an absolute application
//! name, a command line quoted here from fixed arguments, an explicit environment block
//! (`CREATE_UNICODE_ENVIRONMENT`, never inherited implicitly), an explicit working directory,
//! no inherited handles and a `STARTUPINFOEXW` whose attribute list carries only
//! `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` (with `STARTF_USESTDHANDLES` and null standard
//! handles, so the host's own standard handles never reach the shell). Before the start,
//! `SetConsoleCtrlHandler(NULL, FALSE)` clears an "ignore Ctrl+C" attribute this console-less
//! process may have inherited from its launcher, so the shell's Ctrl+C works ("Interromper").
//! Every handle is owned
//! by a guard and closed exactly once; the pseudoconsole closes once (`ClosePseudoConsole`),
//! outside its lock, while the host keeps reading the output pipe. The operations are
//! `ResizePseudoConsole`, writes to the input pipe and blocking reads of the output pipe
//! (`std::fs::File` on the owned pipe ends), the exit code (`WaitForSingleObject`,
//! `GetExitCodeProcess`) and close: `ClosePseudoConsole`, a bounded wait, then
//! `TerminateProcess` if the shell is still running.
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use core::ffi::c_void;

    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    const LANG_PORTUGUESE: u16 = 0x16;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut c_void, win_ini: u32) -> i32;
        fn GetActiveWindow() -> *mut c_void;
        fn IsWindow(window: *mut c_void) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: *mut c_void,
        ) -> *mut c_void;
        fn GetFileInformationByHandle(file: *mut c_void, info: *mut ByHandleFileInformation)
        -> i32;
        fn SetFileInformationByHandle(
            file: *mut c_void,
            class: i32,
            info: *const c_void,
            size: u32,
        ) -> i32;
        fn GetFileInformationByHandleEx(
            file: *mut c_void,
            class: i32,
            info: *mut c_void,
            size: u32,
        ) -> i32;
        fn GetLastError() -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetUserDefaultUILanguage() -> u16;
        fn FileTimeToSystemTime(file_time: *const FileTime, system_time: *mut SystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            time_zone: *const c_void,
            universal: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
        fn CreatePipe(
            read: *mut *mut c_void,
            write: *mut *mut c_void,
            attributes: *const c_void,
            size: u32,
        ) -> i32;
        fn CreatePseudoConsole(
            size: Coord,
            input: *mut c_void,
            output: *mut c_void,
            flags: u32,
            console: *mut *mut c_void,
        ) -> i32;
        fn ResizePseudoConsole(console: *mut c_void, size: Coord) -> i32;
        fn ClosePseudoConsole(console: *mut c_void);
        fn InitializeProcThreadAttributeList(
            list: *mut c_void,
            count: u32,
            flags: u32,
            size: *mut usize,
        ) -> i32;
        fn UpdateProcThreadAttribute(
            list: *mut c_void,
            flags: u32,
            attribute: usize,
            value: *const c_void,
            size: usize,
            previous: *mut c_void,
            returned: *const usize,
        ) -> i32;
        fn DeleteProcThreadAttributeList(list: *mut c_void);
        fn CreateProcessW(
            application: *const u16,
            command_line: *mut u16,
            process_attributes: *const c_void,
            thread_attributes: *const c_void,
            inherit_handles: i32,
            flags: u32,
            environment: *const c_void,
            directory: *const u16,
            startup: *const StartupInfoW,
            information: *mut ProcessInformation,
        ) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
        fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
        fn SetConsoleCtrlHandler(handler: *const c_void, add: i32) -> i32;
    }

    // `comctl32.dll` version 6 (the application manifest selects it; GPUI's own prompts use
    // the same entry point).
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn TaskDialogIndirect(
            config: *const TaskDialogConfig,
            button: *mut i32,
            radio: *mut i32,
            verification: *mut i32,
        ) -> i32;
    }

    // Windows CNG (`bcrypt.dll`, part of the OS): the SHA-256 of the remembered documents.
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptOpenAlgorithmProvider(
            algorithm: *mut *mut c_void,
            id: *const u16,
            implementation: *const u16,
            flags: u32,
        ) -> i32;
        fn BCryptHash(
            algorithm: *mut c_void,
            secret: *const u8,
            secret_length: u32,
            input: *const u8,
            input_length: u32,
            output: *mut u8,
            output_length: u32,
        ) -> i32;
        fn BCryptCloseAlgorithmProvider(algorithm: *mut c_void, flags: u32) -> i32;
    }

    /// `FILETIME`: 100 ns intervals since 1601-01-01 UTC.
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    /// `SYSTEMTIME`.
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    /// `BY_HANDLE_FILE_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    struct ByHandleFileInformation {
        file_attributes: u32,
        creation_time: FileTime,
        last_access_time: FileTime,
        last_write_time: FileTime,
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }

    /// `FILE_BASIC_INFO`.
    #[repr(C)]
    #[derive(Default)]
    struct FileBasicInfo {
        creation_time: u64,
        last_access_time: u64,
        last_write_time: u64,
        change_time: u64,
        file_attributes: u32,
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

    const FILE_SHARE_READ: u32 = 0x1;
    const FILE_SHARE_WRITE: u32 = 0x2;
    const FILE_SHARE_DELETE: u32 = 0x4;
    const OPEN_EXISTING: u32 = 3;
    /// Creates only when the name is free (a link of that name counts as taken).
    const CREATE_NEW: u32 = 1;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    /// `FILE_INFO_BY_HANDLE_CLASS::FileDispositionInfo`.
    const FILE_DISPOSITION_INFO: i32 = 4;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    /// The standard right a rename needs on the source.
    const DELETE: u32 = 0x0001_0000;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    /// `FILE_INFO_BY_HANDLE_CLASS::FileRenameInfo`.
    const FILE_RENAME_INFO: i32 = 3;
    const ERROR_INVALID_NAME: u32 = 123;
    /// The listing right (`FILE_READ_DATA` on a directory).
    const FILE_LIST_DIRECTORY: u32 = 0x1;
    /// `FILE_INFO_BY_HANDLE_CLASS::FileBasicInfo` and `FileNameInfo`.
    const FILE_BASIC_INFO_CLASS: i32 = 0;
    const FILE_NAME_INFO_CLASS: i32 = 2;
    /// `FileAttributeTagInfo`.
    const FILE_ATTRIBUTE_TAG_INFO_CLASS: i32 = 9;
    const TDF_ALLOW_DIALOG_CANCELLATION: u32 = 0x0008;
    const TDF_POSITION_RELATIVE_TO_WINDOW: u32 = 0x1000;
    const TDF_SIZE_TO_CONTENT: u32 = 0x0100_0000;
    /// `TD_INFORMATION_ICON` (`MAKEINTRESOURCEW(-3)`) and `TD_WARNING_ICON` (`-1`).
    const TD_INFORMATION_ICON: usize = 0xFFFD;
    const TD_WARNING_ICON: usize = 0xFFFF;
    /// The first custom button's id (`IDOK` and friends stay below 100).
    const FIRST_ID: i32 = 100;

    /// An open handle, closed when dropped whatever path the call took.
    struct Handle(*mut c_void);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful `CreateFileW` and is closed exactly
            // once, here.
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Handle {
        /// Gives the handle up to a new owner, which closes it.
        fn into_raw(self) -> *mut c_void {
            let raw = self.0;
            core::mem::forget(self);
            raw
        }
    }

    /// Opens the object at `wide` as itself (a link is not followed), with `access` and
    /// `share`; the error code on failure. `wide` must be NUL-terminated without an interior
    /// NUL (see `super::wide_path`).
    fn open_shared(wide: &[u16], access: u32, share: u32) -> Result<Handle, u32> {
        if wide.last() != Some(&0) || wide[..wide.len() - 1].contains(&0) {
            return Err(ERROR_INVALID_NAME);
        }
        // SAFETY: `wide` is a live NUL-terminated UTF-16 buffer; the security attributes and
        // the template are null ("none"); OPEN_EXISTING never creates or truncates.
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                share,
                core::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                core::ptr::null_mut(),
            )
        };
        // `INVALID_HANDLE_VALUE` is -1; a null handle is never valid either.
        if raw.is_null() || raw as isize == -1 {
            // SAFETY: takes no arguments; reads this thread's last error.
            return Err(unsafe { GetLastError() });
        }
        Ok(Handle(raw))
    }

    /// [`open_shared`] with full sharing.
    fn open(wide: &[u16], access: u32) -> Result<Handle, u32> {
        open_shared(
            wide,
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        )
    }

    /// The identity and attributes of an open handle.
    fn query(handle: *mut c_void) -> Option<(super::Identity, u32)> {
        let mut info = ByHandleFileInformation::default();
        // SAFETY: the caller guarantees `handle` is open for the duration of the call; `info`
        // is a live, aligned local of the documented `#[repr(C)]` layout, which the call
        // fills.
        let ok = unsafe { GetFileInformationByHandle(handle, &mut info) } != 0;
        ok.then(|| {
            (
                super::Identity {
                    volume_serial: info.volume_serial_number,
                    file_index: (u64::from(info.file_index_high) << 32)
                        | u64::from(info.file_index_low),
                    creation_time: (u64::from(info.creation_time.high) << 32)
                        | u64::from(info.creation_time.low),
                    links: info.number_of_links,
                },
                info.file_attributes,
            )
        })
    }

    /// The identity, attributes and change time (`FILE_BASIC_INFO.ChangeTime`) of an open
    /// handle.
    fn stamp(handle: *mut c_void) -> Option<super::Stamp> {
        let (identity, attributes) = query(handle)?;
        let mut basic = FileBasicInfo::default();
        // SAFETY: the handle is open; `basic` is a live, aligned local of the documented
        // `FILE_BASIC_INFO` layout and `size` is its exact size; the call fills it.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FILE_BASIC_INFO_CLASS,
                (&mut basic as *mut FileBasicInfo).cast(),
                core::mem::size_of::<FileBasicInfo>() as u32,
            )
        } != 0;
        ok.then_some(super::Stamp {
            identity,
            attributes,
            change_time: basic.change_time,
        })
    }

    /// The volume-relative name of an open handle (`FILE_NAME_INFO`, e.g. `\proj\a.txt`).
    fn handle_name(handle: *mut c_void) -> Option<Vec<u16>> {
        // `FileNameLength` (bytes) then the name; 32,767 UTF-16 units at most.
        let mut buffer = vec![0u32; 1 + 32_768 / 2];
        let size = u32::try_from(buffer.len() * 4).ok()?;
        // SAFETY: the handle is open; `buffer` is a live, 4-byte aligned buffer of `size`
        // bytes, which the call fills with one `FILE_NAME_INFO`.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FILE_NAME_INFO_CLASS,
                buffer.as_mut_ptr().cast(),
                size,
            )
        } != 0;
        if !ok {
            return None;
        }
        let bytes: Vec<u8> = buffer.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let length = u32::from_ne_bytes(bytes[..4].try_into().ok()?) as usize;
        let name = bytes.get(4..4 + length)?;
        Some(
            name.as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_ne_bytes(*pair))
                .collect(),
        )
    }

    /// `FILE_ATTRIBUTE_TAG_INFO` of an open handle: its attributes and reparse tag.
    pub fn attribute_tag(handle: *mut c_void) -> Option<(u32, u32)> {
        // `FileAttributes` then `ReparseTag`, two DWORDs.
        let mut info = [0u32; 2];
        // SAFETY: the caller keeps the handle open; `info` is a live, aligned buffer of the
        // documented 8-byte `FILE_ATTRIBUTE_TAG_INFO` layout, which the call fills.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FILE_ATTRIBUTE_TAG_INFO_CLASS,
                info.as_mut_ptr().cast(),
                core::mem::size_of::<[u32; 2]>() as u32,
            )
        } != 0;
        ok.then_some((info[0], info[1]))
    }

    /// No access right is requested.
    pub fn file_identity(wide: &[u16]) -> Option<super::Identity> {
        let handle = open(wide, 0).ok()?;
        query(handle.0).map(|(identity, _)| identity)
    }

    /// `handle` is the raw handle of a `std::fs::File` the caller keeps open.
    pub fn handle_identity(handle: *mut c_void) -> Option<super::Identity> {
        query(handle).map(|(identity, _)| identity)
    }

    /// The stamp of the object at `wide`, opened as itself without any access right.
    pub fn file_stamp(wide: &[u16]) -> Option<super::Stamp> {
        let handle = open(wide, 0).ok()?;
        stamp(handle.0)
    }

    /// `handle` is the raw handle of a `std::fs::File` the caller keeps open.
    pub fn handle_stamp(handle: *mut c_void) -> Option<super::Stamp> {
        stamp(handle)
    }

    /// A folder held open as itself: it cannot be renamed, moved or deleted while held
    /// (its handle reads the listing and does not share delete access); a rename's source
    /// and destination are checked against it.
    pub struct FolderPin {
        handle: Handle,
        /// The verbatim path it was opened with, without its NUL.
        path: Vec<u16>,
        /// Its volume-relative name, read from the handle.
        name: Vec<u16>,
    }

    /// See `super::pin_folder`.
    pub fn pin_folder(wide: &[u16], expected: super::Identity) -> Option<FolderPin> {
        let handle = open_shared(
            wide,
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
        )
        .ok()?;
        let (actual, attributes) = query(handle.0)?;
        let same = actual.volume_serial == expected.volume_serial
            && actual.file_index == expected.file_index
            && actual.creation_time == expected.creation_time;
        if !same
            || attributes & FILE_ATTRIBUTE_DIRECTORY == 0
            || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        {
            return None;
        }
        let name = handle_name(handle.0)?;
        Some(FolderPin {
            handle,
            path: wide[..wide.len() - 1].to_vec(),
            name,
        })
    }

    const SEPARATOR: u16 = b'\\' as u16;

    /// `parent` + `\` + `child` (no doubled separator after a volume root).
    fn joined(parent: &[u16], child: &[u16]) -> Vec<u16> {
        let mut out = parent.to_vec();
        if out.last() != Some(&SEPARATOR) {
            out.push(SEPARATOR);
        }
        out.extend_from_slice(child);
        out
    }

    /// Case-insensitive equality of two UTF-16 names (`toLowerCase()`).
    fn same_name(a: &[u16], b: &[u16]) -> bool {
        String::from_utf16_lossy(a).to_lowercase() == String::from_utf16_lossy(b).to_lowercase()
    }

    /// One bare component: not empty, no NUL, separator, `:`, `.` or `..`.
    fn bare(name: &[u16]) -> bool {
        let dot = u16::from(b'.');
        !name.is_empty()
            && !name
                .iter()
                .any(|&u| u == 0 || u == SEPARATOR || u == u16::from(b'/') || u == u16::from(b':'))
            && name != [dot]
            && name != [dot, dot]
    }

    /// See `super::rename_no_replace`. `source` is
    /// NUL-terminated; `name` is not.
    pub fn rename_in(
        pin: &FolderPin,
        source: &[u16],
        name: &[u16],
        expected: super::Identity,
        replace: bool,
    ) -> super::RenameOutcome {
        use super::RenameOutcome;
        // The new name is one bare component, and the source is a direct child of the
        // pinned folder, both by its path and by its handle's name.
        if !bare(name) || source.last() != Some(&0) {
            return RenameOutcome::Denied;
        }
        let source_path = &source[..source.len() - 1];
        let Some(base) = source_path
            .strip_prefix(joined(&pin.path, &[]).as_slice())
            .filter(|base| bare(base))
        else {
            return RenameOutcome::Denied;
        };
        // Nothing can have changed before the handle is open and checked.
        let Ok(handle) = open(source, DELETE) else {
            return RenameOutcome::Denied;
        };
        rename_checked(pin, handle.0, base, name, expected, replace)
    }

    /// Renames the open `handle` (DELETE access), which must be the single-link regular file
    /// `expected` named `base` directly inside the pinned folder, to the bare `name` there.
    pub fn rename_checked(
        pin: &FolderPin,
        handle: *mut c_void,
        base: &[u16],
        name: &[u16],
        expected: super::Identity,
        replace: bool,
    ) -> super::RenameOutcome {
        use super::RenameOutcome;
        if !bare(name) || !bare(base) {
            return RenameOutcome::Denied;
        }
        let Some((actual, attributes)) = query(handle) else {
            return RenameOutcome::Denied;
        };
        if actual.volume_serial != expected.volume_serial
            || actual.file_index != expected.file_index
            || actual.creation_time != expected.creation_time
            || actual.links != 1
            || attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
        {
            return RenameOutcome::Denied;
        }
        if !handle_name(handle).is_some_and(|n| same_name(&n, &joined(&pin.name, base))) {
            return RenameOutcome::Denied;
        }
        // The destination is the pinned folder's own path plus the bare name, built here.
        // `SetFileInformationByHandle` refuses a `RootDirectory` (ERROR_INVALID_PARAMETER for
        // `FileRenameInfo` and `FileRenameInfoEx`), so the new name is a full path; the
        // folder stays held meanwhile and the landing is verified on the handles below.
        let mut destination = joined(&pin.path, name);
        destination.push(0);
        // `FILE_RENAME_INFO`: the `ReplaceIfExists`/`Flags` union (its first byte is the
        // `ReplaceIfExists` BOOLEAN: zero never replaces), the pointer-aligned
        // `RootDirectory` (null: `FileName` is a full path), the name length in bytes
        // without its NUL, then the name and its NUL.
        let pointer = core::mem::size_of::<*mut c_void>();
        let Ok(length) = u32::try_from((destination.len() - 1) * 2) else {
            return RenameOutcome::Denied;
        };
        let offset = 2 * pointer + 4;
        let mut bytes = vec![0u8; offset + destination.len() * 2];
        bytes[0] = u8::from(replace);
        bytes[2 * pointer..2 * pointer + 4].copy_from_slice(&length.to_ne_bytes());
        for (i, unit) in destination.iter().enumerate() {
            bytes[offset + 2 * i..offset + 2 * i + 2].copy_from_slice(&unit.to_ne_bytes());
        }
        // An 8-byte aligned copy: the structure holds a pointer-sized field.
        let mut aligned = vec![0u64; bytes.len().div_ceil(8)];
        for (word, chunk) in aligned.iter_mut().zip(bytes.chunks(8)) {
            let mut eight = [0u8; 8];
            eight[..chunk.len()].copy_from_slice(chunk);
            *word = u64::from_ne_bytes(eight);
        }
        let Ok(size) = u32::try_from(aligned.len() * 8) else {
            return RenameOutcome::Denied;
        };
        // SAFETY: the caller keeps the handle open with DELETE access; `aligned` is a live, 8-byte
        // aligned buffer of `size` bytes holding a complete `FILE_RENAME_INFO` (header and
        // the NUL-terminated name), which the call only reads.
        let ok = unsafe {
            SetFileInformationByHandle(handle, FILE_RENAME_INFO, aligned.as_ptr().cast(), size)
        } != 0;
        if !ok {
            // SAFETY: takes no arguments; reads this thread's last error.
            return match unsafe { GetLastError() } {
                80 | 183 => RenameOutcome::Exists,
                2 | 3 | 5 | 32 | 33 => RenameOutcome::Denied,
                _ => RenameOutcome::Unknown,
            };
        }
        // The renamed file, by its own handle, is the new name inside the held folder, by
        // the folder's handle; anything else is reported as unconfirmed.
        let landed = match (handle_name(handle), handle_name(pin.handle.0)) {
            (Some(file), Some(folder)) => {
                same_name(&folder, &pin.name) && same_name(&file, &joined(&folder, name))
            }
            _ => false,
        };
        if landed {
            RenameOutcome::Moved
        } else {
            RenameOutcome::Unknown
        }
    }

    /// How [`create_in`] failed: the name is taken, the system refused before anything
    /// existed (or a mismatching creation was deleted again), or the outcome is unknown.
    pub enum CreateFailure {
        Exists,
        Denied,
        Unknown,
    }

    /// Creates the new file `name` (one bare component) inside the pinned folder: exclusive
    /// (`CREATE_NEW`, a link of that name counts as taken), held with read, write and delete
    /// access and shared for reading only, so nobody else can write, rename or delete it while
    /// held. The created handle must be a single-link regular file named `name` under the
    /// pinned folder's current name; otherwise it is deleted through its own handle.
    pub fn create_in(
        pin: &FolderPin,
        name: &[u16],
    ) -> Result<(std::fs::File, super::Identity), CreateFailure> {
        if !bare(name) {
            return Err(CreateFailure::Denied);
        }
        let mut path = joined(&pin.path, name);
        path.push(0);
        // SAFETY: `path` is a live NUL-terminated UTF-16 buffer without an interior NUL (a
        // bare name joined to the pinned folder's path); the security attributes and the
        // template are null ("none"); CREATE_NEW never opens or truncates an existing object.
        let raw = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE | DELETE,
                FILE_SHARE_READ,
                core::ptr::null(),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
                core::ptr::null_mut(),
            )
        };
        if raw.is_null() || raw as isize == -1 {
            // SAFETY: takes no arguments; reads this thread's last error.
            return Err(match unsafe { GetLastError() } {
                80 | 183 => CreateFailure::Exists,
                2 | 3 | 5 | 19 | 32 | 33 | 123 | 206 => CreateFailure::Denied,
                _ => CreateFailure::Unknown,
            });
        }
        let handle = Handle(raw);
        let checked = query(handle.0).filter(|(identity, attributes)| {
            identity.links == 1
                && attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) == 0
        });
        let placed = match (handle_name(handle.0), handle_name(pin.handle.0)) {
            (Some(file), Some(folder)) => {
                same_name(&folder, &pin.name) && same_name(&file, &joined(&pin.name, name))
            }
            _ => false,
        };
        match checked {
            Some((identity, _)) if placed => {
                use std::os::windows::io::FromRawHandle as _;
                // SAFETY: the handle is a valid file handle this call opened; `into_raw` gives
                // it up, and the `File` becomes its only owner and closes it.
                let file = unsafe { std::fs::File::from_raw_handle(handle.into_raw()) };
                Ok((file, identity))
            }
            _ if dispose(handle.0) => Err(CreateFailure::Denied),
            _ => Err(CreateFailure::Unknown),
        }
    }

    /// Deletes the file behind the open `handle` (DELETE access) when its last handle closes.
    pub fn dispose(handle: *mut c_void) -> bool {
        // `FILE_DISPOSITION_INFO`: one BOOLEAN, `DeleteFile`.
        let delete: u8 = 1;
        // SAFETY: the caller keeps the handle open with DELETE access; `delete` is a live
        // one-byte `FILE_DISPOSITION_INFO`, which the call only reads.
        unsafe {
            SetFileInformationByHandle(
                handle,
                FILE_DISPOSITION_INFO,
                (&delete as *const u8).cast(),
                1,
            ) != 0
        }
    }

    // COM (`ole32.dll`): the common item dialog of [`super::pick`].
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const c_void, flags: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            class: *const Guid,
            outer: *mut c_void,
            context: u32,
            interface: *const Guid,
            object: *mut *mut c_void,
        ) -> i32;
        fn CoTaskMemFree(memory: *mut c_void);
    }

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    /// `COMDLG_FILTERSPEC`.
    #[repr(C)]
    struct FilterSpec {
        name: *const u16,
        spec: *const u16,
    }

    /// `CLSID_FileOpenDialog`.
    const FILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xDC1C_5A9C,
        data2: 0xE88A,
        data3: 0x4DDE,
        data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
    };
    /// `IID_IFileOpenDialog`.
    const IFILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xD57C_7288,
        data2: 0xD4AD,
        data3: 0x4768,
        data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
    };
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const FOS_NOCHANGEDIR: u32 = 0x8;
    const FOS_PICKFOLDERS: u32 = 0x20;
    const FOS_FORCEFILESYSTEM: u32 = 0x40;
    const FOS_PATHMUSTEXIST: u32 = 0x800;
    const FOS_FILEMUSTEXIST: u32 = 0x1000;
    const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

    // Vtable slots: `IUnknown` (0–2), `IModalWindow::Show` (3), then `IFileDialog`.
    const RELEASE: usize = 2;
    const SHOW: usize = 3;
    const SET_FILE_TYPES: usize = 4;
    const SET_OPTIONS: usize = 9;
    const GET_OPTIONS: usize = 10;
    const SET_TITLE: usize = 17;
    const SET_OK_BUTTON_LABEL: usize = 18;
    const GET_RESULT: usize = 20;
    // `IShellItem::GetDisplayName`.
    const GET_DISPLAY_NAME: usize = 5;

    /// The function in `slot` of a COM object's vtable.
    ///
    /// SAFETY: `object` is a live COM interface pointer whose vtable has `slot`, and `F` is
    /// that method's exact `extern "system"` signature.
    unsafe fn slot<F: Copy>(object: *mut c_void, slot: usize) -> F {
        debug_assert_eq!(
            core::mem::size_of::<F>(),
            core::mem::size_of::<*const c_void>()
        );
        // SAFETY: per the contract, the first field of a COM object is its vtable pointer
        // and the vtable holds function pointers the size of `F`.
        unsafe {
            let vtable = *(object as *const *const *const c_void);
            core::mem::transmute_copy::<*const c_void, F>(&*vtable.add(slot))
        }
    }

    /// Releases one reference (`IUnknown::Release`) when dropped.
    struct Com(*mut c_void);
    impl Drop for Com {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is a live interface pointer this guard owns once.
                unsafe {
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                        slot(self.0, RELEASE);
                    release(self.0);
                }
            }
        }
    }

    /// Ends this thread's COM apartment when dropped (only if this call started it).
    struct Apartment(bool);
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: pairs the successful `CoInitializeEx` of this thread.
                unsafe { CoUninitialize() }
            }
        }
    }

    /// See `super::pick`. Every text buffer is NUL-terminated and outlives the calls.
    pub fn pick(
        owner: Option<isize>,
        folder: bool,
        title: &[u16],
        ok: &[u16],
        filter: Option<(&[u16], &[u16])>,
    ) -> Option<String> {
        // SAFETY: a null reserved pointer and documented flags.
        let started = unsafe {
            CoInitializeEx(
                core::ptr::null(),
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
        };
        if started < 0 {
            return None;
        }
        let _apartment = Apartment(true);
        let mut object: *mut c_void = core::ptr::null_mut();
        // SAFETY: both GUIDs are statics; `object` receives one reference on success.
        let created = unsafe {
            CoCreateInstance(
                &FILE_OPEN_DIALOG,
                core::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IFILE_OPEN_DIALOG,
                &mut object,
            )
        };
        if created < 0 || object.is_null() {
            return None;
        }
        let dialog = Com(object);
        let parent = owner
            .map(|w| w as *mut c_void)
            // SAFETY: `IsWindow` accepts any value and only reports whether it names a window.
            .filter(|&w| unsafe { IsWindow(w) } != 0)
            .unwrap_or(core::ptr::null_mut());
        // The filter the dialog keeps pointers into: alive until `Show` has returned.
        let specs = filter.map(|(name, spec)| {
            [FilterSpec {
                name: name.as_ptr(),
                spec: spec.as_ptr(),
            }]
        });
        // SAFETY: each slot is the documented `IFileOpenDialog`/`IShellItem` method with
        // its exact signature; every pointer argument is a live local or NUL-terminated
        // buffer; the returned item and string are released by their guard and
        // `CoTaskMemFree`.
        unsafe {
            let get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                slot(dialog.0, GET_OPTIONS);
            let mut options = 0u32;
            if get_options(dialog.0, &mut options) < 0 {
                return None;
            }
            options |= FOS_NOCHANGEDIR | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
            options |= if folder {
                FOS_PICKFOLDERS
            } else {
                FOS_FILEMUSTEXIST
            };
            let set_options: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
                slot(dialog.0, SET_OPTIONS);
            if set_options(dialog.0, options) < 0 {
                return None;
            }
            if let Some(specs) = &specs {
                let set_types: unsafe extern "system" fn(
                    *mut c_void,
                    u32,
                    *const FilterSpec,
                ) -> i32 = slot(dialog.0, SET_FILE_TYPES);
                if set_types(dialog.0, 1, specs.as_ptr()) < 0 {
                    return None;
                }
            }
            let set_title: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                slot(dialog.0, SET_TITLE);
            set_title(dialog.0, title.as_ptr());
            let set_ok: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                slot(dialog.0, SET_OK_BUTTON_LABEL);
            set_ok(dialog.0, ok.as_ptr());
            let show: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                slot(dialog.0, SHOW);
            // Cancel (`ERROR_CANCELLED`) and any failure answer `None`.
            if show(dialog.0, parent) != 0 {
                return None;
            }
            let get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                slot(dialog.0, GET_RESULT);
            let mut item: *mut c_void = core::ptr::null_mut();
            if get_result(dialog.0, &mut item) < 0 || item.is_null() {
                return None;
            }
            let item = Com(item);
            let display: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32 =
                slot(item.0, GET_DISPLAY_NAME);
            let mut name: *mut u16 = core::ptr::null_mut();
            if display(item.0, SIGDN_FILESYSPATH, &mut name) < 0 || name.is_null() {
                return None;
            }
            // The bound is tested before each read; a name that reaches it is refused.
            const MAX: usize = 32_768;
            let mut length = 0usize;
            while length < MAX && *name.add(length) != 0 {
                length += 1;
            }
            let path = (length < MAX)
                .then(|| String::from_utf16(core::slice::from_raw_parts(name, length)).ok())
                .flatten();
            CoTaskMemFree(name.cast());
            path
        }
    }

    /// The calling thread's active window, if any.
    pub fn active_window() -> Option<isize> {
        // SAFETY: takes no arguments and returns a window handle by value.
        let window = unsafe { GetActiveWindow() };
        (!window.is_null()).then_some(window as isize)
    }

    /// See `super::choose`. Every text buffer is NUL-terminated and outlives the call.
    pub fn choose(
        owner: Option<isize>,
        title: &[u16],
        instruction: &[u16],
        content: &[u16],
        labels: &[Vec<u16>],
        default: usize,
        warning: bool,
    ) -> Option<usize> {
        // A window that closed meanwhile is not an owner.
        // SAFETY: `IsWindow` accepts any value and only reports whether it names a window.
        let parent = owner
            .map(|w| w as *mut c_void)
            .filter(|&w| unsafe { IsWindow(w) } != 0)
            .unwrap_or(core::ptr::null_mut());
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
        // SAFETY: `config` and `buttons` are live locals of the packed `commctrl.h` layouts;
        // every string they point to is a NUL-terminated buffer borrowed for this call; the
        // instance is null (no resource strings are used); only the pressed button is
        // written back, to a live local; the radio and verification outputs are null.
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

    /// Milliseconds between 1601-01-01 and 1970-01-01.
    const EPOCH_1601_MS: i64 = 11_644_473_600_000;

    pub fn local_hour_minute(epoch_ms: f64) -> Option<(u16, u16)> {
        local_time(epoch_ms).map(|t| (t.hour, t.minute))
    }

    pub fn local_time(epoch_ms: f64) -> Option<geppio_core::workspace_tools::LocalTime> {
        if !epoch_ms.is_finite() {
            return None;
        }
        let ticks = (epoch_ms as i64)
            .checked_add(EPOCH_1601_MS)?
            .checked_mul(10_000)?;
        let ticks = u64::try_from(ticks).ok()?;
        let file_time = FileTime {
            low: ticks as u32,
            high: (ticks >> 32) as u32,
        };
        let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
        // SAFETY: both pointers are live, aligned locals of the documented `#[repr(C)]`
        // layouts; the call reads the first and writes the second.
        if unsafe { FileTimeToSystemTime(&file_time, &mut utc) } == 0 {
            return None;
        }
        // SAFETY: a null time zone selects the current one; `utc` is read and `local` is
        // written, both live, aligned locals of the `SYSTEMTIME` layout.
        if unsafe { SystemTimeToTzSpecificLocalTime(core::ptr::null(), &utc, &mut local) } == 0 {
            return None;
        }
        Some(geppio_core::workspace_tools::LocalTime {
            year: local.year,
            month: local.month,
            day: local.day,
            hour: local.hour,
            minute: local.minute,
            second: local.second,
        })
    }

    /// See `super::sha256`.
    pub fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
        // `BCryptHash` takes a 32-bit length; nothing the host hashes comes near it.
        let length = u32::try_from(bytes.len()).ok()?;
        // BCRYPT_SHA256_ALGORITHM, NUL-terminated.
        let id: Vec<u16> = "SHA256".encode_utf16().chain(std::iter::once(0)).collect();
        let mut algorithm: *mut c_void = std::ptr::null_mut();
        // SAFETY: `algorithm` is a live, aligned local the call writes one handle to; `id` is
        // a NUL-terminated UTF-16 buffer that outlives the call; a null implementation selects
        // the default (Microsoft primitive) provider; no flag is set.
        let status = unsafe {
            BCryptOpenAlgorithmProvider(&mut algorithm, id.as_ptr(), std::ptr::null(), 0)
        };
        if status < 0 || algorithm.is_null() {
            return None;
        }
        /// Closes the provider exactly once, on every path.
        struct Provider(*mut c_void);
        impl Drop for Provider {
            fn drop(&mut self) {
                // SAFETY: the handle came from a successful `BCryptOpenAlgorithmProvider` and is
                // closed only here.
                unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
            }
        }
        let provider = Provider(algorithm);
        let mut digest = [0u8; 32];
        // SAFETY: the provider handle is open; no secret (a plain hash, not an HMAC); `bytes`
        // is readable for `length` bytes (an empty slice's pointer is never read); `digest` is
        // a live local of exactly the SHA-256 output length, which the call fills.
        let status = unsafe {
            BCryptHash(
                provider.0,
                std::ptr::null(),
                0,
                bytes.as_ptr(),
                length,
                digest.as_mut_ptr(),
                digest.len() as u32,
            )
        };
        drop(provider);
        (status >= 0).then_some(digest)
    }

    pub fn portuguese_ui() -> bool {
        // SAFETY: takes no arguments and returns a LANGID by value.
        let lang = unsafe { GetUserDefaultUILanguage() };
        lang & 0x3ff == LANG_PORTUGUESE
    }

    pub fn reduced_motion() -> bool {
        let mut enabled: i32 = 1;
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL (i32) to the pointer, which is a
        // live, aligned local; no other argument is a pointer.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            )
        };
        ok != 0 && enabled == 0
    }

    // ---- the terminal's pseudoconsole -------------------------------------------------------

    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use std::sync::Mutex;

    /// `COORD`, passed by value.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Coord {
        x: i16,
        y: i16,
    }

    /// `STARTUPINFOW`.
    #[repr(C)]
    struct StartupInfoW {
        cb: u32,
        reserved: *mut u16,
        desktop: *mut u16,
        title: *mut u16,
        x: u32,
        y: u32,
        x_size: u32,
        y_size: u32,
        x_count_chars: u32,
        y_count_chars: u32,
        fill_attribute: u32,
        flags: u32,
        show_window: u16,
        reserved2_size: u16,
        reserved2: *mut u8,
        std_input: *mut c_void,
        std_output: *mut c_void,
        std_error: *mut c_void,
    }

    /// `STARTUPINFOEXW`.
    #[repr(C)]
    struct StartupInfoExW {
        startup: StartupInfoW,
        attributes: *mut c_void,
    }

    /// `PROCESS_INFORMATION`.
    #[repr(C)]
    struct ProcessInformation {
        process: *mut c_void,
        thread: *mut c_void,
        process_id: u32,
        thread_id: u32,
    }

    // The documented x64 sizes.
    #[cfg(target_pointer_width = "64")]
    const _: () = {
        assert!(core::mem::size_of::<StartupInfoW>() == 104);
        assert!(core::mem::size_of::<StartupInfoExW>() == 112);
        assert!(core::mem::size_of::<ProcessInformation>() == 24);
    };

    const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
    const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
    const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
    const WAIT_OBJECT_0: u32 = 0;
    const INFINITE: u32 = u32::MAX;
    /// The exit code a shell that outlived the close bound is terminated with.
    const TERMINATED: u32 = 1;

    /// A pseudoconsole (`HPCON`), closed exactly once when dropped.
    struct Console(*mut c_void);

    // SAFETY: an HPCON is an opaque handle that kernel32 accepts from any thread; its owner
    // ([`Pty`]) keeps it behind a lock, resizes it there and closes it only after taking it
    // out, so no call can race the close.
    unsafe impl Send for Console {}
    // SAFETY: see `Send`; a shared `Console` is only reachable through the owner's lock.
    unsafe impl Sync for Console {}

    impl Drop for Console {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful `CreatePseudoConsole` and is closed
            // exactly once, here. The call may wait until the output pipe drains, which the
            // host's reader (or the dropped read end) guarantees.
            unsafe { ClosePseudoConsole(self.0) };
        }
    }

    /// A one-entry process attribute list, deleted when dropped.
    struct Attributes {
        buffer: Vec<u64>,
        ready: bool,
    }

    impl Attributes {
        fn new() -> Result<Self, u32> {
            let mut size = 0usize;
            // SAFETY: a null list with a live `size` asks for the size only; the call fails
            // with ERROR_INSUFFICIENT_BUFFER after writing it.
            unsafe { InitializeProcThreadAttributeList(core::ptr::null_mut(), 1, 0, &mut size) };
            if size == 0 {
                // SAFETY: takes no arguments; reads this thread's last error.
                return Err(unsafe { GetLastError() });
            }
            let mut list = Self {
                buffer: vec![0u64; size.div_ceil(8)],
                ready: false,
            };
            // SAFETY: `buffer` is a live, 8-byte aligned allocation of at least `size` bytes
            // for one attribute, as the first call reported.
            let ok =
                unsafe { InitializeProcThreadAttributeList(list.pointer(), 1, 0, &mut size) } != 0;
            if !ok {
                // SAFETY: takes no arguments; reads this thread's last error.
                return Err(unsafe { GetLastError() });
            }
            list.ready = true;
            Ok(list)
        }

        fn pointer(&mut self) -> *mut c_void {
            self.buffer.as_mut_ptr().cast()
        }
    }

    impl Drop for Attributes {
        fn drop(&mut self) {
            if self.ready {
                // SAFETY: the list was initialized by `InitializeProcThreadAttributeList` in
                // this buffer, which is still live, and is deleted exactly once, here.
                unsafe { DeleteProcThreadAttributeList(self.pointer()) };
            }
        }
    }

    /// Takes ownership of a handle a successful call returned.
    fn owned(raw: *mut c_void) -> OwnedHandle {
        // SAFETY: callers pass a valid handle that nothing else owns; the `OwnedHandle`
        // becomes its only owner and closes it exactly once.
        unsafe { OwnedHandle::from_raw_handle(raw) }
    }

    /// An anonymous pipe: (read end, write end).
    fn pipe() -> Result<(OwnedHandle, OwnedHandle), u32> {
        let (mut read, mut write) = (core::ptr::null_mut(), core::ptr::null_mut());
        // SAFETY: both out-pointers are live locals; the security attributes are null (the
        // handles are not inheritable) and the size 0 asks for the default buffer.
        let ok = unsafe { CreatePipe(&mut read, &mut write, core::ptr::null(), 0) } != 0;
        if !ok {
            // SAFETY: takes no arguments; reads this thread's last error.
            return Err(unsafe { GetLastError() });
        }
        Ok((owned(read), owned(write)))
    }

    /// The pseudoconsole, the shell process and the host's ends of the pipes.
    pub struct Pty {
        console: Mutex<Option<Console>>,
        process: OwnedHandle,
        input: Mutex<Option<std::fs::File>>,
        output: Mutex<Option<std::fs::File>>,
    }

    /// Starts the shell on a new pseudoconsole. Every buffer is NUL-terminated (the
    /// environment block ends with two NULs) and checked by the caller; the size is valid.
    pub fn spawn(
        application: &[u16],
        mut command_line: Vec<u16>,
        environment: &[u16],
        directory: &[u16],
        cols: i16,
        rows: i16,
    ) -> Result<Pty, u32> {
        // Ctrl+C must reach the shell: clear an "ignore Ctrl+C" attribute this process may have
        // inherited (from a launcher that created it in a new process group), which the shell
        // would inherit in turn. This GUI process has no console of its own.
        // SAFETY: a null handler with FALSE only clears that process attribute; no pointer is
        // read.
        unsafe { SetConsoleCtrlHandler(core::ptr::null(), 0) };
        let (input_read, input_write) = pipe()?;
        let (output_read, output_write) = pipe()?;
        let mut raw_console = core::ptr::null_mut();
        // SAFETY: both pipe ends are open handles owned here; the size is passed by value and
        // `raw_console` is a live out-pointer. The pseudoconsole duplicates the two ends.
        let result = unsafe {
            CreatePseudoConsole(
                Coord { x: cols, y: rows },
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                0,
                &mut raw_console,
            )
        };
        if result != 0 {
            return Err(result as u32);
        }
        let console = Console(raw_console);
        // The pseudoconsole holds its own copies of its pipe ends.
        drop(input_read);
        drop(output_write);
        let output = std::fs::File::from(output_read);
        let fail = |code: u32, output: std::fs::File, console: Console| {
            // Nobody reads the output: drop the read end first, so the pseudoconsole never
            // waits on a full pipe while it closes.
            drop(output);
            drop(console);
            Err(code)
        };
        let mut attributes = match Attributes::new() {
            Ok(list) => list,
            Err(code) => return fail(code, output, console),
        };
        // SAFETY: the list was initialized for one attribute; for the pseudoconsole attribute
        // the value is the HPCON itself (not a pointer to it) and the size is a pointer's;
        // the previous-value and return-size outputs are null.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                attributes.pointer(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                console.0,
                core::mem::size_of::<*mut c_void>(),
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        } != 0;
        if !ok {
            // SAFETY: takes no arguments; reads this thread's last error.
            let code = unsafe { GetLastError() };
            return fail(code, output, console);
        }
        let startup = StartupInfoExW {
            startup: StartupInfoW {
                cb: core::mem::size_of::<StartupInfoExW>() as u32,
                reserved: core::ptr::null_mut(),
                desktop: core::ptr::null_mut(),
                title: core::ptr::null_mut(),
                x: 0,
                y: 0,
                x_size: 0,
                y_size: 0,
                x_count_chars: 0,
                y_count_chars: 0,
                fill_attribute: 0,
                flags: STARTF_USESTDHANDLES,
                show_window: 0,
                reserved2_size: 0,
                reserved2: core::ptr::null_mut(),
                std_input: core::ptr::null_mut(),
                std_output: core::ptr::null_mut(),
                std_error: core::ptr::null_mut(),
            },
            attributes: attributes.pointer(),
        };
        let mut information = ProcessInformation {
            process: core::ptr::null_mut(),
            thread: core::ptr::null_mut(),
            process_id: 0,
            thread_id: 0,
        };
        // SAFETY: the application name, directory and environment block are live,
        // NUL-terminated UTF-16 buffers (the block ends with two NULs) and the command line is
        // a live, mutable NUL-terminated buffer the call may modify; no attributes are passed
        // and no handle is inherited; the startup pointer is derived from the whole live
        // `STARTUPINFOEXW` (its first member is the `STARTUPINFOW`, its `cb` and
        // EXTENDED_STARTUPINFO_PRESENT announce the extended size), whose attribute list stays
        // initialized for the call; `information` is a live local the call fills.
        let ok = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command_line.as_mut_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr().cast(),
                directory.as_ptr(),
                (&startup as *const StartupInfoExW).cast(),
                &mut information,
            )
        } != 0;
        // The failure's code, read before anything else can change it.
        // SAFETY: takes no arguments; reads this thread's last error.
        let error = if ok { 0 } else { unsafe { GetLastError() } };
        drop(attributes);
        if !ok {
            return fail(error, output, console);
        }
        // The primary thread's handle is not needed.
        drop(owned(information.thread));
        Ok(Pty {
            console: Mutex::new(Some(console)),
            process: owned(information.process),
            input: Mutex::new(Some(std::fs::File::from(input_write))),
            output: Mutex::new(Some(output)),
        })
    }

    impl Pty {
        /// The host's end of the input pipe (once).
        pub fn take_input(&self) -> Option<std::fs::File> {
            self.input.lock().ok()?.take()
        }

        /// The host's end of the output pipe (once).
        pub fn take_output(&self) -> Option<std::fs::File> {
            self.output.lock().ok()?.take()
        }

        /// `ResizePseudoConsole`, while the pseudoconsole is open.
        pub fn resize(&self, cols: i16, rows: i16) -> bool {
            let Ok(console) = self.console.lock() else {
                return false;
            };
            let Some(console) = console.as_ref() else {
                return false;
            };
            // SAFETY: the pseudoconsole is open (it is closed only after being taken out of
            // this lock, which is held for the call); the size is passed by value.
            unsafe { ResizePseudoConsole(console.0, Coord { x: cols, y: rows }) == 0 }
        }

        /// Waits up to `milliseconds` (`INFINITE` with `None`) for the shell to exit; its exit
        /// code once it has.
        pub fn wait(&self, milliseconds: Option<u32>) -> Option<i32> {
            let handle = self.process.as_raw_handle();
            // SAFETY: the process handle is open for the life of `self`.
            let waited = unsafe { WaitForSingleObject(handle, milliseconds.unwrap_or(INFINITE)) };
            if waited != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0u32;
            // SAFETY: the process handle is open and `code` is a live local the call fills.
            let ok = unsafe { GetExitCodeProcess(handle, &mut code) } != 0;
            // An exit code is a DWORD; NTSTATUS codes are reported signed.
            ok.then_some(code as i32)
        }

        /// Closes the pseudoconsole (once): the attached shell and its console clients end.
        /// The lock is released before the call, which may wait for the output to drain.
        pub fn release_console(&self) {
            let console = self.console.lock().ok().and_then(|mut c| c.take());
            drop(console);
        }

        /// `TerminateProcess` with [`TERMINATED`].
        pub fn terminate(&self) -> bool {
            // SAFETY: the process handle is open for the life of `self`; terminating a process
            // that already exited fails harmlessly.
            unsafe { TerminateProcess(self.process.as_raw_handle(), TERMINATED) != 0 }
        }
    }

    impl Drop for Pty {
        fn drop(&mut self) {
            // An unread output pipe would keep the pseudoconsole waiting while it closes.
            drop(self.take_output());
            self.release_console();
            if self.wait(Some(0)).is_none() {
                self.terminate();
            }
        }
    }
}

/// The native identity of a file system object (`BY_HANDLE_FILE_INFORMATION`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub volume_serial: u32,
    /// `nFileIndexHigh:nFileIndexLow`.
    pub file_index: u64,
    /// `ftCreationTime` in 100 ns intervals since 1601-01-01 UTC.
    pub creation_time: u64,
    /// `nNumberOfLinks`.
    pub links: u32,
}

/// `path` as the NUL-terminated UTF-16 the wide API reads, or `None` when it holds an
/// interior NUL. The Explorer passes verbatim paths (`\\?\C:\...`), which are used exactly as
/// given (never prefixed twice). Any other drive path long enough to reach `MAX_PATH` takes
/// the `\\?\` prefix, as the standard library does.
fn wide_path(path: &str) -> Option<Vec<u16>> {
    if path.contains('\0') {
        return None;
    }
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    let mut wide: Vec<u16> = Vec::with_capacity(path.len() + 5);
    if drive && !path.starts_with(r"\\?\") && path.encode_utf16().count() >= 248 {
        wide.extend(r"\\?\".encode_utf16());
    }
    wide.extend(path.encode_utf16());
    wide.push(0);
    Some(wide)
}

/// The identity of the object at `path`, opened as itself (a link or junction is not
/// followed) and without any access right; `None` when it cannot be queried.
pub fn file_identity(path: &str) -> Option<Identity> {
    let wide = wide_path(path)?;
    #[cfg(windows)]
    {
        windows::file_identity(&wide)
    }
    #[cfg(not(windows))]
    {
        let _ = wide;
        None
    }
}

/// The identity of a file the host opened (`fstat`): the same fields as [`file_identity`],
/// read from the handle itself, so a path replaced after the open cannot answer for it.
pub fn handle_identity(file: &std::fs::File) -> Option<Identity> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        windows::handle_identity(file.as_raw_handle())
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        None
    }
}

/// The identity, attributes and change time of a file system object: the witness the
/// remembered-project file compares on its path and on its open handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub identity: Identity,
    /// `FILE_ATTRIBUTE_*`.
    pub attributes: u32,
    /// `FILE_BASIC_INFO.ChangeTime`: any metadata or content change moves it.
    pub change_time: u64,
}

/// The [`Stamp`] of the object at `path`, opened as itself without any access right.
pub fn file_stamp(path: &str) -> Option<Stamp> {
    let wide = wide_path(path)?;
    #[cfg(windows)]
    {
        windows::file_stamp(&wide)
    }
    #[cfg(not(windows))]
    {
        let _ = wide;
        None
    }
}

/// The [`Stamp`] of a file the host opened, read from the handle itself.
pub fn handle_stamp(file: &std::fs::File) -> Option<Stamp> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        windows::handle_stamp(file.as_raw_handle())
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        None
    }
}

/// `FILE_ATTRIBUTE_REPARSE_POINT`.
pub const REPARSE_POINT: u32 = 0x400;
/// A file whose content is not plainly on the volume: a reparse point, or offline
/// (`OFFLINE`), recall-on-open or recall-on-data-access content. A grant-bound read never
/// opens one, so no filter driver redirects or recalls it.
pub const NOT_LOCAL: u32 = REPARSE_POINT | 0x1000 | 0x0004_0000 | 0x0040_0000;

/// How [`open_read_granted`] refused.
#[derive(Debug)]
pub enum GrantedOpen {
    /// The object at the path is a name surrogate (a symbolic link, a junction or another
    /// mount point): it is never followed.
    Surrogate,
    /// The system refused the open.
    Io,
}

/// `IsReparseTagNameSurrogate`: the reparse point names another object.
pub fn name_surrogate(tag: u32) -> bool {
    tag & 0x2000_0000 != 0
}

/// Opens the file at `path` for reading for an explicit open of a listed file: the object
/// at the path is opened as itself first; a name surrogate (a symbolic link, a junction or
/// another mount point, which could lead to a network share or outside the grant) is refused
/// before anything behind it is opened; any other reparse point (cloud files, for example)
/// is opened again through its filter; a plain file keeps the
/// handle opened as itself. The caller checks the handle's identity before it reads.
pub fn open_read_granted(path: &str) -> Result<std::fs::File, GrantedOpen> {
    // As itself, with backup semantics so that a directory reparse point (a junction swapped
    // in at the leaf) opens too and is classified rather than refused by the system.
    let itself = {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            /// `SECURITY_IDENTIFICATION`, `FILE_FLAG_OPEN_REPARSE_POINT`,
            /// `FILE_FLAG_BACKUP_SEMANTICS`.
            const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
            const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            const BACKUP_SEMANTICS: u32 = 0x0200_0000;
            options.security_qos_flags(SECURITY_IDENTIFICATION);
            options.custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS);
        }
        options.open(path).map_err(|_| GrantedOpen::Io)?
    };
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        let Some((attributes, tag)) = windows::attribute_tag(itself.as_raw_handle()) else {
            return Err(GrantedOpen::Io);
        };
        if attributes & REPARSE_POINT == 0 {
            return Ok(itself);
        }
        if name_surrogate(tag) {
            return Err(GrantedOpen::Surrogate);
        }
        drop(itself);
        open_read(path, false).map_err(|_| GrantedOpen::Io)
    }
    #[cfg(not(windows))]
    {
        Ok(itself)
    }
}

/// Opens the file at `path` for reading with an identification-only security quality of
/// service (a server behind the path can never impersonate the app). With `as_itself` a
/// reparse point at the path is opened as itself, never followed
/// (`FILE_FLAG_OPEN_REPARSE_POINT`); the caller checks the handle's identity before it
/// reads.
pub fn open_read(path: &str, as_itself: bool) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        /// `SECURITY_IDENTIFICATION` (the standard library adds `SECURITY_SQOS_PRESENT`).
        const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
        /// `FILE_FLAG_OPEN_REPARSE_POINT`.
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.security_qos_flags(SECURITY_IDENTIFICATION);
        if as_itself {
            options.custom_flags(OPEN_REPARSE_POINT);
        }
    }
    #[cfg(not(windows))]
    let _ = as_itself;
    options.open(path)
}

/// A folder held open as itself for the duration of a write: while held it cannot be
/// renamed, moved or deleted, and a rename's source and destination are checked against it.
pub struct FolderPin {
    #[cfg(windows)]
    inner: windows::FolderPin,
}

/// Holds the folder at `path` (a verbatim path) open without following a link, provided it
/// is a plain directory (not a reparse point) with identity `expected` (same volume, index
/// and creation time), checked on the held handle.
pub fn pin_folder(path: &str, expected: Identity) -> Option<FolderPin> {
    let wide = wide_path(path)?;
    #[cfg(windows)]
    {
        windows::pin_folder(&wide, expected).map(|inner| FolderPin { inner })
    }
    #[cfg(not(windows))]
    {
        let _ = (wide, expected);
        None
    }
}

/// How [`rename_no_replace`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameOutcome {
    /// Renamed.
    Moved,
    /// The destination name exists (`ERROR_FILE_EXISTS`, `ERROR_ALREADY_EXISTS`): nothing
    /// was replaced.
    Exists,
    /// Refused before anything changed: a new name that is not one bare component, a source
    /// outside the pinned folder, a source that could not be opened for the rename or is no
    /// longer the expected single-link regular file, or the system denied the rename (not
    /// found, access denied, sharing or lock violation).
    Denied,
    /// Any other failure: the outcome cannot be confirmed.
    Unknown,
}

/// Renames the file at `source` (a verbatim path directly inside the pinned folder) to the
/// bare `name` in that same folder, without ever replacing an existing name, and only while
/// `source` is still the file with identity `expected` (same volume, index and creation
/// time, one link, not a directory or reparse point). The source's identity and its name
/// under the pinned folder are checked on the very handle that is renamed; the destination
/// path is the pinned folder's own path plus the bare name, and the renamed handle must end
/// up under the pinned folder's current name (else the outcome is [`RenameOutcome::Unknown`]).
pub fn rename_no_replace(
    pin: &FolderPin,
    source: &str,
    name: &str,
    expected: Identity,
) -> RenameOutcome {
    let Some(source) = wide_path(source) else {
        return RenameOutcome::Denied;
    };
    let name: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        windows::rename_in(&pin.inner, &source, &name, expected, false)
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, source, name, expected);
        RenameOutcome::Denied
    }
}

/// How [`create_in`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateOutcome {
    /// The name is taken (also by a link): nothing was created.
    Exists,
    /// Refused before anything existed, or a creation that was not the expected file was
    /// deleted again through its own handle.
    Denied,
    /// The outcome cannot be confirmed.
    Unknown,
}

/// A new file this host created inside a pinned folder and still holds: read, write and
/// delete access, shared for reading only, so while it is held nobody else can write,
/// rename or delete it. Dropped before [`PinnedFile::keep`] or a rename that may have
/// happened, it is deleted through its own handle (never by path).
pub struct PinnedFile {
    file: Option<std::fs::File>,
    identity: Identity,
    name: String,
    keep: bool,
}

impl PinnedFile {
    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// The open file (`None` only after [`PinnedFile::close`]).
    pub fn file(&mut self) -> Option<&mut std::fs::File> {
        self.file.as_mut()
    }

    /// Keeps the file: dropping it then only closes the handle.
    pub fn keep(&mut self) {
        self.keep = true;
    }

    /// Closes the handle (the file is kept or deleted as [`Drop`] decides).
    pub fn close(mut self) {
        self.release();
    }

    /// Deletes the file through its handle (unless it was kept) and closes it; whether the
    /// file is gone.
    pub fn discard(mut self) -> bool {
        !self.keep && self.release()
    }

    /// Closes the handle, deleting the file first unless it is kept; whether a delete that
    /// was due succeeded (`true` when none was due).
    fn release(&mut self) -> bool {
        let Some(file) = self.file.take() else {
            return true;
        };
        #[cfg(windows)]
        let deleted = self.keep || {
            use std::os::windows::io::AsRawHandle as _;
            windows::dispose(file.as_raw_handle())
        };
        #[cfg(not(windows))]
        let deleted = self.keep;
        drop(file);
        deleted
    }

    /// Renames this file, which must still be directly inside the pinned folder under the
    /// name it was created with, to the bare `name` there, replacing an existing file of that
    /// name (a save's replacement of its target). The checks of
    /// [`rename_no_replace`] run on this very handle. Once the rename may have happened the
    /// file is kept (it may be the target now). A read-only or busy target refuses
    /// (`Denied`): nothing was replaced.
    pub fn rename_replace(&mut self, pin: &FolderPin, name: &str) -> RenameOutcome {
        let Some(file) = self.file.as_ref() else {
            return RenameOutcome::Denied;
        };
        let name: Vec<u16> = name.encode_utf16().collect();
        let base: Vec<u16> = self.name.encode_utf16().collect();
        #[cfg(windows)]
        let outcome = {
            use std::os::windows::io::AsRawHandle as _;
            windows::rename_checked(
                &pin.inner,
                file.as_raw_handle(),
                &base,
                &name,
                self.identity,
                true,
            )
        };
        #[cfg(not(windows))]
        let outcome = {
            let _ = (pin, file, name, base);
            RenameOutcome::Denied
        };
        if !matches!(outcome, RenameOutcome::Denied | RenameOutcome::Exists) {
            self.keep = true;
        }
        outcome
    }
}

impl Drop for PinnedFile {
    fn drop(&mut self) {
        self.release();
    }
}

/// Creates the new file `name` (one bare component) inside the pinned folder, exclusively
/// (a link of that name counts as taken), and holds it as a [`PinnedFile`]. The created
/// handle must be a single-link regular file named `name` under the pinned folder's current
/// name; otherwise it is deleted again through its own handle ([`CreateOutcome::Denied`]).
pub fn create_in(pin: &FolderPin, name: &str) -> Result<PinnedFile, CreateOutcome> {
    let wide: Vec<u16> = name.encode_utf16().collect();
    #[cfg(windows)]
    {
        match windows::create_in(&pin.inner, &wide) {
            Ok((file, identity)) => Ok(PinnedFile {
                file: Some(file),
                identity,
                name: name.to_owned(),
                keep: false,
            }),
            Err(windows::CreateFailure::Exists) => Err(CreateOutcome::Exists),
            Err(windows::CreateFailure::Denied) => Err(CreateOutcome::Denied),
            Err(windows::CreateFailure::Unknown) => Err(CreateOutcome::Unknown),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pin, wide);
        Err(CreateOutcome::Denied)
    }
}

/// The UI thread's active window (the app window while the user works in it), the owner of
/// the restore consent. GPUI does not expose its window handle without a new dependency, so
/// the host captures this on the UI thread when the action starts.
pub fn active_window() -> Option<isize> {
    #[cfg(windows)]
    {
        windows::active_window()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The common item dialog (`IFileOpenDialog`) owned by `owner`: a folder (`folder`) or one
/// existing file of the `filter` type (`(name, pattern)`, e.g. `*.gpp`), with the window
/// `title` and the `ok` button label. Blocks until it closes: call it on a thread of its own
/// (it starts and ends that thread's COM apartment), never on the UI thread. The chosen
/// path, or `None` for cancel or a failure. Nothing is opened or read here.
pub fn pick(
    owner: Option<isize>,
    folder: bool,
    title: &str,
    ok: &str,
    filter: Option<(&str, &str)>,
) -> Option<String> {
    #[cfg(windows)]
    {
        let filter = filter.map(|(name, spec)| (wide_text(name), wide_text(spec)));
        windows::pick(
            owner,
            folder,
            &wide_text(title),
            &wide_text(ok),
            filter.as_ref().map(|(n, s)| (n.as_slice(), s.as_slice())),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, folder, title, ok, filter);
        None
    }
}

/// NUL-terminated UTF-16 dialog text (an interior NUL would end the text early; it is
/// dropped instead).
fn wide_text(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .filter(|&unit| unit != 0)
        .chain(std::iter::once(0))
        .collect()
}

/// A modal task dialog owned by `owner` (disabled while it shows) with the window `title`,
/// the main `instruction`, the `content`, and two buttons, `yes` and `no`, where `no` is the
/// default and Escape or closing answers it. Blocks until the dialog closes: call it on a
/// thread of its own, never on the UI thread. True only for `yes`.
pub fn confirm(
    owner: Option<isize>,
    title: &str,
    instruction: &str,
    content: &str,
    yes: &str,
    no: &str,
) -> bool {
    choose(owner, title, instruction, content, &[yes, no], 1, false) == Some(0)
}

/// A modal task dialog owned by `owner` with the window `title`, the main `instruction`,
/// the `content` and one button per label, `default` focused,
/// with the warning icon when `warning`, else the information
/// icon. Blocks until the dialog closes: call it on a thread of its own, never on the UI
/// thread. The pressed button's index; `None` for Escape, the close button or a failure
/// (the caller answers its `cancelId`).
pub fn choose(
    owner: Option<isize>,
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
        let labels: Vec<Vec<u16>> = labels.iter().map(|l| wide_text(l)).collect();
        windows::choose(
            owner,
            &wide_text(title),
            &wide_text(instruction),
            &wide_text(content),
            &labels,
            default,
            warning,
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (
            owner,
            wide_text(title),
            instruction,
            content,
            default,
            warning,
        );
        None
    }
}

/// The SHA-256 of `bytes` through Windows CNG (`BCryptOpenAlgorithmProvider(SHA256)`,
/// `BCryptHash`, `BCryptCloseAlgorithmProvider`): the confirmed fingerprint of a remembered
/// document's saved bytes. `None` off Windows, for an input of 4 GiB or more, or when CNG
/// refuses (the file is then simply not remembered).
pub fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    #[cfg(windows)]
    {
        windows::sha256(bytes)
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        None
    }
}

/// [`sha256`] as lowercase hex (`digest('hex')`).
pub fn sha256_hex(bytes: &[u8]) -> Option<String> {
    use std::fmt::Write as _;
    let digest = sha256(bytes)?;
    let mut text = String::with_capacity(64);
    for byte in digest {
        let _ = write!(text, "{byte:02x}");
    }
    Some(text)
}

/// True when the Windows display language is Portuguese.
pub fn portuguese_ui() -> bool {
    #[cfg(windows)]
    {
        windows::portuguese_ui()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The local wall-clock hour and minute of an instant (milliseconds since 1970 UTC), under
/// the current time-zone rules; `None` off Windows or when the instant cannot be converted.
pub fn local_hour_minute(epoch_ms: f64) -> Option<(u16, u16)> {
    #[cfg(windows)]
    {
        windows::local_hour_minute(epoch_ms)
    }
    #[cfg(not(windows))]
    {
        let _ = epoch_ms;
        None
    }
}

/// The local wall-clock date and time of an instant (milliseconds since 1970 UTC), under the
/// current time-zone rules; `None` off Windows or when the instant cannot be converted.
pub fn local_time(epoch_ms: f64) -> Option<geppio_core::workspace_tools::LocalTime> {
    #[cfg(windows)]
    {
        windows::local_time(epoch_ms)
    }
    #[cfg(not(windows))]
    {
        let _ = epoch_ms;
        None
    }
}

/// True when the OS asks applications to reduce motion.
pub fn reduced_motion() -> bool {
    #[cfg(windows)]
    {
        windows::reduced_motion()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

// ---- the terminal's pseudoconsole ------------------------------------------------------------

/// What a pseudoconsole start needs: an absolute application, its fixed arguments (quoted
/// here), the complete environment, the working directory and the initial size.
pub struct PtySpec<'a> {
    pub application: &'a str,
    pub arguments: &'a [&'a str],
    pub environment: &'a [(String, String)],
    pub directory: &'a str,
    pub cols: u16,
    pub rows: u16,
}

/// Why a pseudoconsole did not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtyError {
    /// The spec was refused before any call (a relative or quoted path, a NUL, an invalid
    /// environment name or size).
    Invalid,
    /// No pseudoconsole on this platform.
    #[cfg_attr(windows, allow(dead_code))]
    Unsupported,
    /// A system call failed with this code.
    Os(u32),
}

/// `text` as NUL-terminated UTF-16, or `None` when it holds a NUL.
fn wide_exact(text: &str) -> Option<Vec<u16>> {
    (!text.contains('\0')).then(|| text.encode_utf16().chain(std::iter::once(0)).collect())
}

/// The `CREATE_UNICODE_ENVIRONMENT` block: `name=value` strings sorted by name without regard
/// to case (the order Windows documents), the first of names that differ only in case kept
/// (compared as [`geppio_core::terminal::environment_key`]), and a final NUL. `None` for an
/// empty name, a name holding `=` anywhere (the hidden `=C:` drive variables included) or any
/// NUL.
fn environment_block(environment: &[(String, String)]) -> Option<Vec<u16>> {
    let mut entries: Vec<(Vec<u16>, &str, &str)> = Vec::with_capacity(environment.len());
    for (name, value) in environment {
        // The hidden per-drive `=C:` variables never reach the shell; nor does any name
        // holding `=`.
        if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
            return None;
        }
        // The same name comparison as the environment filter, so a replacement placed first
        // wins over any spelling that collides with it.
        let key: Vec<u16> = geppio_core::terminal::environment_key(name)
            .encode_utf16()
            .collect();
        if !entries.iter().any(|(k, _, _)| *k == key) {
            entries.push((key, name, value));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut block: Vec<u16> = Vec::new();
    for (_, name, value) in entries {
        block.extend(name.encode_utf16());
        block.push(u16::from(b'='));
        block.extend(value.encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Some(block)
}

/// The terminal's pseudoconsole and its shell (see the module documentation). Shared between
/// the UI and the threads that wait for the shell; dropping the last owner closes the
/// pseudoconsole and terminates a shell that is still running.
pub struct Pty {
    #[cfg(windows)]
    inner: windows::Pty,
}

/// The host's end of the output pipe: blocking reads, 0 once the pseudoconsole closed.
pub struct PtyReader(std::fs::File);

impl std::io::Read for PtyReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.0, buf)
    }
}

/// The host's end of the input pipe.
pub struct PtyWriter(std::fs::File);

impl std::io::Write for PtyWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        std::io::Write::write(&mut self.0, buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut self.0)
    }
}

impl Pty {
    /// Starts `spec.application` on a new pseudoconsole of `spec.cols` × `spec.rows`.
    pub fn spawn(spec: &PtySpec<'_>) -> Result<Self, PtyError> {
        use geppio_core::terminal::{absolute_drive_path, command_line, valid_size};
        if !absolute_drive_path(spec.application)
            || !absolute_drive_path(spec.directory)
            || !valid_size(spec.cols, spec.rows)
        {
            return Err(PtyError::Invalid);
        }
        let application = wide_exact(spec.application).ok_or(PtyError::Invalid)?;
        let directory = wide_exact(spec.directory).ok_or(PtyError::Invalid)?;
        let line = command_line(spec.application, spec.arguments).ok_or(PtyError::Invalid)?;
        let line = wide_exact(&line).ok_or(PtyError::Invalid)?;
        let block = environment_block(spec.environment).ok_or(PtyError::Invalid)?;
        #[cfg(windows)]
        {
            // Valid sizes are at most 500 × 200, inside COORD's range.
            windows::spawn(
                &application,
                line,
                &block,
                &directory,
                spec.cols as i16,
                spec.rows as i16,
            )
            .map(|inner| Self { inner })
            .map_err(PtyError::Os)
        }
        #[cfg(not(windows))]
        {
            let _ = (application, directory, line, block);
            Err(PtyError::Unsupported)
        }
    }

    /// The output reader (once).
    pub fn reader(&self) -> Option<PtyReader> {
        #[cfg(windows)]
        {
            self.inner.take_output().map(PtyReader)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The input writer (once).
    pub fn writer(&self) -> Option<PtyWriter> {
        #[cfg(windows)]
        {
            self.inner.take_input().map(PtyWriter)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Resizes the pseudoconsole while it is open; false for an invalid size or a refusal.
    pub fn resize(&self, cols: u16, rows: u16) -> bool {
        if !geppio_core::terminal::valid_size(cols, rows) {
            return false;
        }
        #[cfg(windows)]
        {
            self.inner.resize(cols as i16, rows as i16)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// The shell's exit code once it exited (never blocks).
    pub fn exit_code(&self) -> Option<i32> {
        #[cfg(windows)]
        {
            self.inner.wait(Some(0))
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Blocks until the shell exits; its exit code.
    pub fn wait(&self) -> Option<i32> {
        #[cfg(windows)]
        {
            self.inner.wait(None)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Closes the pseudoconsole (once), which ends its console clients; the host keeps
    /// reading until the output reports the end.
    pub fn release_console(&self) {
        #[cfg(windows)]
        self.inner.release_console();
    }

    /// Terminates the shell at once (`TerminateProcess`); false if it had already exited or
    /// the call failed. Never blocks.
    pub fn terminate(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.terminate()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Ends the session: closes the pseudoconsole, waits up to `bound` for the shell to exit
    /// and terminates it otherwise. The exit code, if the shell exited. Blocks for up to
    /// twice `bound` (and `ClosePseudoConsole` may wait for the output to drain): call it on
    /// a thread of its own, never on the UI thread.
    pub fn close(&self, bound: std::time::Duration) -> Option<i32> {
        #[cfg(windows)]
        {
            self.inner.release_console();
            let milliseconds = u32::try_from(bound.as_millis()).unwrap_or(u32::MAX - 1);
            if let Some(code) = self.inner.wait(Some(milliseconds)) {
                return Some(code);
            }
            self.inner.terminate();
            self.inner.wait(Some(milliseconds))
        }
        #[cfg(not(windows))]
        {
            let _ = bound;
            None
        }
    }
}

/// The Git process tree of one invocation: `Git\cmd\git.exe` is a launcher that runs the
/// real Git as its child, so stopping the launcher alone would leave that child working.
/// The launcher starts suspended (`CREATE_SUSPENDED`), joins a new job object, and only then
/// runs, so the child it starts is in the job too. A read's job also kills every member
/// when it is closed (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`); the index write's job does not,
/// so a write in flight is never cut off by the app closing (it is still ended explicitly at
/// its own bound).
///
/// The job is created with no name and default security; the only process handle used is
/// the one the standard library holds for the child. The suspended threads are found with a
/// `TH32CS_SNAPTHREAD` snapshot filtered by the child's process id and resumed with
/// `THREAD_SUSPEND_RESUME` handles; every handle is closed by its guard.
pub struct ProcessJob {
    #[cfg(windows)]
    job: job::Job,
}

impl ProcessJob {
    /// Ends every process of the tree (the deadline, a cancellation or the output cap);
    /// `false` when the system refused.
    pub fn terminate(&self) -> bool {
        #[cfg(windows)]
        {
            self.job.terminate()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

/// `CREATE_SUSPENDED`: the process the caller adopts with [`adopt_suspended`].
pub const CREATE_SUSPENDED: u32 = 0x0000_0004;

/// Puts `child` (started with [`CREATE_SUSPENDED`]) into a new job (killing its members when
/// closed if `kill_on_close`) and resumes it. `None` fails closed: the job could not be made
/// or assigned (the child is still suspended), or the child could not be resumed (the job
/// was ended); the caller kills the child and refuses the operation.
pub fn adopt_suspended(child: &std::process::Child, kill_on_close: bool) -> Option<ProcessJob> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        let job = job::Job::new(kill_on_close)?;
        if !job.assign(child.as_raw_handle()) {
            return None;
        }
        if !job::resume(child.id()) {
            job.terminate();
            return None;
        }
        Some(ProcessJob { job })
    }
    #[cfg(not(windows))]
    {
        let _ = (child, kill_on_close);
        None
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod job {
    use core::ffi::c_void;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const THREAD_SUSPEND_RESUME: u32 = 0x0002;
    /// `ResumeThread`'s failure value (`(DWORD)-1`).
    const RESUME_FAILED: u32 = u32::MAX;

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimit {
        per_process_user_time: i64,
        per_job_user_time: i64,
        flags: u32,
        minimum_working_set: usize,
        maximum_working_set: usize,
        active_processes: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimit {
        basic: BasicLimit,
        io: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ThreadEntry {
        size: u32,
        usage: u32,
        thread: u32,
        owner: u32,
        base_priority: i32,
        delta_priority: i32,
        flags: u32,
    }

    // The documented sizes of `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` (x64) and
    // `THREADENTRY32`, checked when the host compiles.
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(core::mem::size_of::<ExtendedLimit>() == 144);
    const _: () = assert!(core::mem::size_of::<ThreadEntry>() == 28);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            class: i32,
            info: *const c_void,
            size: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn TerminateJobObject(job: *mut c_void, code: u32) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
        fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
        fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
        fn OpenThread(access: u32, inherit: i32, thread: u32) -> *mut c_void;
        fn ResumeThread(thread: *mut c_void) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    /// A handle closed exactly once when dropped.
    struct Owned(*mut c_void);

    impl Owned {
        /// `None` for a null or `INVALID_HANDLE_VALUE` result.
        fn new(raw: *mut c_void) -> Option<Self> {
            (!raw.is_null() && raw as isize != -1).then_some(Self(raw))
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful call that returned it to us, and is
            // closed exactly once, here.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// A job object; with kill-on-close, closing it (drop) ends any member still running.
    pub struct Job(Owned);

    impl Job {
        pub fn new(kill_on_close: bool) -> Option<Self> {
            // SAFETY: null attributes and a null name create an anonymous job.
            let job =
                Owned::new(unsafe { CreateJobObjectW(core::ptr::null(), core::ptr::null()) })?;
            if !kill_on_close {
                return Some(Self(job));
            }
            let mut limit = ExtendedLimit::default();
            limit.basic.flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `limit` is a live, aligned local of the documented
            // `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` layout and its exact size is passed.
            let ok = unsafe {
                SetInformationJobObject(
                    job.0,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                    (&limit as *const ExtendedLimit).cast(),
                    core::mem::size_of::<ExtendedLimit>() as u32,
                )
            };
            (ok != 0).then_some(Self(job))
        }

        /// Puts the process `handle` (owned and kept open by the caller) into the job.
        pub fn assign(&self, process: *mut c_void) -> bool {
            // SAFETY: both handles are open for the duration of the call.
            unsafe { AssignProcessToJobObject(self.0.0, process) != 0 }
        }

        pub fn terminate(&self) -> bool {
            // SAFETY: the job handle is open; the exit code is a plain value.
            unsafe { TerminateJobObject(self.0.0, 1) != 0 }
        }
    }

    /// Resumes every thread of the process `id` (a suspended process has its main thread);
    /// `true` only when at least one was resumed and none failed.
    pub fn resume(id: u32) -> bool {
        // SAFETY: the flags select a thread snapshot; the process id is ignored for it.
        let Some(snapshot) = Owned::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })
        else {
            return false;
        };
        let mut entry = ThreadEntry {
            size: core::mem::size_of::<ThreadEntry>() as u32,
            ..ThreadEntry::default()
        };
        let (mut resumed, mut failed) = (0usize, false);
        // SAFETY: `entry` is a live, aligned `THREADENTRY32` whose `dwSize` is set.
        let mut more = unsafe { Thread32First(snapshot.0, &mut entry) } != 0;
        while more {
            if entry.owner == id {
                // SAFETY: a plain thread id; the handle is owned by the guard.
                match Owned::new(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.thread) }) {
                    Some(thread) => {
                        // SAFETY: the handle is open with the resume right.
                        if unsafe { ResumeThread(thread.0) } == RESUME_FAILED {
                            failed = true;
                        } else {
                            resumed += 1;
                        }
                    }
                    None => failed = true,
                }
            }
            // SAFETY: as for `Thread32First`.
            more = unsafe { Thread32Next(snapshot.0, &mut entry) } != 0;
        }
        resumed > 0 && !failed
    }
}

#[cfg(all(test, windows))]
mod job_tests {
    use super::*;
    use std::io::Read as _;

    fn suspended_ping() -> Option<std::process::Child> {
        use std::os::windows::process::CommandExt as _;
        std::process::Command::new("cmd")
            .args(["/c", "ping -n 30 127.0.0.1"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000 | CREATE_SUSPENDED)
            .spawn()
            .ok()
    }

    /// Ending the job ends the whole tree: a grandchild holding the output pipe goes too,
    /// so the pipe closes, which killing the direct child alone would not do. This holds
    /// for the write's job too (without kill-on-close it is only ended explicitly).
    #[test]
    fn terminating_the_job_ends_the_grandchild() {
        for kill_on_close in [true, false] {
            let Some(mut child) = suspended_ping() else {
                return;
            };
            let job = adopt_suspended(&child, kill_on_close).expect("a job for the tree");
            let mut stdout = child.stdout.take().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut sink = Vec::new();
                let _ = stdout.read_to_end(&mut sink);
                let _ = sender.send(());
            });
            assert!(job.terminate());
            let _ = child.wait();
            assert!(
                receiver
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .is_ok(),
                "the pipe closed: no member of the tree survived ({kill_on_close})"
            );
        }
    }
}

#[cfg(all(test, windows))]
mod sha256_tests {
    use super::{sha256, sha256_hex};

    /// FIPS 180-4 / NIST CSRC example values, and agreement with the project-owned
    /// implementation (`geppio_core::digest`) on every block-boundary length.
    #[test]
    fn cng_sha256_matches_the_standard_vectors() {
        let vectors: [(&[u8], &str); 3] = [
            (
                b"",
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"abc",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
        ];
        for (input, expected) in vectors {
            assert_eq!(sha256_hex(input).as_deref(), Some(expected));
        }
        let million = vec![b'a'; 1_000_000];
        assert_eq!(
            sha256_hex(&million).as_deref(),
            Some("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
        );
        let bytes: Vec<u8> = (0..300u32).map(|i| (i * 7 + 3) as u8).collect();
        for length in [1, 55, 56, 63, 64, 65, 119, 120, 128, 300] {
            let slice = &bytes[..length];
            assert_eq!(
                sha256(slice),
                Some(geppio_core::digest::sha256(slice)),
                "length {length}"
            );
        }
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    #[test]
    fn wide_paths_end_in_nul_and_refuse_interior_nuls() {
        assert_eq!(wide_path("C:\\a"), Some("C:\\a\0".encode_utf16().collect()));
        assert_eq!(wide_path("C:\\a\0b"), None);
        let long = format!("C:\\{}", "a".repeat(300));
        let wide = wide_path(&long).unwrap();
        assert!(wide.starts_with(&r"\\?\C:\".encode_utf16().collect::<Vec<_>>()));
        assert_eq!(wide.last(), Some(&0));
        // Verbatim input is kept as it is, long or short.
        let verbatim = format!(r"\\?\{long}");
        let wide = wide_path(&verbatim).unwrap();
        assert_eq!(wide.len(), verbatim.encode_utf16().count() + 1);
        assert!(!wide.starts_with(&r"\\?\\\?\".encode_utf16().collect::<Vec<_>>()));
        assert_eq!(
            wide_path(r"\\?\C:\a"),
            Some("\\\\?\\C:\\a\0".encode_utf16().collect())
        );
    }

    #[cfg(windows)]
    #[test]
    fn identity_is_stable_and_missing_objects_have_none() {
        let dir = std::env::temp_dir();
        let dir = dir.to_str().expect("temp path").trim_end_matches('\\');
        let a = file_identity(dir).expect("temp identity");
        assert_eq!(file_identity(dir), Some(a));
        assert!(a.links >= 1);
        let missing = format!("{dir}\\geppio-identity-missing-7f3a");
        assert_eq!(file_identity(&missing), None);
    }

    /// A disposable folder under the canonical temp folder. A junction made inside is
    /// unlinked with `rmdir` (never a recursive delete through it) before the folder itself
    /// is removed; if one cannot be unlinked, everything is left in place.
    #[cfg(windows)]
    struct Scratch {
        root: std::path::PathBuf,
        junctions: Vec<std::path::PathBuf>,
    }

    #[cfg(windows)]
    impl Scratch {
        fn new(tag: &str) -> Self {
            let unique = format!(
                "geppio-platform-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let root = std::fs::canonicalize(std::env::temp_dir())
                .expect("temp")
                .join(unique);
            std::fs::create_dir(&root).expect("scratch");
            Self {
                root,
                junctions: Vec::new(),
            }
        }
        /// The verbatim spelling of a child (canonical paths already carry the prefix).
        fn path(&self, name: &str) -> String {
            self.root.join(name).to_str().expect("unicode").to_owned()
        }
        /// `mklink /J link target`, both relative to the scratch folder.
        fn junction(&mut self, link: &str, target: &str) -> bool {
            let plain = |p: std::path::PathBuf| {
                let text = p.to_str().expect("unicode").to_owned();
                text.strip_prefix(r"\\?\")
                    .map(str::to_owned)
                    .unwrap_or(text)
            };
            let (link, target) = (self.root.join(link), self.root.join(target));
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(plain(link.clone()))
                .arg(plain(target))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if made {
                self.junctions.push(link);
            }
            made
        }
    }

    #[cfg(windows)]
    impl Drop for Scratch {
        fn drop(&mut self) {
            for link in self.junctions.drain(..) {
                let text = link.to_str().unwrap_or_default();
                let plain = text.strip_prefix(r"\\?\").unwrap_or(text).to_owned();
                let _ = std::process::Command::new("cmd")
                    .args(["/c", "rmdir"])
                    .arg(plain)
                    .status();
                if std::fs::symlink_metadata(&link).is_ok() {
                    // The junction is still there: leave everything rather than recurse.
                    return;
                }
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[cfg(windows)]
    #[test]
    fn renames_never_replace_and_check_the_identity_on_the_handle() {
        let scratch = Scratch::new("rename");
        let folder = scratch.root.to_str().expect("unicode").to_owned();
        let (a, b, c) = (
            scratch.path("a.txt"),
            scratch.path("b.txt"),
            scratch.path("c.txt"),
        );
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let file = std::fs::File::open(&a).unwrap();
        let id = handle_identity(&file).expect("handle identity");
        let stamp = handle_stamp(&file).expect("handle stamp");
        drop(file);
        assert_eq!(file_identity(&a), Some(id));
        assert_eq!(file_stamp(&a), Some(stamp));
        let pin = pin_folder(&folder, file_identity(&folder).unwrap()).expect("pin");
        // An existing destination is never replaced, in any case.
        assert_eq!(
            rename_no_replace(&pin, &a, "b.txt", id),
            RenameOutcome::Exists
        );
        assert_eq!(
            rename_no_replace(&pin, &a, "B.TXT", id),
            RenameOutcome::Exists
        );
        assert_eq!(std::fs::read(&b).unwrap(), b"b");
        // Another file's identity is refused before anything changes.
        let other = file_identity(&b).unwrap();
        assert_eq!(
            rename_no_replace(&pin, &a, "c.txt", other),
            RenameOutcome::Denied
        );
        assert!(std::fs::symlink_metadata(&c).is_err());
        // The new name is one bare component.
        for name in [
            "",
            ".",
            "..",
            r"sub\x.txt",
            "sub/x.txt",
            "x:stream",
            r"..\x.txt",
        ] {
            assert_eq!(
                rename_no_replace(&pin, &a, name, id),
                RenameOutcome::Denied,
                "{name}"
            );
        }
        assert_eq!(
            rename_no_replace(&pin, &a, "c.txt", id),
            RenameOutcome::Moved
        );
        assert!(std::fs::symlink_metadata(&a).is_err());
        assert_eq!(file_identity(&c), Some(id));
        assert_eq!(
            rename_no_replace(&pin, &a, "d.txt", id),
            RenameOutcome::Denied
        );
        // A hard-linked file is not renamed.
        let link = scratch.path("link.txt");
        if std::fs::hard_link(&c, &link).is_ok() {
            let linked = file_identity(&c).unwrap();
            assert_eq!(linked.links, 2);
            assert_eq!(
                rename_no_replace(&pin, &c, "d.txt", linked),
                RenameOutcome::Denied
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn pinned_files_are_exclusive_held_and_deleted_through_their_handle() {
        use std::io::Write as _;
        let scratch = Scratch::new("pinned");
        let folder = scratch.root.to_str().expect("unicode").to_owned();
        let target = scratch.path("alvo.txt");
        std::fs::write(&target, b"antigo").unwrap();
        let pin = pin_folder(&folder, file_identity(&folder).unwrap()).expect("pin");
        // An existing name is never opened; a name that is not one bare component refuses.
        assert_eq!(
            create_in(&pin, "alvo.txt").err(),
            Some(CreateOutcome::Exists)
        );
        for name in ["", "..", r"sub\x.tmp", "x:stream"] {
            assert_eq!(
                create_in(&pin, name).err(),
                Some(CreateOutcome::Denied),
                "{name}"
            );
        }
        // Dropped before it is kept: deleted through its handle.
        let temporary = scratch.path("t1.tmp");
        let mut staged = create_in(&pin, "t1.tmp").expect("create");
        staged.file().unwrap().write_all(b"novo").unwrap();
        assert_eq!(staged.identity().links, 1);
        // While held, nobody else can write, rename or delete it.
        assert!(
            std::fs::OpenOptions::new()
                .write(true)
                .open(&temporary)
                .is_err()
        );
        assert!(std::fs::rename(&temporary, scratch.path("t2.tmp")).is_err());
        assert_eq!(std::fs::read(&temporary).unwrap(), b"novo");
        drop(staged);
        assert!(std::fs::symlink_metadata(&temporary).is_err());
        // Renamed over the target through its own handle: the target is replaced and kept.
        let mut staged = create_in(&pin, "t3.tmp").expect("create");
        staged.file().unwrap().write_all(b"novo").unwrap();
        let identity = staged.identity();
        assert_eq!(
            staged.rename_replace(&pin, "alvo.txt"),
            RenameOutcome::Moved
        );
        staged.close();
        assert_eq!(std::fs::read(&target).unwrap(), b"novo");
        assert_eq!(file_identity(&target), Some(identity));
        assert!(std::fs::symlink_metadata(scratch.path("t3.tmp")).is_err());
        // A read-only target refuses; the temporary is then deleted when dropped.
        let mut permissions = std::fs::metadata(&target).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&target, permissions.clone()).unwrap();
        let mut staged = create_in(&pin, "t4.tmp").expect("create");
        assert_eq!(
            staged.rename_replace(&pin, "alvo.txt"),
            RenameOutcome::Denied
        );
        drop(staged);
        assert!(std::fs::symlink_metadata(scratch.path("t4.tmp")).is_err());
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&target, permissions).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"novo");
        // A kept file stays.
        let mut kept = create_in(&pin, "novo.md").expect("create");
        kept.keep();
        kept.close();
        assert!(std::fs::symlink_metadata(scratch.path("novo.md")).is_ok());
    }

    /// The rename lands in the pinned folder; a source outside it is refused; a folder
    /// swapped for a junction (or another folder) behind the same path is never pinned.
    #[cfg(windows)]
    #[test]
    fn renames_resolve_against_the_verified_parent_only() {
        let mut scratch = Scratch::new("parent");
        let (real, other) = (scratch.path("real"), scratch.path("other"));
        std::fs::create_dir(&real).unwrap();
        std::fs::create_dir(&other).unwrap();
        let (a, outside) = (scratch.path(r"real\a.txt"), scratch.path(r"other\o.txt"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&outside, b"o").unwrap();
        let (real_id, a_id) = (file_identity(&real).unwrap(), file_identity(&a).unwrap());
        let outside_id = file_identity(&outside).unwrap();
        let pin = pin_folder(&real, real_id).expect("pin");
        // A pinned folder cannot be renamed away meanwhile.
        assert!(std::fs::rename(&real, scratch.path("moved")).is_err());
        assert_eq!(
            rename_no_replace(&pin, &outside, "x.txt", outside_id),
            RenameOutcome::Denied
        );
        assert_eq!(
            rename_no_replace(&pin, &a, "b.txt", a_id),
            RenameOutcome::Moved
        );
        assert_eq!(
            std::fs::read(scratch.path(r"real\b.txt")).ok(),
            Some(b"a".to_vec())
        );
        assert!(std::fs::symlink_metadata(scratch.path(r"other\b.txt")).is_err());
        drop(pin);
        // Another identity at the path is refused.
        assert!(pin_folder(&other, real_id).is_none());
        // The folder swapped for a junction to another folder.
        std::fs::rename(&real, scratch.path("real-old")).unwrap();
        if scratch.junction("real", "other") {
            assert!(pin_folder(&real, real_id).is_none());
            let other_id = file_identity(&other).unwrap();
            assert!(pin_folder(&real, other_id).is_none());
        }
    }
}

#[cfg(test)]
mod pty_tests {
    use super::*;

    /// The test process's environment without the hidden `=C:` drive variables, which the
    /// block refuses (the host filters them with the rest of its environment).
    #[cfg(windows)]
    fn host_environment() -> Vec<(String, String)> {
        std::env::vars()
            .filter(|(k, _)| !k.starts_with('='))
            .collect()
    }

    #[test]
    fn environment_blocks_are_sorted_deduplicated_and_checked() {
        let env = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let block = environment_block(&env(&[("b", "2"), ("A", "1"), ("B", "3")])).unwrap();
        let text = String::from_utf16(&block).unwrap();
        assert_eq!(text, "A=1\0b=2\0\0");
        assert_eq!(environment_block(&[]).unwrap(), vec![0, 0]);
        // The hidden drive variables and any other name holding `=` are refused.
        for bad in [
            ("", "x"),
            ("A=B", "x"),
            ("=C:", r"C:\x"),
            ("=", "x"),
            ("A\0", "x"),
            ("A", "x\0"),
        ] {
            assert_eq!(environment_block(&env(&[bad])), None, "{bad:?}");
        }
        // A replacement placed first wins over a Unicode case collision.
        let block = environment_block(&env(&[
            ("PSModulePath", "safe"),
            ("PſModulePath", "project"),
        ]))
        .unwrap();
        assert_eq!(String::from_utf16(&block).unwrap(), "PSModulePath=safe\0\0");
        assert_eq!(wide_exact("a"), Some(vec![97, 0]));
        assert_eq!(wide_exact("a\0"), None);
    }

    #[test]
    fn invalid_specs_are_refused_before_any_call() {
        let environment = vec![("A".to_owned(), "1".to_owned())];
        let spec = |application, directory, cols, rows| PtySpec {
            application,
            arguments: &[],
            environment: &environment,
            directory,
            cols,
            rows,
        };
        for (application, directory, cols, rows) in [
            ("cmd.exe", r"C:\", 80, 24),
            (r"C:\Windows\System32\cmd.exe", "relative", 80, 24),
            (r"C:\Windows\System32\cmd.exe", r"C:\", 1, 24),
            (r"C:\Windows\System32\cmd.exe", r"C:\", 80, 201),
            (r#"C:\a"b.exe"#, r"C:\", 80, 24),
        ] {
            assert!(matches!(
                Pty::spawn(&spec(application, directory, cols, rows)),
                Err(PtyError::Invalid)
            ));
        }
    }

    /// `cmd.exe /c echo geppio` through the pseudoconsole: the output carries "geppio" and
    /// the exit code is 0.
    #[cfg(windows)]
    #[test]
    fn a_command_runs_through_the_pseudoconsole() {
        use std::io::Read as _;
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        let cmd = format!(r"{}\System32\cmd.exe", root.trim_end_matches('\\'));
        let environment = host_environment();
        let directory = std::env::temp_dir();
        let directory = directory
            .to_str()
            .unwrap()
            .trim_end_matches('\\')
            .to_owned();
        let pty = Pty::spawn(&PtySpec {
            application: &cmd,
            arguments: &["/d", "/c", "echo geppio"],
            environment: &environment,
            directory: &directory,
            cols: 80,
            rows: 24,
        })
        .expect("spawn");
        let mut reader = pty.reader().expect("reader");
        assert!(pty.reader().is_none(), "the reader is handed out once");
        let read = std::thread::spawn(move || {
            let mut out = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
            }
            out
        });
        assert_eq!(pty.wait(), Some(0));
        assert_eq!(pty.exit_code(), Some(0));
        pty.release_console();
        let out = String::from_utf8_lossy(&read.join().unwrap()).into_owned();
        assert!(out.contains("geppio"), "{out:?}");
        // Closing an ended session is harmless.
        assert_eq!(pty.close(std::time::Duration::from_millis(100)), Some(0));
    }

    /// A shell that keeps running ends when the session closes.
    #[cfg(windows)]
    #[test]
    fn closing_ends_a_running_shell() {
        use std::io::{Read as _, Write as _};
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        let cmd = format!(r"{}\System32\cmd.exe", root.trim_end_matches('\\'));
        let environment = host_environment();
        let directory = std::env::temp_dir();
        let directory = directory
            .to_str()
            .unwrap()
            .trim_end_matches('\\')
            .to_owned();
        let pty = Pty::spawn(&PtySpec {
            application: &cmd,
            arguments: &["/d", "/k"],
            environment: &environment,
            directory: &directory,
            cols: 40,
            rows: 5,
        })
        .expect("spawn");
        let mut reader = pty.reader().unwrap();
        let read = std::thread::spawn(move || {
            let mut out = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
            }
            out
        });
        let mut writer = pty.writer().unwrap();
        writer.write_all(b"echo typed\r").unwrap();
        assert!(pty.resize(60, 10));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(pty.exit_code(), None, "still running");
        let code = pty.close(std::time::Duration::from_secs(3));
        assert!(code.is_some(), "the shell ended");
        drop(writer);
        let out = String::from_utf8_lossy(&read.join().unwrap()).into_owned();
        assert!(out.contains("typed"), "{out:?}");
    }

    /// Ctrl+C (`\x03`, "Interromper") interrupts the running command, whatever process
    /// group launched the host, and the shell takes input again.
    #[cfg(windows)]
    #[test]
    fn ctrl_c_interrupts_the_running_command() {
        use std::io::{Read as _, Write as _};
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        let cmd = format!(r"{}\System32\cmd.exe", root.trim_end_matches('\\'));
        let environment = host_environment();
        let directory = std::env::temp_dir();
        let directory = directory
            .to_str()
            .unwrap()
            .trim_end_matches('\\')
            .to_owned();
        let pty = Pty::spawn(&PtySpec {
            application: &cmd,
            arguments: &["/d", "/k"],
            environment: &environment,
            directory: &directory,
            cols: 80,
            rows: 25,
        })
        .expect("spawn");
        let mut reader = pty.reader().unwrap();
        let read = std::thread::spawn(move || {
            let mut out = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
            }
            out
        });
        let mut writer = pty.writer().unwrap();
        writer.write_all(b"ping -n 30 127.0.0.1\r").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        writer.write_all(b"\x03").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1000));
        writer.write_all(b"echo after-interrupt\r").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(800));
        pty.close(std::time::Duration::from_secs(2));
        drop(writer);
        let out = String::from_utf8_lossy(&read.join().unwrap()).into_owned();
        assert!(out.contains("^C"), "{out:?}");
        // The command line and its output: the shell read input again.
        assert!(out.matches("after-interrupt").count() >= 2, "{out:?}");
    }
}
