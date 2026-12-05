//! The terminal's pseudoconsole and its shell ([`Pty`]). The application passes a fixed
//! absolute shell path and fixed arguments, its filtered environment and its startup folder,
//! all checked here (absolute drive paths, no NUL, valid names and size); the user's
//! keystrokes only ever travel through the input pipe, as data.
//!
//! The operations are resizing, writes to the input pipe and blocking reads of the output
//! pipe, the exit code and the close: the pseudoconsole closes first, which ends the shell and
//! the programs attached to that console, then a bounded wait follows, and a shell still
//! running past it is terminated.
//!
//! What else the shell started is the caller's choice ([`PtySpec::ends_with_owner`]). Tied to
//! its owner, the shell and all its descendants are in a job: whatever is left ends with the
//! close, when the last owner drops the [`Pty`], and when the application itself ends,
//! however it ends. Untied, the descendants are not tracked: a program that runs on its own
//! (outside the console) keeps running after the session.
#[cfg(windows)]
pub(crate) mod windows;

use crate::process::{PipeReader, PipeWriter, ProcessError, prepare};

/// What a pseudoconsole start needs: an absolute application, its fixed arguments (quoted
/// here), the complete environment, the working directory and the initial size.
pub struct PtySpec<'a> {
    pub application: &'a str,
    pub arguments: &'a [&'a str],
    pub environment: &'a [(String, String)],
    pub directory: &'a str,
    pub cols: u16,
    pub rows: u16,
    /// Whether the shell and everything it starts end with their owner: the session's close,
    /// the last [`Pty`] dropped, and the application's end, however it ends. A descendant
    /// that explicitly leaves the job (a start that asks to break away) survives. Without it
    /// only the shell and the programs attached to its console end with the session.
    pub ends_with_owner: bool,
}

/// The size of a pseudoconsole: at least one cell each way and within `COORD`'s range. The
/// limits of a usable terminal are the caller's.
fn console_size(cols: u16, rows: u16) -> Option<(i16, i16)> {
    let cols = i16::try_from(cols).ok().filter(|&c| c > 0)?;
    let rows = i16::try_from(rows).ok().filter(|&r| r > 0)?;
    Some((cols, rows))
}

/// The terminal's pseudoconsole and its shell. Shared between the UI and the threads that wait
/// for the shell; dropping the last owner closes the pseudoconsole and terminates a shell that
/// is still running (and, tied to its owner, everything it started).
pub struct Pty {
    #[cfg(windows)]
    inner: windows::Pty,
}

impl Pty {
    /// Starts `spec.application` on a new pseudoconsole of `spec.cols` × `spec.rows`. It
    /// inherits no handle of this process.
    pub fn spawn(spec: &PtySpec<'_>) -> Result<Self, ProcessError> {
        let size = console_size(spec.cols, spec.rows);
        let prepared = prepare(
            spec.application,
            spec.arguments,
            spec.environment,
            spec.directory,
        )?;
        let (cols, rows) = size.ok_or(ProcessError::Invalid)?;
        #[cfg(windows)]
        {
            windows::spawn(prepared, cols, rows, spec.ends_with_owner).map(|inner| Self { inner })
        }
        #[cfg(not(windows))]
        {
            let _ = (prepared, cols, rows);
            Err(ProcessError::Unsupported)
        }
    }

    /// The output reader (once): blocking reads, 0 once the pseudoconsole closed.
    pub fn reader(&self) -> Option<PipeReader> {
        #[cfg(windows)]
        {
            self.inner.take_output().map(PipeReader)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The input writer (once).
    pub fn writer(&self) -> Option<PipeWriter> {
        #[cfg(windows)]
        {
            self.inner.take_input().map(PipeWriter)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Resizes the pseudoconsole while it is open; false for an invalid size or a refusal.
    pub fn resize(&self, cols: u16, rows: u16) -> bool {
        let Some((cols, rows)) = console_size(cols, rows) else {
            return false;
        };
        #[cfg(windows)]
        {
            self.inner.resize(cols, rows)
        }
        #[cfg(not(windows))]
        {
            let _ = (cols, rows);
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

    /// Closes the pseudoconsole (once), which ends its console clients; the caller keeps
    /// reading until the output reports the end.
    pub fn release_console(&self) {
        #[cfg(windows)]
        self.inner.release_console();
    }

    /// Terminates the shell at once, and every process it started when it is tied to its
    /// owner; false when the system refused. Never blocks.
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
    /// and terminates it otherwise (tied to its owner, whatever of its tree still runs ends
    /// too), then waits up to `bound` again. The shell's exit code, if it exited. Blocks for up
    /// to twice `bound` (and closing the pseudoconsole may wait for the output to drain): call
    /// it on a thread of its own, never on the UI thread.
    pub fn close(&self, bound: std::time::Duration) -> Option<i32> {
        #[cfg(windows)]
        {
            self.inner.release_console();
            // `u32::MAX` is the system's "no limit": the bound always stays below it.
            let milliseconds = u32::try_from(bound.as_millis())
                .unwrap_or(u32::MAX)
                .min(u32::MAX - 1);
            let exited = self.inner.wait(Some(milliseconds));
            if exited.is_none() || self.inner.tied() {
                self.inner.terminate();
            }
            exited.or_else(|| self.inner.wait(Some(milliseconds)))
        }
        #[cfg(not(windows))]
        {
            let _ = bound;
            None
        }
    }
}

#[cfg(test)]
mod tests;
