//! Starting a process: `CreateProcessW` with an absolute application name, the command line
//! quoted from fixed arguments, an explicit environment block (`CREATE_UNICODE_ENVIRONMENT`,
//! never inherited implicitly), an explicit working folder and a `STARTUPINFOEXW` whose
//! attribute list states exactly what the process receives. It starts suspended; a process
//! tied to a job joins it and only then runs, so every process it starts is a member too, and
//! a process that cannot join is terminated before it ever ran.
//!
//! Handles: with piped standard streams, the three pipe ends are the only handles the process
//! inherits (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), so neither the application's own standard
//! streams nor any other inheritable handle it holds reach the child. With a pseudoconsole
//! nothing is inherited at all (`bInheritHandles` is false), and null standard handles keep
//! the application's own from reaching it.
use core::ffi::c_void;
use core::marker::PhantomData;
use std::os::windows::io::{
    AsHandle as _, AsRawHandle as _, BorrowedHandle, FromRawHandle as _, OwnedHandle, RawHandle,
};

use super::ProcessError;
use super::command::Prepared;
use super::job::{Job, TERMINATED};
use crate::os::last_error;
use crate::pty::windows::Console;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreatePipe(
        read: *mut *mut c_void,
        write: *mut *mut c_void,
        attributes: *const c_void,
        size: u32,
    ) -> i32;
    fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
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
    fn ResumeThread(thread: *mut c_void) -> u32;
    fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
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

const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
/// A console program gets a console without a window.
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
const HANDLE_FLAG_INHERIT: u32 = 0x1;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x102;
const INFINITE: u32 = u32::MAX;
/// `ResumeThread`'s failure value (`(DWORD)-1`).
const RESUME_FAILED: u32 = u32::MAX;

/// An anonymous pipe, `(read end, write end)`; neither end is inheritable.
pub(crate) fn pipe() -> Result<(OwnedHandle, OwnedHandle), u32> {
    let (mut read, mut write) = (core::ptr::null_mut(), core::ptr::null_mut());
    // SAFETY: both out-pointers are live locals; null security attributes make both ends
    // non-inheritable, and the size 0 asks for the default buffer.
    let ok = unsafe { CreatePipe(&mut read, &mut write, core::ptr::null(), 0) } != 0;
    if !ok {
        return Err(last_error());
    }
    // SAFETY: on success both values are new open handles the call returned to this function,
    // which nothing else owns; each `OwnedHandle` closes its own once.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

/// Lets a child that lists `handle` inherit it.
pub(crate) fn inheritable(handle: BorrowedHandle<'_>) -> Result<(), u32> {
    // SAFETY: the borrowed handle is open; the call changes only its inherit flag.
    let ok = unsafe {
        SetHandleInformation(
            handle.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    } != 0;
    if ok { Ok(()) } else { Err(last_error()) }
}

/// A one-entry process attribute list, deleted when dropped. Its entry refers to values
/// borrowed for `'a`, which therefore outlive the list.
struct Attributes<'a> {
    buffer: Vec<u64>,
    ready: bool,
    /// The handle list's values: the system keeps a pointer to them while the list lives.
    handles: Box<[RawHandle]>,
    borrowed: PhantomData<BorrowedHandle<'a>>,
}

impl<'a> Attributes<'a> {
    /// An initialized, empty list with room for one attribute.
    fn empty() -> Result<Self, u32> {
        let mut size = 0usize;
        // SAFETY: a null list with a live `size` asks for the size only; the call fails with
        // ERROR_INSUFFICIENT_BUFFER after writing it.
        unsafe { InitializeProcThreadAttributeList(core::ptr::null_mut(), 1, 0, &mut size) };
        if size == 0 {
            return Err(last_error());
        }
        let mut list = Self {
            buffer: vec![0u64; size.div_ceil(8)],
            ready: false,
            handles: Box::new([]),
            borrowed: PhantomData,
        };
        // SAFETY: `buffer` is a live, 8-byte aligned allocation of at least `size` bytes for
        // one attribute, as the first call reported.
        let ok = unsafe { InitializeProcThreadAttributeList(list.pointer(), 1, 0, &mut size) } != 0;
        if !ok {
            return Err(last_error());
        }
        list.ready = true;
        Ok(list)
    }

    /// The list naming `handles` as the only handles the child inherits.
    fn inherit_only(handles: &[BorrowedHandle<'a>]) -> Result<Self, u32> {
        let mut list = Self::empty()?;
        list.handles = handles.iter().map(|h| h.as_raw_handle()).collect();
        let value: *const c_void = list.handles.as_ptr().cast();
        let size = core::mem::size_of_val(&*list.handles);
        // SAFETY: `value` points to the list's own boxed handle values, which stay in place
        // until the list is dropped; the handles themselves are borrowed for `'a`, which
        // outlives the list.
        unsafe { list.update(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, value, size) }?;
        Ok(list)
    }

    /// The list attaching the child to `console`.
    fn pseudoconsole(console: &'a Console) -> Result<Self, u32> {
        let mut list = Self::empty()?;
        // SAFETY: for this attribute the value is the pseudoconsole handle itself and the size
        // a pointer's; the console is borrowed for `'a`, so it stays open while the list lives.
        unsafe {
            list.update(
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                console.raw(),
                core::mem::size_of::<*mut c_void>(),
            )
        }?;
        Ok(list)
    }

    /// Sets the list's one attribute.
    ///
    /// # Safety
    ///
    /// `value` (or, for an attribute whose value is a handle, the handle it is) must stay
    /// valid until the list is dropped, and `size` must be its documented size.
    unsafe fn update(
        &mut self,
        attribute: usize,
        value: *const c_void,
        size: usize,
    ) -> Result<(), u32> {
        // SAFETY: the list was initialized for one attribute; the caller guarantees `value`
        // and `size`; the previous-value and return-size outputs are null.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                self.pointer(),
                0,
                attribute,
                value,
                size,
                core::ptr::null_mut(),
                core::ptr::null(),
            )
        } != 0;
        if ok { Ok(()) } else { Err(last_error()) }
    }

    fn pointer(&mut self) -> *mut c_void {
        self.buffer.as_mut_ptr().cast()
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        if self.ready {
            // SAFETY: the list was initialized by `InitializeProcThreadAttributeList` in this
            // buffer, which is still live, and is deleted exactly once, here.
            unsafe { DeleteProcThreadAttributeList(self.pointer()) };
        }
    }
}

