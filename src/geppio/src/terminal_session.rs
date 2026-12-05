//! The native side of one terminal session:
//! the shell on its pseudoconsole ([`geppio_platform::Pty`]) and three threads of its own.
//!
//! - The reader blocks on the output pipe, decodes UTF-8 (a sequence split between reads is
//!   kept for the next one) and appends to the bounded [`TerminalOutput`]; the UI takes pages
//!   from there ([`Shared::take_page`]).
//! - The waiter blocks until the shell exits, records its exit code and closes the
//!   pseudoconsole, which ends the output.
//! - The writer sends queued input to the input pipe, so a shell that stops reading never
//!   blocks the UI. The queue is bounded ([`INPUT_QUEUE`]): a full queue refuses the input at
//!   once (the UI reports it) instead of growing or blocking.
//!
//! Closing never blocks the UI thread: "Encerrar" and the window or app close run
//! `ClosePseudoConsole` (which may wait for the output to drain) on a thread of their own;
//! the window or app close also terminates the shell at once.
//!
//! Every thread wakes the UI through one [`Signal`], a waker the UI's task awaits. Nothing
//! here logs: paths and output never leave the session.
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Duration;

use geppio_core::terminal::{OutputPage, TerminalOutput, valid_size};
use geppio_platform::{ProcessError, Pty, PtySpec};

/// How long "Encerrar" waits for the shell after closing its pseudoconsole before
/// terminating it.
const CLOSE_BOUND: Duration = Duration::from_secs(3);
/// How long a close thread waits for a shell it ended (window or app close, failed start).
const DISPOSE_BOUND: Duration = Duration::from_millis(500);
/// Writes waiting for the input pipe; beyond them input is refused, never queued.
pub const INPUT_QUEUE: usize = 64;
/// One read from the output pipe.
const READ_CHUNK: usize = 16 * 1024;

/// A wake-up for the UI's task: set by any thread, awaited by one task.
#[derive(Default)]
pub struct Signal {
    state: Mutex<(bool, Option<Waker>)>,
}

