//! Job objects: a child process joins one before it runs, so every process it starts is a
//! member too and the whole tree can be ended at once. The job is created with no name and
//! default security; its handle is owned and closed exactly once.
use core::ffi::c_void;
use std::os::windows::io::{AsRawHandle as _, BorrowedHandle, FromRawHandle as _, OwnedHandle};

use crate::os::last_error;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, size: u32)
    -> i32;
    fn QueryInformationJobObject(
        job: *mut c_void,
        class: i32,
        info: *mut c_void,
        size: u32,
        returned: *mut u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn TerminateJobObject(job: *mut c_void, code: u32) -> i32;
}

/// `JOBOBJECT_BASIC_LIMIT_INFORMATION`.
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

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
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

// The documented x64 size of `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<ExtendedLimit>() == 144);

const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
/// Closing the job's last handle ends every member still running.
pub(crate) const KILL_ON_CLOSE: u32 = 0x2000;
/// A member may leave the job by starting a process with `CREATE_BREAKAWAY_FROM_JOB`; without
/// it such a start fails.
pub(crate) const BREAKAWAY_OK: u32 = 0x0800;
/// The members together may commit at most `ExtendedLimit::job_memory` bytes.
const JOB_MEMORY: u32 = 0x0200;
/// The exit code of the members a termination ends ([`super::TERMINATED_EXIT_CODE`]).
pub(crate) const TERMINATED: u32 = super::TERMINATED_EXIT_CODE as u32;

/// A job object; with [`KILL_ON_CLOSE`], dropping it ends any member still running.
pub(crate) struct Job(OwnedHandle);

impl Job {
    /// A new anonymous job with the `JOB_OBJECT_LIMIT_*` `limits` (none when 0).
    pub(crate) fn new(limits: u32) -> Result<Self, u32> {
        Self::bounded(limits, None)
    }

    /// [`Job::new`], with a bound on the memory its members commit together, in bytes. The
    /// system refuses the request that would pass it, and ends nobody.
    pub(crate) fn bounded(limits: u32, memory: Option<usize>) -> Result<Self, u32> {
        // SAFETY: null attributes and a null name create an anonymous job with default
        // security.
        let raw = unsafe { CreateJobObjectW(core::ptr::null(), core::ptr::null()) };
        if raw.is_null() {
            return Err(last_error());
        }
        // SAFETY: a non-null result is the new job handle the call returned to this function,
        // which nothing else owns; the `OwnedHandle` closes it once.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(raw) });
        if limits == 0 && memory.is_none() {
            return Ok(job);
        }
        let mut limit = ExtendedLimit::default();
        limit.basic.flags = limits;
        if let Some(memory) = memory {
            limit.basic.flags |= JOB_MEMORY;
            limit.job_memory = memory;
        }
        // SAFETY: the job handle is open; `limit` is a live, aligned local of the documented
        // `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` layout and its exact size is passed; the call
        // only reads it.
        let ok = unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                (&limit as *const ExtendedLimit).cast(),
                core::mem::size_of::<ExtendedLimit>() as u32,
            )
        } != 0;
        if ok { Ok(job) } else { Err(last_error()) }
    }

    /// The most memory the members committed together, in bytes. In a job with a bound on
    /// it, a request refused for passing it counts as if it had been granted, so the peak is
    /// above the bound exactly then. That is what Windows 11 was measured to do, not something
    /// it documents: the tests of [`super::Child::memory_refused`] fail where it is not so.
    pub(crate) fn peak_memory(&self) -> Result<usize, u32> {
        let mut limit = ExtendedLimit::default();
        // SAFETY: the job handle is open; `limit` is a live, aligned local of the documented
        // `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` layout, whose fields hold any bit pattern, and
        // its exact size is passed, so the call writes within it; the returned length is
        // optional and not asked for.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                (&mut limit as *mut ExtendedLimit).cast(),
                core::mem::size_of::<ExtendedLimit>() as u32,
                core::ptr::null_mut(),
            )
        } != 0;
        if ok {
            Ok(limit.peak_job_memory)
        } else {
            Err(last_error())
        }
    }

    /// Puts the process into the job.
    pub(crate) fn assign(&self, process: BorrowedHandle<'_>) -> Result<(), u32> {
        // SAFETY: both handles are open for the duration of the call.
        let ok =
            unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process.as_raw_handle()) }
                != 0;
        if ok { Ok(()) } else { Err(last_error()) }
    }

    /// Ends every member with [`TERMINATED`]; false when the system refused.
    pub(crate) fn terminate(&self) -> bool {
        // SAFETY: the job handle is open; the exit code is a plain value.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), TERMINATED) != 0 }
    }
}