/// What a process starts with besides its command line and environment.
pub(crate) enum Startup<'a> {
    /// Its standard input, output and error: the only handles it inherits.
    Streams([BorrowedHandle<'a>; 3]),
    /// A pseudoconsole; it inherits no handle at all.
    PseudoConsole(&'a Console),
}

/// A process started suspended: it has not run any code yet. Unless it was resumed and handed
/// to its owner, dropping it terminates it, so no path leaves a suspended process behind.
pub(crate) struct Suspended {
    /// `None` once handed to its owner (or terminated after a failure).
    process: Option<OwnedHandle>,
    thread: OwnedHandle,
}

/// Starts `prepared` suspended, with `startup` and the creation `flags` besides those this
/// function sets.
pub(crate) fn start_suspended(
    prepared: Prepared,
    startup: Startup<'_>,
    flags: u32,
) -> Result<Suspended, u32> {
    let Prepared {
        application,
        command_line,
        environment,
        directory,
    } = prepared;
    let (mut attributes, inherit, streams) = match startup {
        Startup::Streams(streams) => (
            Attributes::inherit_only(&streams)?,
            true,
            streams.map(|h| h.as_raw_handle()),
        ),
        Startup::PseudoConsole(console) => (
            Attributes::pseudoconsole(console)?,
            false,
            [core::ptr::null_mut(); 3],
        ),
    };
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
            std_input: streams[0],
            std_output: streams[1],
            std_error: streams[2],
        },
        attributes: attributes.pointer(),
    };
    let mut information = ProcessInformation {
        process: core::ptr::null_mut(),
        thread: core::ptr::null_mut(),
        process_id: 0,
        thread_id: 0,
    };
    let mut line = command_line.into_buffer();
    // SAFETY: the application name, working folder and environment block are live,
    // NUL-terminated UTF-16 buffers (the block ends with two NULs; their types guarantee it)
    // and `line` is a live, mutable NUL-terminated buffer the call may modify; no security
    // attributes are passed; handles are inherited only with the handle list, whose handles
    // and the standard handles are open for the call; the startup pointer is derived from the
    // whole live `STARTUPINFOEXW` (its first member is the `STARTUPINFOW`, its `cb` and
    // EXTENDED_STARTUPINFO_PRESENT announce the extended size), whose attribute list stays
    // initialized for the call; `information` is a live local the call fills.
    let ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            i32::from(inherit),
            flags | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
            environment.as_ptr().cast(),
            directory.as_ptr(),
            (&startup as *const StartupInfoExW).cast(),
            &mut information,
        )
    } != 0;
    // The failure's code, read before anything else can change it.
    let error = if ok { 0 } else { last_error() };
    drop(attributes);
    if !ok {
        return Err(error);
    }
    // SAFETY: on success both handles in `information` are new open handles the call returned
    // to this function, which nothing else owns; each `OwnedHandle` closes its own once.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(information.process),
            OwnedHandle::from_raw_handle(information.thread),
        )
    };
    Ok(Suspended {
        process: Some(process),
        thread,
    })
}

