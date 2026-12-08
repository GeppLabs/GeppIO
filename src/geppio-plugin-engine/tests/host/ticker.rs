//! The background ticker (`plugins/ticker`): it starts with the host, keeps its counts in its
//! own data, ticks by its timer, is suspended when idle and created again by its next tick with
//! its data, and Stop ends its ticks at once. Its ticks follow the monotonic clock: a wall clock
//! set forward or back suspends nothing and fires nothing in a burst. The time of day it sees
//! is its pump's, even while the wall clock moves within the pump.

use super::*;

const IDLE_MS: u64 = geppio_plugin_host::broker::IDLE_MS;

#[test]
fn the_ticker_lives_by_its_timer_and_its_own_data() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let ticker = lab.install(plugin!("ticker"));
        let mut read = 0;
        lab.start_up();
        assert_eq!(lab.take_lines(ticker, &mut read), ["start 1 startup"]);
        let first = lab.host.broker().instance_of(ticker).expect("running");

        lab.later(999);
        assert!(lab.take_lines(ticker, &mut read).is_empty(), "not yet");
        lab.later(1);
        lab.later(1_000);
        let at = |ms: u64| format!("at {}", WALL_MS + ms);
        assert_eq!(
            lab.take_lines(ticker, &mut read),
            [
                format!("tick 1 {} moved 0", at(1_000)),
                format!("tick 2 {} moved 0", at(2_000)),
            ]
        );

        // Its timer is not work: idle for 30 s, it is suspended, and the tick due then starts
        // a new instance, which finds its data.
        for _ in 0..(IDLE_MS / 1_000 - 2) {
            lab.later(1_000);
        }
        assert_eq!(lab.ends(ticker), [EndCause::Idle]);
        let second = lab
            .host
            .broker()
            .instance_of(ticker)
            .expect("started again");
        assert_ne!(second, first);
        let lines = lab.take_lines(ticker, &mut read);
        assert_eq!(lines.len(), 29, "{lines:?}");
        assert!(lines.contains(&"start 2 demand".to_owned()), "{lines:?}");
        let last = format!("tick 30 {} moved 0", at(IDLE_MS));
        assert_eq!(
            lines.last(),
            Some(&last),
            "the tick due as it was suspended"
        );

        // Stop ends it and its ticks at once.
        lab.host.control().stop(ticker).expect("stopped");
        lab.drain();
        assert_eq!(lab.host.broker().instance_of(ticker), None);
        assert_eq!(lab.ends(ticker).last(), Some(&EndCause::Stopped));
        for _ in 0..5 {
            lab.later(1_000);
        }
        assert!(
            lab.take_lines(ticker, &mut read).is_empty(),
            "no tick after Stop"
        );
        assert_eq!(lab.host.broker().instance_of(ticker), None);
        assert!(lab.ends(ticker).iter().all(|cause| !cause.failure()));
    });
}

#[test]
fn the_wall_clock_jumping_moves_neither_its_ticks_nor_its_idle_time() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let ticker = lab.install(plugin!("ticker"));
        let mut read = 0;
        lab.start_up();
        let _ = lab.take_lines(ticker, &mut read);
        let first = lab.host.broker().instance_of(ticker);
        const YEAR: u64 = 365 * 24 * 3_600 * 1_000;
        for (n, wall) in [WALL_MS + YEAR, WALL_MS - YEAR, WALL_MS + 10 * YEAR, WALL_MS]
            .into_iter()
            .enumerate()
        {
            lab.clock.set_wall(Time::from_millis(wall));
            lab.later(1_000);
            let lines = lab.take_lines(ticker, &mut read);
            // `later` moved the wall clock a second on from where it was set.
            let expected = format!("tick {} at {} moved 0", n + 1, wall + 1_000);
            assert_eq!(
                lines,
                [expected],
                "jump {n}: one tick, at the time of day set"
            );
        }
        assert_eq!(lab.host.broker().instance_of(ticker), first, "not idle");
        assert!(lab.ends(ticker).is_empty());
    });
}

/// The wall clock here moves a second at each reading, so a host that read it for each
/// delivery would show the tick's time moving while it awaits its data; it reads it once per
/// pump.
#[test]
fn the_time_of_day_is_the_pumps_through_every_delivery() {
    on_host_thread(|| {
        let mut lab = Lab::with(Options {
            racing_wall: true,
            ..Options::default()
        });
        let ticker = lab.install(plugin!("ticker"));
        lab.start_up();
        for _ in 0..3 {
            lab.later(1_000);
        }
        let ticks: Vec<String> = lab
            .lines(ticker)
            .into_iter()
            .filter(|line| line.starts_with("tick "))
            .collect();
        assert_eq!(ticks.len(), 3, "{ticks:?}");
        let mut last = 0;
        for line in ticks {
            assert!(line.ends_with(" moved 0"), "{line}");
            let at: u64 = line
                .split(' ')
                .nth(3)
                .and_then(|at| at.parse().ok())
                .expect("the time it saw");
            assert!(at > last + 1_000, "the clock moved between pumps: {line}");
            last = at;
        }
    });
}