impl Signal {
    /// Marks the signal and wakes the waiting task, if any.
    pub fn notify(&self) {
        let waker = match self.state.lock() {
            Ok(mut state) => {
                state.0 = true;
                state.1.take()
            }
            Err(_) => None,
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Resolves once the signal was marked since the last wait.
    pub fn wait(self: &Arc<Self>) -> Wait {
        Wait(self.clone())
    }
}

/// The future of [`Signal::wait`].
pub struct Wait(Arc<Signal>);

impl Future for Wait {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<()> {
        let Ok(mut state) = self.0.state.lock() else {
            return Poll::Ready(());
        };
        if state.0 {
            state.0 = false;
            Poll::Ready(())
        } else {
            state.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

/// What the session's threads report to the UI.
pub struct Shared {
    output: Mutex<TerminalOutput>,
    /// Set once by the waiter: `Some(code)` when the exit code is known.
    exit: Mutex<Option<Option<i32>>>,
    write_failed: AtomicBool,
    signal: Arc<Signal>,
}

impl Shared {
    fn new(signal: Arc<Signal>) -> Self {
        Self {
            output: Mutex::new(TerminalOutput::new()),
            exit: Mutex::new(None),
            write_failed: AtomicBool::new(false),
            signal,
        }
    }

    /// The next page of output for the emulator.
    pub fn take_page(&self) -> Option<OutputPage> {
        self.output.lock().ok()?.take_page()
    }

    /// Whether output is still waiting.
    pub fn pending(&self) -> bool {
        self.output.lock().is_ok_and(|o| !o.is_empty())
    }

    /// The shell's exit, once (`Some(code)`, the code itself unknown when `None`).
    pub fn take_exit(&self) -> Option<Option<i32>> {
        self.exit.lock().ok()?.take()
    }

    /// Whether the input pipe refused a write since the last call.
    pub fn take_write_failure(&self) -> bool {
        self.write_failed.swap(false, Ordering::AcqRel)
    }
}

/// Appends the complete UTF-8 prefix of `pending` to `out` and keeps an incomplete trailing
/// sequence for the next read; invalid bytes become U+FFFD. `last` flushes everything.
fn decode(pending: &mut Vec<u8>, out: &mut String, last: bool) {
    let mut start = 0;
    loop {
        match std::str::from_utf8(&pending[start..]) {
            Ok(text) => {
                out.push_str(text);
                start = pending.len();
                break;
            }
            Err(error) => {
                let valid = start + error.valid_up_to();
                // `valid_up_to` vouches for this prefix.
                out.push_str(std::str::from_utf8(&pending[start..valid]).unwrap_or_default());
                match error.error_len() {
                    Some(len) => {
                        out.push('\u{fffd}');
                        start = valid + len;
                    }
                    None if last => {
                        out.push('\u{fffd}');
                        start = pending.len();
                        break;
                    }
                    None => {
                        start = valid;
                        break;
                    }
                }
            }
        }
    }
    pending.drain(..start);
}

/// Closes the pseudoconsole on a thread of its own, waiting up to `bound` for the shell and
/// terminating it past the bound. Without a thread the shell is terminated at once; the last
/// owner's drop then closes the pseudoconsole after dropping the unread output end, so it
/// never waits on a full pipe.
fn close_detached(pty: Arc<Pty>, bound: Duration) {
    let fallback = pty.clone();
    let spawned = std::thread::Builder::new()
        .name("geppio-terminal-close".into())
        .spawn(move || {
            pty.close(bound);
        });
    if spawned.is_err() {
        fallback.terminate();
    }
}

/// How a write was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    Yes,
    /// [`INPUT_QUEUE`] writes already wait: this one was dropped.
    Full,
    /// The writer ended (the input pipe refused a write or closed).
    Closed,
}

/// Queues `bytes` without ever blocking: a full queue drops them.
fn enqueue(input: &mpsc::SyncSender<Vec<u8>>, bytes: Vec<u8>) -> Queued {
    match input.try_send(bytes) {
        Ok(()) => Queued::Yes,
        Err(TrySendError::Full(_)) => Queued::Full,
        Err(TrySendError::Disconnected(_)) => Queued::Closed,
    }
}

/// One started shell: its pseudoconsole, the input queue and what its threads report.
pub struct Process {
    pty: Arc<Pty>,
    input: mpsc::SyncSender<Vec<u8>>,
    pub shared: Arc<Shared>,
    /// [`Process::dispose`] ran (the drop does not repeat it).
    disposed: std::cell::Cell<bool>,
}

impl Process {
    /// Starts the shell and its three threads. A size outside the terminal's limits is refused
    /// before anything starts; a thread that cannot start ends the shell.
    pub fn start(spec: &PtySpec<'_>, signal: Arc<Signal>) -> Result<Self, ProcessError> {
        if !valid_size(spec.cols, spec.rows) {
            return Err(ProcessError::Invalid);
        }
        let pty = Arc::new(Pty::spawn(spec)?);
        let shared = Arc::new(Shared::new(signal));
        let (Some(mut reader), Some(mut writer)) = (pty.reader(), pty.writer()) else {
            pty.terminate();
            close_detached(pty, DISPOSE_BOUND);
            return Err(ProcessError::Invalid);
        };
        let (input, queue) = mpsc::sync_channel::<Vec<u8>>(INPUT_QUEUE);
        let spawned = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("geppio-terminal-output".into())
                .spawn(move || {
                    use std::io::Read as _;
                    let mut buffer = vec![0u8; READ_CHUNK];
                    let mut pending = Vec::new();
                    let mut text = String::new();
                    loop {
                        let n = reader.read(&mut buffer).unwrap_or(0);
                        pending.extend_from_slice(&buffer[..n]);
                        decode(&mut pending, &mut text, n == 0);
                        if !text.is_empty() {
                            if let Ok(mut output) = shared.output.lock() {
                                output.append(&text);
                            }
                            text.clear();
                            shared.signal.notify();
                        }
                        if n == 0 {
                            break;
                        }
                    }
                })
                .is_ok()
        } && {
            let (pty, shared) = (pty.clone(), shared.clone());
            std::thread::Builder::new()
                .name("geppio-terminal-wait".into())
                .spawn(move || {
                    let code = pty.wait();
                    if let Ok(mut exit) = shared.exit.lock() {
                        *exit = Some(code);
                    }
                    shared.signal.notify();
                    // The pseudoconsole outlives its shell until it is closed: closing it
                    // flushes and ends the output.
                    pty.release_console();
                })
                .is_ok()
        } && {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("geppio-terminal-input".into())
                .spawn(move || {
                    use std::io::Write as _;
                    for bytes in queue {
                        if writer.write_all(&bytes).is_err() {
                            shared.write_failed.store(true, Ordering::Release);
                            shared.signal.notify();
                            break;
                        }
                    }
                })
                .is_ok()
        };
        if !spawned {
            pty.terminate();
            close_detached(pty, DISPOSE_BOUND);
            return Err(ProcessError::Invalid);
        }
        Ok(Self {
            pty,
            input,
            shared,
            disposed: std::cell::Cell::new(false),
        })
    }

    /// Queues input for the shell without blocking.
    pub fn write(&self, bytes: Vec<u8>) -> Queued {
        enqueue(&self.input, bytes)
    }

    /// Resizes the pseudoconsole; false for a size outside the terminal's limits or a refusal.
    pub fn resize(&self, cols: u16, rows: u16) -> bool {
        valid_size(cols, rows) && self.pty.resize(cols, rows)
    }

    /// "Encerrar": closes the pseudoconsole on a thread of its own (it may wait for the
    /// output to drain), waits for the shell and terminates it past the bound. The waiter
    /// reports the exit.
    pub fn kill(&self) {
        close_detached(self.pty.clone(), CLOSE_BOUND);
    }

    /// The window or the app is closing: the shell is terminated at once and the
    /// pseudoconsole closes on a thread of its own (it ends the shell's console clients and
    /// the output). Nothing here waits on the calling thread.
    pub fn dispose(&self) {
        if self.disposed.replace(true) {
            return;
        }
        if self.pty.exit_code().is_none() {
            self.pty.terminate();
        }
        close_detached(self.pty.clone(), DISPOSE_BOUND);
    }
}

impl Drop for Process {
    /// A session dropped with its shell still running ends like a window close.
    fn drop(&mut self) {
        if self.pty.exit_code().is_none() {
            self.dispose();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_keeps_split_sequences_and_replaces_invalid_bytes() {
        let mut pending = Vec::new();
        let mut out = String::new();
        let bytes = "aé😀".as_bytes();
        // "é" split across two reads.
        pending.extend_from_slice(&bytes[..2]);
        decode(&mut pending, &mut out, false);
        assert_eq!((out.as_str(), pending.len()), ("a", 1));
        pending.extend_from_slice(&bytes[2..5]);
        decode(&mut pending, &mut out, false);
        assert_eq!((out.as_str(), pending.len()), ("aé", 2));
        pending.extend_from_slice(&bytes[5..]);
        decode(&mut pending, &mut out, false);
        assert_eq!((out.as_str(), pending.len()), ("aé😀", 0));
        // Invalid bytes are replaced; an incomplete end is flushed only at the end.
        out.clear();
        pending.extend_from_slice(b"x\xffy\xf0\x9f");
        decode(&mut pending, &mut out, false);
        assert_eq!((out.as_str(), pending.len()), ("x\u{fffd}y", 2));
        decode(&mut pending, &mut out, true);
        assert_eq!((out.as_str(), pending.len()), ("x\u{fffd}y\u{fffd}", 0));
    }

    #[test]
    fn the_input_queue_is_bounded_and_never_blocks() {
        let (input, queue) = mpsc::sync_channel::<Vec<u8>>(2);
        assert_eq!(enqueue(&input, b"a".to_vec()), Queued::Yes);
        assert_eq!(enqueue(&input, b"b".to_vec()), Queued::Yes);
        // Full: dropped at once, not queued and not blocking.
        assert_eq!(enqueue(&input, b"c".to_vec()), Queued::Full);
        assert_eq!(queue.try_recv().unwrap(), b"a");
        assert_eq!(enqueue(&input, b"d".to_vec()), Queued::Yes);
        drop(queue);
        assert_eq!(enqueue(&input, b"e".to_vec()), Queued::Closed);
    }

    /// Sizes outside the terminal's limits are refused before any shell starts.
    #[test]
    fn sizes_outside_the_terminal_limits_are_refused_before_any_start() {
        let environment = vec![("A".to_owned(), "1".to_owned())];
        for (cols, rows) in [(1, 24), (80, 201), (501, 24), (80, 0)] {
            let spec = PtySpec {
                application: r"C:\Windows\System32\cmd.exe",
                arguments: &[],
                environment: &environment,
                directory: r"C:\",
                cols,
                rows,
                ends_with_owner: false,
            };
            assert!(matches!(
                Process::start(&spec, Arc::new(Signal::default())),
                Err(ProcessError::Invalid)
            ));
        }
    }

    /// The model's environment filter and the platform's environment block compare names the
    /// same way, so the replacement the filter places first is the one the shell gets.
    #[test]
    fn the_filter_and_the_block_compare_names_alike() {
        for name in [
            "PSModulePath",
            "PſModulePath",
            "path",
            "Straße",
            "ǅ",
            "ﬀ",
            "İ",
            "ı",
        ] {
            assert_eq!(
                geppio_core::terminal::environment_key(name),
                geppio_platform::process::environment_key(name),
                "{name}"
            );
        }
    }

    #[test]
    fn the_signal_wakes_once_per_notification() {
        use std::task::{Context, Wake};
        struct Count(std::sync::atomic::AtomicUsize);
        impl Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let count = Arc::new(Count(Default::default()));
        let waker = Waker::from(count.clone());
        let mut cx = Context::from_waker(&waker);
        let signal = Arc::new(Signal::default());
        let mut wait = signal.wait();
        assert!(Pin::new(&mut wait).poll(&mut cx).is_pending());
        signal.notify();
        assert_eq!(count.0.load(Ordering::SeqCst), 1);
        assert!(Pin::new(&mut wait).poll(&mut cx).is_ready());
        assert!(Pin::new(&mut signal.wait()).poll(&mut cx).is_pending());
        // A notification before the wait is kept.
        signal.notify();
        assert!(Pin::new(&mut signal.wait()).poll(&mut cx).is_ready());
    }
}
