//! A wake-up from any thread for one task, which awaits it instead of polling: how a thread of its
//! own says to the interface that it has something. It draws nothing and names no part, so the
//! modules that touch the disk use it too.
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};

/// A wake-up for one task: set by any thread, awaited by that task.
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

    /// Holds this thread until the signal is marked, at most `patience`; whether it was. For a
    /// test that waits for a thread, without a task.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold(self: &Arc<Self>, patience: std::time::Duration) -> bool {
        struct Unpark(std::thread::Thread);
        impl std::task::Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = std::task::Context::from_waker(&waker);
        let mut wait = self.wait();
        let late = std::time::Instant::now() + patience;
        while Pin::new(&mut wait).poll(&mut cx).is_pending() {
            let left = late.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            std::thread::park_timeout(left);
        }
        true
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake};

    use super::*;

    #[test]
    fn the_signal_wakes_once_per_notification() {
        struct Count(AtomicUsize);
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
