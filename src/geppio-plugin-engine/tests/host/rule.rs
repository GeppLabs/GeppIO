//! The project rule: a plugin is never on the path of a keystroke, a frame or scrolling. For
//! these tests a host "frame step" is the part of the host's loop that must never wait on a
//! plugin: the tick, start-up, the person's controls and reading the broker's state. Plugin
//! code runs only in a pump, and a pump is bounded by its deadline. The hostile plugin
//! (`plugins/hostile`) does all it can to get onto that path: every timer it may at the
//! shortest interval, long turns, requests far past its pace, log lines past their limit and as
//! many events as it may, which the audience (`plugins/audience`) takes; the ticker runs
//! beside them, and the computation hog (`plugins/hog-compute`) brings turns as long as their
//! budget. Counted, not timed: no start or delivery happens in a frame step, and none begins
//! after a pump's deadline; the pump's overrun, a whole turn's budget at most, is checked with
//! a generous bound.

use geppio_plugin_api::budget::DEFAULTS;

use super::*;

/// Beyond one turn's budget, what a pump may take past its deadline: the interruption of a
/// turn at its deadline, then reading the frames that turn handed back. Generous.
const SLACK: Duration = Duration::from_secs(1);

#[test]
fn no_plugin_code_runs_in_a_frame_step_and_a_pump_keeps_its_deadline() {
    on_host_thread(|| {
        let mut lab = Lab::with(Options {
            real_monotonic: true,
            ..Options::default()
        });
        let hostile = lab.install(plugin!("hostile"));
        let audience = lab.install(plugin!("audience"));
        let ticker = lab.install(plugin!("ticker"));
        let hog = lab.install(plugin!("hog-compute"));
        let budget = Duration::from_millis(DEFAULTS.event_ms());
        let runs = lab.seen.runs.get();
        lab.host.start_up();
        assert_eq!(lab.seen.runs.get(), runs, "start-up only queues");

        let mut cut_short = 0;
        let mut longest = Duration::ZERO;
        for frame in 0..60 {
            // A frame step.
            let before = lab.seen.runs.get();
            if frame % 5 == 0 {
                // A second passes: every timer of the hostile plugin is due again.
                lab.clock.pass(1_000, 0);
            }
            let _ = lab.host.tick();
            let _ = lab.host.broker().log(hostile).count();
            let _ = lab.host.broker().instance_of(audience);
            let _ = lab.host.broker().ends(hostile).count();
            if frame == 30 {
                lab.host.control().pause(ticker).expect("paused");
            }
            assert_eq!(
                lab.seen.runs.get(),
                before,
                "plugin code ran in frame step {frame}"
            );

            // A pump.
            let begun_before = lab.seen.begun.borrow().len();
            let started = Instant::now();
            // The host reads its clock a moment after `started`: its deadline is a little
            // later than this one, by far less than the tolerance.
            let deadline = started + Duration::from_millis(PUMP_MS);
            if lab.host.pump(PUMP_MS) == Pumped::More {
                cut_short += 1;
            }
            let ended = Instant::now();
            let tolerance = Duration::from_millis(5);
            for at in &lab.seen.begun.borrow()[begun_before..] {
                assert!(*at < deadline + tolerance, "a turn began past the deadline");
            }
            let over = ended.saturating_duration_since(deadline);
            assert!(
                over <= budget + SLACK,
                "frame {frame}: {over:?} past the deadline"
            );
            longest = longest.max(over);
        }
        assert!(longest >= budget / 2, "a pump met a long turn: {longest:?}");
        assert_eq!(lab.ends(hog), vec![EndCause::Breach(Breach::Time); 3]);
        assert!(cut_short > 0, "the hostile plugin kept the pumps busy");
        assert!(lab.seen.runs.get() > 200, "{} runs", lab.seen.runs.get());
        let ends = lab.ends(hostile);
        assert!(
            !ends.iter().any(EndCause::failure),
            "everything it did was refused or dropped: {ends:?}"
        );
        assert!(lab.failures(audience) == 0 && lab.failures(ticker) == 0);

        // Dropping the host stops every handle it held.
        let Lab { host, seen, .. } = lab;
        let live = seen.instances.get() - seen.stops.get();
        assert!(live >= 2, "the hostile plugin and the audience still ran");
        drop(host);
        assert_eq!(seen.stops.get(), seen.instances.get());
    });
}
