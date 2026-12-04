//! Request lines: a bounded line reader for the reader thread, and the queue between that
//! thread and the UI thread, whose receiving side is a future (the UI never polls it in a
//! loop: the sender wakes the waiting task).
use std::{
    collections::VecDeque,
    future::Future,
    io::{BufRead, ErrorKind},
    pin::Pin,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll, Waker},
};

/// One line read from the input.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Text(String),
    /// Longer than the limit; its bytes were discarded.
    Oversized,
    /// Not UTF-8.
    NotUtf8,
}

/// Reads `reader` to its end, handing each line to `sink`; a line longer than `max` bytes is
/// discarded whole (never held in memory) and handed on as [`Line::Oversized`]. A carriage
/// return before the line feed is dropped. Stops at the end of the input, at a read error or
/// when `sink` returns `false`.
pub fn read_lines(mut reader: impl BufRead, max: usize, mut sink: impl FnMut(Line) -> bool) {
    let mut line = Vec::new();
    let mut oversized = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if available.is_empty() {
            if oversized {
                sink(Line::Oversized);
            } else if !line.is_empty() {
                sink(finish(line));
            }
            return;
        }
        let (chunk, newline) = match available.iter().position(|&b| b == b'\n') {
            Some(at) => (&available[..at], true),
            None => (available, false),
        };
        if !oversized {
            if line.len() + chunk.len() > max {
                oversized = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(chunk);
            }
        }
        let used = chunk.len() + usize::from(newline);
        reader.consume(used);
        if newline {
            let item = if oversized {
                Line::Oversized
            } else {
                finish(std::mem::take(&mut line))
            };
            oversized = false;
            if !sink(item) {
                return;
            }
        }
    }
}

fn finish(mut bytes: Vec<u8>) -> Line {
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    String::from_utf8(bytes).map_or(Line::NotUtf8, Line::Text)
}

/// Lines waiting for the UI at most; the reader thread waits while the queue is full.
const MAX_PENDING: usize = 16;

#[derive(Default)]
struct Shared {
    items: VecDeque<Line>,
    /// The sender is gone: no line will come.
    closed: bool,
    /// The receiver is gone: no line will be taken.
    gone: bool,
    waker: Option<Waker>,
}

#[derive(Default)]
struct Queue {
    shared: Mutex<Shared>,
    space: Condvar,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The reader thread's end. Dropping it closes the queue.
pub struct Sender(Arc<Queue>);

/// The UI's end.
pub struct Receiver(Arc<Queue>);

/// A new, empty queue.
pub fn queue() -> (Sender, Receiver) {
    let queue = Arc::new(Queue::default());
    (Sender(queue.clone()), Receiver(queue))
}

impl Sender {
    /// Queues `line`, waiting while the queue is full; `false` once the receiver is gone.
    pub fn send(&self, line: Line) -> bool {
        let mut shared = self.0.lock();
        while shared.items.len() >= MAX_PENDING && !shared.gone {
            shared = self
                .0
                .space
                .wait(shared)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if shared.gone {
            return false;
        }
        shared.items.push_back(line);
        if let Some(waker) = shared.waker.take() {
            waker.wake();
        }
        true
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        let mut shared = self.0.lock();
        shared.closed = true;
        if let Some(waker) = shared.waker.take() {
            waker.wake();
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        // A sender waiting for space sees the receiver gone.
        self.0.lock().gone = true;
        self.0.space.notify_all();
    }
}

impl Receiver {
    /// The next line, or `None` once the input ended and every line was taken.
    pub fn next(&self) -> Next<'_> {
        Next(self)
    }
}

/// The future of [`Receiver::next`].
pub struct Next<'a>(&'a Receiver);

impl Future for Next<'_> {
    type Output = Option<Line>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Line>> {
        let queue = &self.0.0;
        let mut shared = queue.lock();
        if let Some(line) = shared.items.pop_front() {
            queue.space.notify_all();
            return Poll::Ready(Some(line));
        }
        if shared.closed {
            return Poll::Ready(None);
        }
        shared.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}