impl Suspended {
    /// Puts the process into `job`, then lets it run. A process that cannot join is
    /// terminated before it ran; one that cannot be resumed is ended with the job.
    pub(crate) fn run_in(mut self, job: &Job) -> Result<OwnedHandle, ProcessError> {
        let assigned = match &self.process {
            Some(process) => job.assign(process.as_handle()),
            None => Err(0),
        };
        if let Err(code) = assigned {
            return Err(self.abandon(code));
        }
        self.resume().inspect_err(|_| {
            // The process never ran; ending the job ends anything else that joined it.
            let _ = job.terminate();
        })
    }

    /// Lets the process run without a job: what it starts is not tracked. One that cannot be
    /// resumed is terminated before it ran.
    pub(crate) fn run(self) -> Result<OwnedHandle, ProcessError> {
        self.resume()
    }

    /// Resumes the primary thread and hands the process over; on failure the process is
    /// terminated.
    fn resume(mut self) -> Result<OwnedHandle, ProcessError> {
        // SAFETY: the primary thread's handle is open with full access, as `CreateProcessW`
        // returns it.
        let resumed = unsafe { ResumeThread(self.thread.as_raw_handle()) } != RESUME_FAILED;
        if !resumed {
            let code = last_error();
            return Err(self.abandon(code));
        }
        self.process.take().ok_or(ProcessError::Os(0))
    }

    /// Terminates the process, which never ran, after a failure with `code`: the error says
    /// whether it could be terminated.
    fn abandon(&mut self, code: u32) -> ProcessError {
        match self.process.take() {
            Some(process) if !terminate(process.as_handle()) => ProcessError::Stranded(code),
            _ => ProcessError::Os(code),
        }
    }

    /// The process, while it is still held here.
    #[cfg(test)]
    pub(crate) fn process(&self) -> Option<BorrowedHandle<'_>> {
        self.process.as_ref().map(|process| process.as_handle())
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        if let Some(process) = self.process.take() {
            terminate(process.as_handle());
        }
    }
}

/// Waits up to `milliseconds` (without a limit for `None`) for `process` to exit: its exit
/// code once it has (an NTSTATUS code reads negative), `Ok(None)` while it still runs.
pub(crate) fn wait(
    process: BorrowedHandle<'_>,
    milliseconds: Option<u32>,
) -> Result<Option<i32>, u32> {
    // SAFETY: the borrowed process handle is open for the call.
    let waited =
        unsafe { WaitForSingleObject(process.as_raw_handle(), milliseconds.unwrap_or(INFINITE)) };
    match waited {
        WAIT_OBJECT_0 => {}
        WAIT_TIMEOUT => return Ok(None),
        _ => return Err(last_error()),
    }
    let mut code = 0u32;
    // SAFETY: the borrowed process handle is open and `code` is a live local the call fills.
    let ok = unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } != 0;
    if ok {
        Ok(Some(code as i32))
    } else {
        Err(last_error())
    }
}

/// Terminates `process` with [`TERMINATED`]; false when it had already exited or the system
/// refused.
pub(crate) fn terminate(process: BorrowedHandle<'_>) -> bool {
    // SAFETY: the borrowed process handle is open; terminating a process that already exited
    // fails harmlessly.
    unsafe { TerminateProcess(process.as_raw_handle(), TERMINATED) != 0 }
}
