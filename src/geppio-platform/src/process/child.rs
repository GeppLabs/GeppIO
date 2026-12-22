//! The Windows backend of [`super::Child`]: three anonymous pipes whose child ends are made
//! inheritable just before the start and closed in this process right after it, a job made
//! first, and the start of [`super::spawn`] with the pipe ends as the only inherited handles
//! and no console window.
use std::fs::File;
use std::os::windows::io::{AsHandle as _, OwnedHandle};

use super::ProcessError;
use super::command::Prepared;
use super::job::Job;
use super::spawn::{CREATE_NO_WINDOW, Startup, inheritable, pipe, start_suspended};

/// A started child: its process, its job and this process's ends of its pipes.
pub(crate) struct Inner {
    pub(crate) process: OwnedHandle,
    pub(crate) job: Job,
    /// The bound on the memory the job's members commit together.
    pub(crate) memory: Option<usize>,
    pub(crate) input: Option<File>,
    pub(crate) output: Option<File>,
    pub(crate) errors: Option<File>,
}

/// Starts `prepared` in a new job with `limits` and the bound on its `memory`, its standard
/// streams piped.
pub(crate) fn spawn(
    prepared: Prepared,
    limits: u32,
    memory: Option<usize>,
) -> Result<Inner, ProcessError> {
    let job = Job::bounded(limits, memory).map_err(ProcessError::Os)?;
    let (input_read, input_write) = pipe().map_err(ProcessError::Os)?;
    let (output_read, output_write) = pipe().map_err(ProcessError::Os)?;
    let (errors_read, errors_write) = pipe().map_err(ProcessError::Os)?;
    // Only the child's ends become inheritable, and only a start that lists them inherits them.
    for end in [&input_read, &output_write, &errors_write] {
        inheritable(end.as_handle()).map_err(ProcessError::Os)?;
    }
    let started = start_suspended(
        prepared,
        Startup::Streams([
            input_read.as_handle(),
            output_write.as_handle(),
            errors_write.as_handle(),
        ]),
        CREATE_NO_WINDOW,
    );
    // The child holds its own copies of its ends (or never started): this process closes its
    // copies, so each pipe ends when the child's side closes.
    drop((input_read, output_write, errors_write));
    let process = started.map_err(ProcessError::Os)?.run_in(&job)?;
    Ok(Inner {
        process,
        job,
        memory,
        input: Some(File::from(input_write)),
        output: Some(File::from(output_read)),
        errors: Some(File::from(errors_read)),
    })
}
