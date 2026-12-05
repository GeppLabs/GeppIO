//! The Windows backend of [`super`]: kernel32's pseudoconsole only (no `conpty.dll` and nothing
//! from the executable's folder is loaded). Two anonymous pipes, the pseudoconsole on their far
//! ends (`CreatePseudoConsole`, whose copies of those ends are closed at once), and the shell
//! started by [`crate::process`]'s start with the pseudoconsole attribute: no inherited handle
//! and null standard handles. A shell tied to its owner runs only once it joined a job that
//! ends it and its descendants when closed (a descendant may still leave the job explicitly,
//! as the system allows a job to permit, so a program that starts that way keeps working); an
//! untied shell runs without a job, and its descendants are not tracked. Before the start,
//! `SetConsoleCtrlHandler(NULL, FALSE)` clears an "ignore Ctrl+C" attribute this console-less
//! process may have inherited from its launcher, so the shell's Ctrl+C works.
//!
//! Every handle is owned and closed exactly once; the pseudoconsole closes once
//! (`ClosePseudoConsole`), outside its lock, while the application keeps reading the output
//! pipe.
use core::ffi::c_void;
use std::fs::File;
use std::os::windows::io::{AsHandle as _, AsRawHandle as _, OwnedHandle};
use std::sync::Mutex;

use crate::process::job::{BREAKAWAY_OK, Job, KILL_ON_CLOSE};
use crate::process::spawn::{self, Startup, pipe, start_suspended};
use crate::process::{Prepared, ProcessError};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreatePseudoConsole(
        size: Coord,
        input: *mut c_void,
        output: *mut c_void,
        flags: u32,
        console: *mut *mut c_void,
    ) -> i32;
    fn ResizePseudoConsole(console: *mut c_void, size: Coord) -> i32;
    fn ClosePseudoConsole(console: *mut c_void);
    fn SetConsoleCtrlHandler(handler: *const c_void, add: i32) -> i32;
}

/// `COORD`, passed by value.
#[repr(C)]
#[derive(Clone, Copy)]
struct Coord {
    x: i16,
    y: i16,
}

/// A pseudoconsole (`HPCON`), closed exactly once when dropped.
pub(crate) struct Console(*mut c_void);

// SAFETY: an HPCON is an opaque handle the system accepts from any thread. Its owner (`Pty`)
// keeps it behind a lock, resizes it there and closes it only after taking it out, so no call
// can race the close. `Console` is deliberately not `Sync`: the lock is the only way to reach
// it from several threads.
unsafe impl Send for Console {}

impl Console {
    /// The handle, for a process attribute while `self` is borrowed.
    pub(crate) fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful `CreatePseudoConsole` and is closed exactly
        // once, here. The call may wait until the output pipe drains, which the application's
        // reader (or the dropped read end) guarantees.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

/// The pseudoconsole, the shell's process, its job when it is tied to its owner, and this
/// process's ends of the pipes.
pub(crate) struct Pty {
    console: Mutex<Option<Console>>,
    process: OwnedHandle,
    job: Option<Job>,
    input: Mutex<Option<File>>,
    output: Mutex<Option<File>>,
}

/// Starts the shell on a new pseudoconsole of `cols` × `rows` (both positive), in a
/// kill-on-close job when `ends_with_owner`.
pub(crate) fn spawn(
    prepared: Prepared,
    cols: i16,
    rows: i16,
    ends_with_owner: bool,
) -> Result<Pty, ProcessError> {
    // Ctrl+C must reach the shell: clear an "ignore Ctrl+C" attribute this process may have
    // inherited (from a launcher that created it in a new process group), which the shell
    // would inherit in turn. This GUI process has no console of its own.
    // SAFETY: a null handler with FALSE only clears that process attribute; no pointer is read.
    unsafe { SetConsoleCtrlHandler(core::ptr::null(), 0) };
    let (input_read, input_write) = pipe().map_err(ProcessError::Os)?;
    let (output_read, output_write) = pipe().map_err(ProcessError::Os)?;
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
        return Err(ProcessError::Os(result as u32));
    }
    let console = Console(raw_console);
    // The pseudoconsole holds its own copies of its pipe ends.
    drop(input_read);
    drop(output_write);
    let output = File::from(output_read);
    let fail = |error: ProcessError, output: File, console: Console| {
        // Nobody reads the output: drop the read end first, so the pseudoconsole never waits
        // on a full pipe while it closes.
        drop(output);
        drop(console);
        Err(error)
    };
    let job = if ends_with_owner {
        match Job::new(KILL_ON_CLOSE | BREAKAWAY_OK) {
            Ok(job) => Some(job),
            Err(code) => return fail(ProcessError::Os(code), output, console),
        }
    } else {
        None
    };
    let started = start_suspended(prepared, Startup::PseudoConsole(&console), 0)
        .map_err(ProcessError::Os)
        .and_then(|suspended| match &job {
            Some(job) => suspended.run_in(job),
            None => suspended.run(),
        });
    let process = match started {
        Ok(process) => process,
        Err(error) => return fail(error, output, console),
    };
    Ok(Pty {
        console: Mutex::new(Some(console)),
        process,
        job,
        input: Mutex::new(Some(File::from(input_write))),
        output: Mutex::new(Some(output)),
    })
}

impl Pty {
    /// This process's end of the input pipe (once).
    pub(crate) fn take_input(&self) -> Option<File> {
        self.input.lock().ok()?.take()
    }

    /// This process's end of the output pipe (once).
    pub(crate) fn take_output(&self) -> Option<File> {
        self.output.lock().ok()?.take()
    }

    /// `ResizePseudoConsole`, while the pseudoconsole is open.
    pub(crate) fn resize(&self, cols: i16, rows: i16) -> bool {
        let Ok(console) = self.console.lock() else {
            return false;
        };
        let Some(console) = console.as_ref() else {
            return false;
        };
        // SAFETY: the pseudoconsole is open (it is closed only after being taken out of this
        // lock, which is held for the call); the size is passed by value.
        unsafe { ResizePseudoConsole(console.0, Coord { x: cols, y: rows }) == 0 }
    }

    /// Waits up to `milliseconds` (without a limit for `None`) for the shell to exit; its exit
    /// code once it has.
    pub(crate) fn wait(&self, milliseconds: Option<u32>) -> Option<i32> {
        spawn::wait(self.process.as_handle(), milliseconds)
            .ok()
            .flatten()
    }

    /// Closes the pseudoconsole (once): the attached shell and its console clients end. The
    /// lock is released before the call, which may wait for the output to drain.
    pub(crate) fn release_console(&self) {
        let console = self.console.lock().ok().and_then(|mut c| c.take());
        drop(console);
    }

    /// Whether the shell and its descendants are in a job that ends them with their owner.
    pub(crate) fn tied(&self) -> bool {
        self.job.is_some()
    }

    /// Ends the shell at once: with its job, every process of the job (the shell alone if the
    /// job refuses); without one, the shell alone.
    pub(crate) fn terminate(&self) -> bool {
        self.job.as_ref().is_some_and(Job::terminate) || spawn::terminate(self.process.as_handle())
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
        // A job closes after this, ending anything of the tree still running.
    }
}
