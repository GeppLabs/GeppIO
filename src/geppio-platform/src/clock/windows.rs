//! The Windows backend of [`super`]: `GetThreadTimes` on the current thread's pseudo-handle
//! (`GetCurrentThread`, which needs no closing).
use core::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> *mut c_void;
    fn GetThreadTimes(
        thread: *mut c_void,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
}

/// `FILETIME`: a count of 100 ns intervals, in two halves.
#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn ticks(&self) -> u64 {
        (u64::from(self.high) << 32) | u64::from(self.low)
    }
}

pub(crate) fn thread_processor_us() -> Option<u64> {
    let (mut creation, mut exit) = (FileTime::default(), FileTime::default());
    let (mut kernel, mut user) = (FileTime::default(), FileTime::default());
    // SAFETY: takes no arguments and returns a pseudo-handle for the calling thread, valid in
    // this thread and never closed.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the handle is the calling thread's pseudo-handle, which carries the access the
    // call needs; the four pointers are live, aligned locals of the documented `FILETIME`
    // layout, which the call writes and does not keep.
    let ok = unsafe { GetThreadTimes(thread, &mut creation, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    Some(kernel.ticks().saturating_add(user.ticks()) / 10)
}
