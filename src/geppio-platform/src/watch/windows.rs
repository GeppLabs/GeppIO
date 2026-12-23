//! The Windows backend of [`super`]: one folder's handle, asked for its changes with
//! `ReadDirectoryChangesW`.
//!
//! The folder is opened as itself with the listing right only, sharing every right, and
//! checked on that handle to be the expected folder. The first request makes the system keep
//! a buffer for the handle, in which it records what happens between two requests; its size
//! and what it records are fixed by that request.
//!
//! **Memory.** The system writes to the buffer and to the `OVERLAPPED` of a request until the
//! request ends. So a request lives inside one function only, [`Open::ask`], which gives the
//! folder back only after the system confirmed the end (without that, the memory is never
//! freed); between two calls nothing is pending and everything may be freed. Each handle, the
//! buffer and the `OVERLAPPED` have one owner, [`Open`] (the stop event is shared with the
//! [`Stop`] outside, and closed with the last of them).
//!
//! **Nothing in silence.** Cancelling a waiting request can lose a change without any sign, so
//! a request is cancelled in two cases only: the first one, before [`open`] returns, and the
//! one a stop ends. A wait that fails cancels its request too, and the watch then ends, which
//! tells the caller.
use core::ffi::c_void;
use std::os::windows::io::{
    AsHandle as _, AsRawHandle as _, BorrowedHandle, FromRawHandle as _, OwnedHandle,
};
use std::sync::Arc;
use std::time::Duration;

