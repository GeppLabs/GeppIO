//! The clock of a scan that a window started, read from the executor that runs it: the system's in
//! the application, and in a test the one that goes on when the test says so, whatever the machine
//! does meanwhile.
use std::time::Instant;

use geppio_core::search::scan::Clock;
use gpui::BackgroundExecutor;

pub struct ExecutorClock {
    executor: BackgroundExecutor,
    start: Instant,
}

impl ExecutorClock {
    pub fn start(executor: &BackgroundExecutor) -> Self {
        Self {
            executor: executor.clone(),
            start: executor.now(),
        }
    }
}

impl Clock for ExecutorClock {
    fn elapsed_ms(&self) -> u64 {
        (self.executor.now() - self.start).as_millis() as u64
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    fn the_clock_goes_on_with_the_executor(cx: &mut TestAppContext) {
        let clock = ExecutorClock::start(&cx.executor());
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(clock.elapsed_ms(), 0);
        cx.executor().advance_clock(Duration::from_millis(250));
        assert_eq!(clock.elapsed_ms(), 250);
    }
}
