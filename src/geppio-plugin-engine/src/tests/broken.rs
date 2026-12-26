//! A defect on the ticker's thread. Without the ticker no deadline ever comes, so code that loops
//! would hold the plugins' thread for as long as the application runs.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use geppio_plugin_host::Breach;

use super::*;
use crate::ticker::{TICKER_THREAD, on_panic};

/// What the runtime is given to run.
fn launch<'a>(manifest: &'a Manifest, code: &'a str) -> Launch<'a> {
    Launch {
        manifest,
        code: code.as_bytes(),
        budgets: DEFAULTS,
    }
}

/// `defect` on the ticker's thread while code loops: the code that runs then is stopped at once,
/// nothing runs after it, and the runtime says so: the host on it ends.
fn nothing_goes_on_after(defect: impl Fn() + Send + Sync + 'static) {
    let fails = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&fails);
    let engine = Engine::beside(move || {
        if std::thread::current().name() == Some(TICKER_THREAD) && told.load(Ordering::SeqCst) {
            defect();
        }
        Instant::now()
    });
    let (tell, ended) = channel();
    // On a thread of its own: code that nothing stops would hold the test.
    std::thread::spawn(move || {
        let manifest = test_manifest();
        let mut runtime = EngineRuntime::new(Arc::new(engine));
        let mut start = |code| runtime.start(launch(&manifest, code), wall());
        let mut loops = start("for (;;) {}").expect("the instance starts");
        assert!(!runtime.broken());
        fails.store(true, Ordering::SeqCst);
        let turn = runtime.deliver(&mut loops, &init(DEFAULTS), wall());
        let next = runtime.start(launch(&manifest, "geppio.log.info('one');"), wall());
        let _ = tell.send((turn.end(), next.err(), runtime.broken()));
    });
    let ended = ended.recv_timeout(Duration::from_secs(60));
    let time = TurnEnd::Breach(Breach::Time);
    assert_eq!(ended, Ok((time, Some(Breach::Trap), true)));
}

#[test]
fn nothing_goes_on_once_the_ticker_failed() {
    nothing_goes_on_after(|| panic!("a defect of the ticker"));
}

/// The panic hook runs before the thread gets to contain its defect, and the report it writes may
/// wait for the disk without end: neither what runs nor the plugins' thread waits for it.
#[test]
fn nothing_goes_on_while_the_report_is_written() {
    let (written, writes) = channel::<()>();
    let writes = Mutex::new(writes);
    nothing_goes_on_after(move || {
        on_panic();
        let _ = writes.lock().expect("one ticker").recv();
    });
    drop(written);
}
