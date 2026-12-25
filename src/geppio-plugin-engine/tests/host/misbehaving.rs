//! Plugins that misbehave at start: code that never returns, memory past the cap, a source
//! that does not compile, an exception, requests without an end; and a time breach whose thread
//! did not compute, which is slowness. The host stays responsive throughout. The test clock
//! reports the thread as computing all the time that passes, so these breaches are the plugin's
//! on any machine; one test reads the real processor time.

use geppio_plugin_api::budget::DEFAULTS;

use super::*;

/// Code that never returns is interrupted at its event budget (a time breach, a failure); the
/// host goes on and another plugin in it runs.
#[test]
fn a_loop_at_start_is_a_time_breach_and_the_host_stays_responsive() {
    let (hog, ticker) = on_host_thread(|| {
        let mut lab = Lab::new();
        let hog = lab.install_code("acme.hog", "for (;;) {}");
        let ticker = lab.install(plugin!("ticker"));
        let started = Instant::now();
        lab.start_up();
        let took = started.elapsed();
        lab.later(1_000);
        assert!(took < Duration::from_secs(20), "{took:?}");
        (lab.ends(hog), lab.lines(ticker))
    });
    assert_eq!(hog, [EndCause::Breach(Breach::Time)]);
    assert!(EndCause::Breach(Breach::Time).failure());
    assert_eq!(ticker[0], "start 1 startup");
    assert!(ticker[1].starts_with("tick 1 at "), "{ticker:?}");
}

/// Memory past the cap is a memory breach, decided by the host, even when the code catches
/// its out-of-memory error.
#[test]
fn growth_past_the_memory_budget_is_a_memory_breach() {
    let (ends, lines) = on_host_thread(|| {
        let mut lab = Lab::new();
        let greedy = lab.install_code(
            "acme.greedy",
            "const kept = [];\n\
             try { for (;;) kept.push(new Array(100000).fill(1)); }\n\
             catch (error) { geppio.log.info('caught'); }\n\
             for (;;) {}",
        );
        lab.start_up();
        (lab.ends(greedy), lab.lines(greedy))
    });
    assert_eq!(ends, [EndCause::Breach(Breach::Memory)]);
    assert!(lines.is_empty(), "its code never caught it");
}

/// A source that does not compile is a failed start.
#[test]
fn a_syntax_error_is_a_failed_start() {
    let ends = on_host_thread(|| {
        let mut lab = Lab::new();
        let broken = lab.install_code("acme.broken", "export const = ;");
        lab.start_up();
        assert_eq!(lab.host.broker().instance_of(broken), None);
        lab.ends(broken)
    });
    assert_eq!(ends, [EndCause::Breach(Breach::Trap)]);
}

/// An exception at start is a failed start carrying the plugin's own text.
#[test]
fn an_exception_at_start_is_a_failed_start_with_its_text() {
    let (ends, lines) = on_host_thread(|| {
        let mut lab = Lab::new();
        let thrower = lab.install_code(
            "acme.thrower",
            "geppio.log.info('about to fail');\nthrow new Error('boom');",
        );
        lab.start_up();
        (lab.ends(thrower), lab.lines(thrower))
    });
    match ends.as_slice() {
        [EndCause::StartFailed(text)] => assert_eq!(text.raw(), "Error: boom"),
        other => panic!("{other:?}"),
    }
    assert_eq!(lines, ["about to fail"]);
}

/// A thousand requests more for each answer taken: past the pace they wait in the plugin's own
/// memory, so that is what it breaks, a failure. What it logged before that was read, and the
/// plugin beside it runs.
#[test]
fn a_plugin_that_never_stops_asking_is_ended() {
    let (ends, lines, beside) = on_host_thread(|| {
        let mut lab = Lab::new();
        let asker = lab.install_code(
            "acme.asker",
            "geppio.log.info('before');\n\
             function ask() {\n\
               for (let i = 0; i < 1000; i++) geppio.storage.keys().then(ask, ask);\n\
             }\n\
             ask();",
        );
        let calm = lab.install_code("acme.calm", "geppio.log.info('here');");
        lab.start_up();
        (lab.ends(asker), lab.lines(asker), lab.lines(calm))
    });
    assert_eq!(ends, [EndCause::Breach(Breach::Memory)]);
    assert_eq!(lines, ["before"]);
    assert_eq!(beside, ["here"]);
}

