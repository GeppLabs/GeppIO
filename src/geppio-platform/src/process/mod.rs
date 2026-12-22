//! Child processes. Every process the application starts is started here or by [`crate::pty`],
//! the same way: an absolute application with a command line quoted from separate arguments,
//! an explicit environment block, an explicit working folder, started suspended (and run only
//! once it joined its job object, when it has one), and inheriting only the handles it is
//! given: its own pipe ends, or none at all. Whether it ends with its owner is the caller's
//! explicit choice: [`ChildSpec::ends_with_owner`], [`crate::pty::PtySpec::ends_with_owner`].
//!
//! [`Child`] runs a console program with piped standard streams and no window, for a bounded
//! operation, always in a job of its own so [`Child::terminate`] ends the whole tree at once;
//! the job either also ends every member when the child is dropped, or leaves an operation in
//! flight to the caller's own bound.
#[cfg(windows)]
mod child;
mod command;
#[cfg(windows)]
pub(crate) mod job;
#[cfg(windows)]
pub(crate) mod spawn;

use std::fs::File;

pub use command::environment_key;
#[cfg_attr(not(windows), allow(unused_imports))]
pub(crate) use command::{Prepared, prepare};

/// The exit code of a process the application terminated (a deadline, a cancellation, a
/// session ended past its bound): an application-defined value, `GEPP` in ASCII, that no
/// program the application runs returns, so it is never mistaken for one of their own results
/// (Git's "no match" is 1).
pub const TERMINATED_EXIT_CODE: i32 = 0x4745_5050;

/// Why a process did not start or could not be waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessError {
    /// Refused before any call: a relative or quoted path, a NUL, an invalid environment name
    /// or an invalid size.
    Invalid,
    /// No such service on this platform.
    Unsupported,
    /// A system call failed with this code.
    Os(u32),
    /// A system call failed with this code after the process was created suspended, and that
    /// process could not be terminated: it never ran, but it stays until the system ends it.
    Stranded(u32),
}

/// This process's end of a child's output pipe: blocking reads, 0 once every writer closed.
pub struct PipeReader(pub(crate) File);

impl std::io::Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.0, buf)
    }
}

/// This process's end of a child's input pipe.
pub struct PipeWriter(pub(crate) File);

impl std::io::Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        std::io::Write::write(&mut self.0, buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut self.0)
    }
}

/// What a child start needs: an absolute application, its fixed arguments (quoted here), the
/// complete environment and the working folder.
pub struct ChildSpec<'a> {
    pub application: &'a str,
    pub arguments: &'a [&'a str],
    pub environment: &'a [(String, String)],
    pub directory: &'a str,
    /// Whether the tree ends with its owner: dropping the [`Child`], or the application's end,
    /// however it ends, ends every process of it still running. Without it, an operation that
    /// must not be cut off by the application closing finishes on its own; the caller ends it
    /// at its own bound with [`Child::terminate`].
    pub ends_with_owner: bool,
    /// The most memory the whole tree may commit, in bytes (the files its processes map are not
    /// part of it); `None` sets no bound. A request past it fails in the process that makes it,
    /// which decides how it ends: [`Child::memory_refused`] tells afterwards. A bound the
    /// system does not take starts nothing.
    pub memory: Option<usize>,
}

/// A console program started with piped standard streams and no window, in a job of its own
/// that its descendants join too.
pub struct Child {
    #[cfg(windows)]
    inner: child::Inner,
}

impl Child {
    /// Starts `spec.application`. The only handles it inherits are its three pipe ends.
    pub fn spawn(spec: &ChildSpec<'_>) -> Result<Self, ProcessError> {
        let prepared = prepare(
            spec.application,
            spec.arguments,
            spec.environment,
            spec.directory,
        )?;
        #[cfg(windows)]
        {
            let limits = if spec.ends_with_owner {
                job::KILL_ON_CLOSE
            } else {
                0
            };
            child::spawn(prepared, limits, spec.memory).map(|inner| Self { inner })
        }
        #[cfg(not(windows))]
        {
            let _ = prepared;
            Err(ProcessError::Unsupported)
        }
    }

    /// The writer of the child's standard input (once); dropping it ends the input.
    pub fn take_input(&mut self) -> Option<PipeWriter> {
        #[cfg(windows)]
        {
            self.inner.input.take().map(PipeWriter)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The reader of the child's standard output (once).
    pub fn take_output(&mut self) -> Option<PipeReader> {
        #[cfg(windows)]
        {
            self.inner.output.take().map(PipeReader)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The reader of the child's standard error (once).
    pub fn take_errors(&mut self) -> Option<PipeReader> {
        #[cfg(windows)]
        {
            self.inner.errors.take().map(PipeReader)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// The started process's exit code once it exited; `Ok(None)` while it runs. Never
    /// blocks.
    pub fn try_wait(&self) -> Result<Option<i32>, ProcessError> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsHandle as _;
            spawn::wait(self.inner.process.as_handle(), Some(0)).map_err(ProcessError::Os)
        }
        #[cfg(not(windows))]
        {
            Err(ProcessError::Unsupported)
        }
    }

    /// Blocks until the started process exits; its exit code.
    pub fn wait(&self) -> Result<i32, ProcessError> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsHandle as _;
            match spawn::wait(self.inner.process.as_handle(), None) {
                Ok(Some(code)) => Ok(code),
                Ok(None) => Err(ProcessError::Os(0)),
                Err(code) => Err(ProcessError::Os(code)),
            }
        }
        #[cfg(not(windows))]
        {
            Err(ProcessError::Unsupported)
        }
    }

    /// Whether a process of the tree was refused memory because of [`ChildSpec::memory`],
    /// whatever its exit code says. Asked once the tree ended, it covers the whole run. A
    /// refusal for another reason (the system has no memory left) does not count.
    pub fn memory_refused(&self) -> Result<bool, ProcessError> {
        #[cfg(windows)]
        {
            let Some(bound) = self.inner.memory else {
                return Ok(false);
            };
            let peak = self.inner.job.peak_memory().map_err(ProcessError::Os)?;
            Ok(peak > bound)
        }
        #[cfg(not(windows))]
        {
            Err(ProcessError::Unsupported)
        }
    }

    /// Terminates the started process alone; false when it had already exited or the system
    /// refused.
    pub fn kill(&self) -> bool {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsHandle as _;
            spawn::terminate(self.inner.process.as_handle())
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Ends every process of the tree at once (a deadline, a cancellation or an output cap);
    /// false when the system refused.
    pub fn terminate(&self) -> bool {
        #[cfg(windows)]
        {
            self.inner.job.terminate()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

#[cfg(test)]
mod tests;
