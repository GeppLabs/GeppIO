//! The four hogs (`plugins/hog-*`): computation, memory, messages (more requests in one turn
//! than a turn may hold; and requests past the rate with log lines past their limit) and
//! storage. Each is stopped within its budget with its cause recorded, while the host and
//! another plugin go on; three real breaches suspend a plugin, refused requests never do.

use geppio_plugin_api::Budget;
use geppio_plugin_host::activity::Verdict;

use super::*;

/// How many of `installation`'s requests were refused by `budget`.
fn refused(lab: &Lab, installation: InstallationId, budget: Budget) -> u64 {
    lab.host
        .broker()
        .grants()
        .activity(installation)
        .map_or(0, |log| {
            log.decisions()
                .filter(|entry| entry.verdict == Verdict::Refused(budget))
                .map(|entry| entry.count)
                .sum()
        })
}

#[test]
fn each_hog_is_stopped_within_its_budget_and_three_real_breaches_suspend_it() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let compute = lab.install(plugin!("hog-compute"));
        let memory = lab.install(plugin!("hog-memory"));
        let flood = lab.install(plugin!("hog-flood"));
        let ticker = lab.install(plugin!("ticker"));
        lab.start_up();
        let mut slowest = Duration::ZERO;
        for _ in 0..4 {
            let started = Instant::now();
            lab.later(1_000);
            slowest = slowest.max(started.elapsed());
        }
        // Each second's work is bounded: the computation hog's turn ends at its 2 s budget.
        assert!(slowest < Duration::from_secs(30), "{slowest:?}");
        assert_eq!(lab.ends(compute), vec![EndCause::Breach(Breach::Time); 3]);
        assert_eq!(lab.ends(memory), vec![EndCause::Breach(Breach::Memory); 3]);
        assert_eq!(lab.ends(flood), vec![EndCause::Flood; 3]);
        for hog in [compute, memory, flood] {
            assert_eq!(lab.run_state(hog), Some(Run::Suspended));
            assert_eq!(lab.host.broker().instance_of(hog), None);
        }
        assert!(lab.lines(memory).is_empty(), "its code never carried on");
        assert!(lab.lines(flood).is_empty(), "none of its frames was read");
        // The ticker ticked every second meanwhile.
        let ticks = lab.lines(ticker);
        assert_eq!(ticks.len(), 5, "{ticks:?}");
        assert!(ticks[4].starts_with("tick 4 at "));
        assert_eq!(lab.failures(ticker), 0);
    });
}

#[test]
fn refused_requests_never_suspend_a_plugin() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let messages = lab.install(plugin!("hog-messages"));
        let storage = lab.install(plugin!("hog-storage"));
        lab.start_up();
        let (first_messages, first_storage) = (
            lab.host.broker().instance_of(messages),
            lab.host.broker().instance_of(storage),
        );
        for _ in 0..4 {
            lab.later(1_000);
        }
        // Past the burst of 120, the rest of each 200 is refused for its rate; log lines past
        // their limit are dropped and counted.
        assert!(refused(&lab, messages, Budget::Rate) >= 4 * 80);
        assert!(lab.host.broker().log_dropped(messages) > 0);
        // The storage hog's data stops at its quota: 17 values of 60,002 bytes fit in 1 MiB.
        assert_eq!(
            lab.lines(storage),
            vec!["refused at 17: budgetExceeded storage"; 4]
        );
        assert_eq!(refused(&lab, storage, Budget::Storage), 4);
        for (hog, first) in [(messages, first_messages), (storage, first_storage)] {
            assert_eq!(lab.run_state(hog), Some(Run::Enabled));
            assert!(lab.ends(hog).is_empty(), "never ended");
            assert_eq!(lab.host.broker().instance_of(hog), first);
        }
    });
}