/// The same loop, on a thread whose processor time did not move (as when the machine was busy
/// or asleep): the deadline passed without the plugin computing, so it is slowness, never a
/// failure, however often.
#[test]
fn a_time_breach_the_thread_did_not_compute_is_slowness() {
    let (ends, run) = on_host_thread(|| {
        let mut lab = Lab::with(Options {
            processor: Processor::Frozen,
            ..Options::default()
        });
        let hog = lab.install_code("acme.hog", "for (;;) {}");
        for _ in 0..3 {
            lab.start_up();
        }
        (lab.ends(hog), lab.run_state(hog))
    });
    assert_eq!(ends, vec![EndCause::Slow; 3]);
    assert_eq!(run, Some(Run::Enabled), "never suspended");
}

/// The same loop with the thread's real processor time: whether its breach is the plugin's
/// depends on how much of the processor this thread got, so the test checks the rule's
/// outcome against what the thread computed, whichever side it fell on. On a machine busy
/// enough to starve the thread, it is slowness, and says so.
#[test]
fn a_time_breach_on_the_real_processor_clock_follows_the_rule() {
    let (ends, computed_us) = on_host_thread(|| {
        let mut lab = Lab::with(Options {
            processor: Processor::Real,
            ..Options::default()
        });
        let hog = lab.install_code("acme.hog", "for (;;) {}");
        let before = SystemClock::new().thread_us().expect("processor time");
        lab.start_up();
        let after = SystemClock::new().thread_us().expect("processor time");
        (lab.ends(hog), after.saturating_sub(before))
    });
    let half_us = DEFAULTS.event_ms() * 1_000 / 2;
    match ends.as_slice() {
        // The turn is within what this thread computed around it.
        [EndCause::Breach(Breach::Time)] => assert!(computed_us >= half_us, "{computed_us} us"),
        [EndCause::Slow] => {
            println!("the machine was busy: the thread computed {computed_us} us of its 2 s")
        }
        other => panic!("{other:?}"),
    }
    if computed_us < half_us {
        assert_eq!(ends, [EndCause::Slow], "{computed_us} us is less than half");
    }
}

/// On the machine's own clocks, a turn cut short at its budget is charged to the plugin's time
/// share by the host's own measure: the runtime reports nothing for a turn that breached.
#[test]
fn the_host_charges_a_real_turn_by_its_own_measure() {
    let computed_us = on_host_thread(|| {
        let mut host = PluginHost::new(
            Broker::new(setup(GrantStore::new())),
            EngineRuntime::new(engine()),
            Box::new(SystemClock::new()),
        );
        let manifest = manifest::parse(
            br#"{"kind": "geppio-plugin", "version": 1, "api": "1.0", "id": "acme.hog",
                "name": {"en": "Test"}, "pluginVersion": "1.0.0", "entry": "main.js",
                "activation": "startup", "capabilities": [], "exposes": [], "consumes": []}"#,
        )
        .expect("a manifest");
        let hog = installation_of(&manifest, 1);
        host.control()
            .install(hog.clone(), manifest, b"for (;;) {}".to_vec())
            .expect("installed");
        host.start_up();
        for _ in 0..1_000 {
            if host.pump(PUMP_MS) == Pumped::Done {
                break;
            }
        }
        let now = host.now();
        host.broker().computed_us(hog.id(), now)
    });
    assert!(
        computed_us >= DEFAULTS.event_ms() * 1_000,
        "{computed_us} us"
    );
}
