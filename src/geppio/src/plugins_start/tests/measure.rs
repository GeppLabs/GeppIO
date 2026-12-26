//! What the plugins cost, printed by tests that are run by hand, each alone in its process and on
//! an optimised build (`docs/development/testing.md`).

use std::time::Instant;

use super::*;
use crate::writes::EXIT_BOUND;

/// The private memory of this process, in bytes.
fn private() -> i64 {
    let memory = geppio_platform::process_memory().expect("the memory");
    i64::try_from(memory.private_bytes).expect("a size")
}

/// What `work` gives, and the most private memory while it ran, above `before`.
fn peak<T>(before: i64, work: impl FnOnce() -> T) -> (T, i64) {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut most = 0;
            while !done.load(Ordering::Acquire) {
                most = most.max(private());
            }
            most
        });
        let given = work();
        done.store(true, Ordering::Release);
        (given, watch.join().expect("it ends") - before)
    })
}

/// A plugin that says that it is there and does nothing else, the `n`th of them.
fn idle(n: u8) -> Installed {
    let text =
        include_str!("../../../../geppio-plugin-engine/tests/plugins/ticker/geppio-plugin.json");
    let text = text.replace("acme.ticker", &format!("acme.idle{n}"));
    installed(text.as_bytes(), b"geppio.log.info('ready');", n)
}

/// Starts `all`, and waits until each says that it is ready.
fn ready(plugins: &Plugins, folder: &Folder, all: &[Installed]) {
    let start = folder.shown(had(all.to_vec()));
    run(plugins, start, Engine::load).expect("started");
    for one in all {
        log(plugins, one, |line| line == "ready");
    }
}

/// The first start of a process, as a person has it, and what stays: with a plugin that is idle,
/// once it sleeps, and once the plugins are over.
#[test]
#[ignore = "a measurement, run by hand, alone in its process, on an optimised build"]
fn measure_the_memory_of_the_plugins() {
    let folder = Folder::new();
    let plugins = Plugins::default();
    let one = idle(1);
    let before = private();
    start(&plugins, Had::default(), both(&folder), Locale::En).expect("nothing to do");
    println!("private, with no plugin: {:+}", private() - before);
    let from = Instant::now();
    let ((), most) = peak(before, || {
        ready(&plugins, &folder, std::slice::from_ref(&one))
    });
    println!("from the start to its first line: {:?}", from.elapsed());
    println!("private, at most until then: {most:+}");
    println!("private, with one idle plugin: {:+}", private() - before);
    let id = one.installation.id();
    let from = Instant::now();
    loop {
        assert!(plugins.changed().hold(PATIENCE), "it never sleeps");
        if plugins.take().changed.contains(&id) && from.elapsed().as_secs() > 25 {
            break;
        }
    }
    println!(
        "private, once it sleeps, after {:?}: {:+}",
        from.elapsed(),
        private() - before
    );
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    println!("private, once they are over: {:+}", private() - before);
}

#[test]
#[ignore = "a measurement, run by hand, alone in its process, on an optimised build"]
fn measure_ten_plugins() {
    let folder = Folder::new();
    let plugins = Plugins::default();
    let all: Vec<Installed> = (1..=10).map(idle).collect();
    let before = private();
    let from = Instant::now();
    let ((), most) = peak(before, || ready(&plugins, &folder, &all));
    println!("ten plugins, all ready: {:?}", from.elapsed());
    println!("private, at most until then: {most:+}");
    println!("private, with ten idle plugins: {:+}", private() - before);
    assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    println!("private, once they are over: {:+}", private() - before);
}

/// How long closing the application waits for the plugins, whatever they do then.
#[test]
#[ignore = "a measurement, run by hand, alone in its process, on an optimised build"]
fn measure_the_end_of_the_plugins() {
    let folder = Folder::new();
    let mut busy = idle(2);
    busy.code = Arc::from(&b"geppio.log.info('ready'); for (;;) {}"[..]);
    let ends = |what: &str, plugins: &Plugins| {
        let from = Instant::now();
        let in_time = plugins.leave(Some(&folder.writer), EXIT_BOUND);
        println!("{what}: {:?}, in time: {in_time}", from.elapsed());
        assert!(plugins.leave(Some(&folder.writer), PATIENCE) || !in_time);
    };
    for _ in 0..5 {
        let plugins = Plugins::default();
        start(&plugins, had(vec![idle(1)]), both(&folder), Locale::En).expect("started");
        ends("while they start", &plugins);
        let plugins = Plugins::default();
        ready(&plugins, &folder, &[idle(1)]);
        ends("while they are idle", &plugins);
    }
    let plugins = Plugins::default();
    let start = folder.shown(had(vec![busy]));
    run(&plugins, start, Engine::load).expect("started");
    // Its first turn never settles, so nothing it says is told: the thread is in it by now.
    std::thread::sleep(Duration::from_secs(1));
    ends("while one computes without end", &plugins);
}

/// How often the window is woken by a plugin that does something each second, in ten.
#[test]
#[ignore = "a measurement, run by hand, alone in its process, on an optimised build"]
fn measure_the_wakes_of_a_ticking_plugin() {
    let folder = Folder::new();
    for shown in [false, true] {
        let plugins = Plugins::default();
        let start = Start {
            shown,
            ..folder.shown(had(vec![ticker()]))
        };
        run(&plugins, start, Engine::load).expect("started");
        let (from, signal) = (Instant::now(), plugins.changed());
        let ten = Duration::from_secs(10);
        let mut wakes = 0;
        while signal.hold(ten.saturating_sub(from.elapsed())) {
            wakes += 1;
            let _ = plugins.take();
        }
        println!("shown: {shown}, wakes in {:?}: {wakes}", from.elapsed());
        assert!(plugins.leave(Some(&folder.writer), PATIENCE));
    }
}

fn both(folder: &Folder) -> (Profile, Writer) {
    folder.both().expect("a folder")
}