use super::{WatchRefusal, Watched, records};
use crate::answer::Block;
use crate::identity::Identity;
use crate::identity::windows::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, NotThatFolder,
    OPEN_EXISTING, SHARE_ALL, create_file, expect_folder, status,
};
use crate::os::{last_error, not_known};
use crate::wide::WideString;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadDirectoryChangesW(
        folder: *mut c_void,
        buffer: *mut c_void,
        size: u32,
        subtree: i32,
        filter: u32,
        returned: *mut u32,
        overlapped: *mut Overlapped,
        completion: *const c_void,
    ) -> i32;
    fn GetOverlappedResult(
        file: *mut c_void,
        overlapped: *mut Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(file: *mut c_void, overlapped: *mut Overlapped) -> i32;
    fn CreateEventW(
        security: *const c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
    fn WaitForMultipleObjects(
        count: u32,
        handles: *const *mut c_void,
        all: i32,
        milliseconds: u32,
    ) -> u32;
}

/// `OVERLAPPED`. The event is kept as the number a handle is, so that nothing here is a pointer
/// and the watch can move between threads.
#[repr(C)]
#[derive(Default)]
struct Overlapped {
    /// The request's status: [`STATUS_PENDING`] until it ends.
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: usize,
}

// The documented x64 size of `OVERLAPPED`.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<Overlapped>() == 32);

/// `CreateFileW`: requests on the handle may be waited for together with an event.
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
/// `FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE |
/// FILE_NOTIFY_CHANGE_LAST_WRITE`: names and content. A change of attributes alone is not
/// reported.
const FILTER: u32 = 0x1 | 0x2 | 0x8 | 0x10;
/// The status of a request that has not ended.
const STATUS_PENDING: usize = 0x103;
const WAIT_OBJECT_0: u32 = 0;
const INFINITE: u32 = u32::MAX;
/// The request was cancelled.
const ERROR_OPERATION_ABORTED: u32 = 995;
/// The request was issued and has not ended yet.
const ERROR_IO_PENDING: u32 = 997;
/// More changed than the buffer holds.
const ERROR_NOTIFY_ENUM_DIR: u32 = 1022;

/// The event that ends a watch: set from any thread, never reset.
#[derive(Clone)]
pub(super) struct Stop(Arc<OwnedHandle>);

impl Stop {
    pub(super) fn set(&self) {
        // SAFETY: the event's handle is open while this value, one of its owners, lives. The
        // call can fail only for a handle that is not an event of this process.
        unsafe { SetEvent(self.0.as_raw_handle()) };
    }
}

/// A new unnamed event, reset by hand, not set.
fn event() -> Option<OwnedHandle> {
    // SAFETY: null security attributes make the handle non-inheritable, and a null name makes
    // the event anonymous.
    let raw = unsafe { CreateEventW(core::ptr::null(), 1, 0, core::ptr::null()) };
    if raw.is_null() {
        return None;
    }
    // SAFETY: a non-null result is the new handle the call returned to this function, which
    // nothing else owns; the `OwnedHandle` closes it once.
    Some(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// Waits until one of `events` is set, or `limit` milliseconds: `WAIT_OBJECT_0` plus the
/// smallest index of a set one, or another value (the time passed, or the wait failed).
fn wait_for<const N: usize>(events: [BorrowedHandle<'_>; N], limit: u32) -> u32 {
    // SAFETY: a `BorrowedHandle` has the representation of the handle it borrows, so the live
    // array holds `N` handles, all open for the call, which only reads them.
    unsafe { WaitForMultipleObjects(N as u32, events.as_ptr().cast(), 0, limit) }
}

/// How a request ended.
enum Answer {
    /// The stop is set: whatever the request brought is not used.
    Stopped,
    /// With this many bytes of records; 0 when they did not fit.
    Bytes(usize),
    /// With this error of the system.
    Failed(u32),
}

/// An open watched folder: the one owner of all that a request uses.
struct Open {
    folder: OwnedHandle,
    /// The request's event: set when it ends, reset by the system when the next one is issued.
    done: OwnedHandle,
    stop: Stop,
    overlapped: Box<Overlapped>,
    /// The records of an answer.
    records: Block,
    subtree: bool,
    #[cfg(test)]
    counts: Arc<Counts>,
}

impl Open {
    /// One request: issues it, waits until it ends, the stop is set or `limit` milliseconds
    /// pass, cancels it unless it ended by itself, and gives the folder back with the answer
    /// only after the system confirmed its end.
    ///
    /// `None` when the request did not end, which the system's documentation excludes: its
    /// memory and its handles are then left to the system for good, since freeing them could
    /// let it write to memory that something else uses. Only then does a watch end with its
    /// folder still held.
    fn ask(mut self, limit: u32) -> Option<(Self, Answer)> {
        let folder = self.folder.as_raw_handle();
        let size = self.records.size() as u32;
        *self.overlapped = Overlapped {
            event: self.done.as_raw_handle().addr(),
            ..Overlapped::default()
        };
        let overlapped: *mut Overlapped = &mut *self.overlapped;
        let mut unused = 0u32;
        #[cfg(test)]
        Counts::one_more(&self.counts.requests);
        // SAFETY: the folder's handle is open and was opened for overlapped requests with the
        // listing right. `records` is a live allocation of `size` bytes, aligned to more than
        // the 4 bytes the records ask, and `overlapped` a live one of the documented
        // `OVERLAPPED` layout with an open event; `self` owns both, and until the request's end
        // is confirmed below nothing here reads, writes, moves or frees them and nothing
        // returns or panics. `unused` is a live local, written only during the call. There is
        // no completion routine.
        let issued = unsafe {
            ReadDirectoryChangesW(
                folder,
                self.records.as_mut_ptr(),
                size,
                i32::from(self.subtree),
                FILTER,
                &mut unused,
                overlapped,
                core::ptr::null(),
            )
        } != 0;
        if !issued {
            let code = last_error();
            // Any other failure means that there is no request.
            if code != ERROR_IO_PENDING {
                return Some((self, Answer::Failed(code)));
            }
        }
        // The stop comes first: when both events are set, the wait names the smaller index.
        let woken = wait_for([self.stop.0.as_handle(), self.done.as_handle()], limit);
        #[cfg(test)]
        self.counts.returned(limit);
        let stopped = woken == WAIT_OBJECT_0;
        if woken != WAIT_OBJECT_0 + 1 {
            #[cfg(test)]
            Counts::one_more(&self.counts.cancels);
            // SAFETY: the folder's handle is open and `overlapped` is the live one of its
            // request. The call only asks for the cancellation; it fails when the request has
            // already ended, which the next call tells in either case.
            unsafe { CancelIoEx(folder, overlapped) };
        }
        let mut bytes = 0u32;
        // SAFETY: the folder's handle is open, `overlapped` is the live one of its request and
        // `bytes` a live local. The call waits for the request's end (TRUE), after which the
        // system no longer uses `records` or `overlapped`.
        let succeeded = unsafe { GetOverlappedResult(folder, overlapped, &mut bytes, 1) } != 0;
        let code = if succeeded { 0 } else { last_error() };
        // SAFETY: `overlapped` is live and aligned. The read is volatile because the system
        // would still write there if the wait above had failed instead of the request.
        let state = unsafe { (&raw const (*overlapped).internal).read_volatile() };
        if state == STATUS_PENDING {
            core::mem::forget(self);
            return None;
        }
        let answer = if stopped {
            Answer::Stopped
        } else if succeeded {
            Answer::Bytes(bytes as usize)
        } else {
            Answer::Failed(code)
        };
        Some((self, answer))
    }

    /// Waits `limit` milliseconds, or until the stop is set; whether it is.
    fn stopped_within(&self, limit: u32) -> bool {
        let woken = wait_for([self.stop.0.as_handle()], limit);
        #[cfg(test)]
        self.counts.returned(limit);
        woken == WAIT_OBJECT_0
    }
}

/// A watch: the open folder, until it ends or is stopped.
pub(super) struct Watch {
    open: Option<Open>,
    /// Which end it had, once `open` is gone.
    stopped: bool,
    /// The pause between an answer and the next request, in milliseconds.
    pause: u32,
    /// Whether it has answered: only then is there a pause.
    answered: bool,
    #[cfg(test)]
    pub(super) counts: Arc<Counts>,
}

impl Watch {
    /// [`super::FolderWatch::wait`].
    pub(super) fn wait(&mut self) -> Watched {
        // Taken out for the call: unless it is put back below, the folder is released before
        // this returns.
        let Some(open) = self.open.take() else {
            return self.end(self.stopped);
        };
        if self.answered && open.stopped_within(self.pause) {
            return self.end(true);
        }
        let (open, changes) = match open.ask(INFINITE) {
            Some((open, Answer::Bytes(bytes))) => {
                let changes = records::read(open.records.bytes(), bytes);
                (open, changes)
            }
            Some((open, Answer::Failed(ERROR_NOTIFY_ENUM_DIR))) => (open, None),
            Some((_, Answer::Stopped)) => return self.end(true),
            // Also a request that the system aborted, or a wait that failed: what changed
            // meanwhile is not known, and the caller learns that from the end.
            Some((_, Answer::Failed(_))) | None => return self.end(false),
        };
        self.open = Some(open);
        self.answered = true;
        changes.map_or(Watched::Lost, Watched::Changes)
    }

    /// The final answer, repeated by every later call.
    fn end(&mut self, stopped: bool) -> Watched {
        self.stopped = stopped;
        if stopped {
            Watched::Stopped
        } else {
            Watched::Ended
        }
    }
}

/// Why a folder is not watched when its first request ended with the system's error `code`:
/// `None` when it recorded and was then cancelled, or held more than the buffer takes.
pub(super) fn first_request_refused(code: u32) -> Option<WatchRefusal> {
    match code {
        ERROR_OPERATION_ABORTED | ERROR_NOTIFY_ENUM_DIR => None,
        code if not_known(code) => Some(WatchRefusal::Unsupported),
        _ => Some(WatchRefusal::Unavailable),
    }
}

/// Opens the folder at `path`, checks that it is `expected` and starts recording into a buffer
/// of `size` bytes: [`super::watch_folder`].
pub(super) fn open(
    path: &WideString,
    expected: Identity,
    subtree: bool,
    pause: Duration,
    size: usize,
) -> Result<(Watch, Stop), WatchRefusal> {
    let folder = create_file(
        path,
        FILE_LIST_DIRECTORY,
        SHARE_ALL,
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OVERLAPPED,
    )
    .map_err(|_| WatchRefusal::Unavailable)?;
    let found = status(folder.as_handle()).ok_or(WatchRefusal::Unavailable)?;
    expect_folder(found, expected).map_err(|other| match other {
        NotThatFolder::NotAFolder => WatchRefusal::NotAFolder,
        NotThatFolder::Replaced => WatchRefusal::Replaced,
    })?;
    let done = event().ok_or(WatchRefusal::Unavailable)?;
    let stop = Stop(Arc::new(event().ok_or(WatchRefusal::Unavailable)?));
    #[cfg(test)]
    let counts = Arc::new(Counts::default());
    let open = Open {
        folder,
        done,
        stop: stop.clone(),
        overlapped: Box::default(),
        records: Block::new(size),
        subtree,
        #[cfg(test)]
        counts: counts.clone(),
    };
    // The first request starts the recording, and is cancelled at once when nothing has
    // changed. A change that meets that cancel, or that this request brings, was made before
    // this function returns: the caller reads the folder's state afterwards and finds it there.
    let (open, answer) = open.ask(0).ok_or(WatchRefusal::Unavailable)?;
    let refusal = match answer {
        Answer::Bytes(_) => None,
        Answer::Failed(code) => first_request_refused(code),
        // Nobody else has the stop yet.
        Answer::Stopped => Some(WatchRefusal::Unavailable),
    };
    if let Some(refusal) = refusal {
        return Err(refusal);
    }
    // Below `INFINITE`, which would be a wait without an end and not a pause.
    let pause = u32::try_from(pause.as_millis())
        .unwrap_or(INFINITE)
        .min(INFINITE - 1);
    let watch = Watch {
        open: Some(open),
        stopped: false,
        pause,
        answered: false,
        #[cfg(test)]
        counts,
    };
    Ok((watch, stop))
}

/// What a watch asked of the system, for the tests that show that it rests.
#[cfg(test)]
#[derive(Default)]
pub(super) struct Counts {
    /// Requests issued.
    pub(super) requests: std::sync::atomic::AtomicU32,
    /// Waits that returned: every time the thread woke.
    pub(super) returns: std::sync::atomic::AtomicU32,
    /// Requests cancelled.
    pub(super) cancels: std::sync::atomic::AtomicU32,
    /// How long the last wait that returned could have lasted, in milliseconds.
    pub(super) limit: std::sync::atomic::AtomicU32,
}

#[cfg(test)]
impl Counts {
    fn one_more(count: &std::sync::atomic::AtomicU32) {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// A wait of `limit` milliseconds at most returned.
    fn returned(&self, limit: u32) {
        Self::one_more(&self.returns);
        self.limit.store(limit, std::sync::atomic::Ordering::SeqCst);
    }
}
