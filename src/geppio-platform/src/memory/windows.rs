//! The Windows backend of [`super`]: `K32GetProcessMemoryInfo` on the current process's
//! pseudo-handle (`GetCurrentProcess`, which needs no closing), with the extended counters
//! (`PROCESS_MEMORY_COUNTERS_EX`), whose `PrivateUsage` is the private bytes.
use core::ffi::c_void;

use super::{MemoryError, ProcessMemory};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut Counters, size: u32) -> i32;
}

/// `PROCESS_MEMORY_COUNTERS_EX`: two `DWORD`s, then nine `SIZE_T`s.
#[repr(C)]
#[derive(Default)]
struct Counters {
    size: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}

/// The size of [`Counters`] in bytes, as the call takes it: 80 on a 64-bit system.
const SIZE: u32 = core::mem::size_of::<Counters>() as u32;

pub(crate) fn process_memory() -> Result<ProcessMemory, MemoryError> {
    let mut counters = Counters {
        size: SIZE,
        ..Counters::default()
    };
    // SAFETY: takes no arguments and returns the pseudo-handle of the calling process, valid
    // in this process and never closed.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: the handle is the calling process's pseudo-handle, which carries the access the
    // query needs; `counters` is a live, aligned local of the documented
    // `PROCESS_MEMORY_COUNTERS_EX` layout, and `SIZE` is its exact size, so the call writes
    // inside it and keeps no pointer.
    let ok = unsafe { K32GetProcessMemoryInfo(process, &mut counters, SIZE) };
    if ok == 0 {
        return Err(MemoryError::Refused(crate::os::last_error()));
    }
    Ok(ProcessMemory {
        private_bytes: counters.private_usage as u64,
        working_set_bytes: counters.working_set_size as u64,
    })
}
