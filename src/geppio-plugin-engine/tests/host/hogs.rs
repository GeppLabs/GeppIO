//! The hogs (`plugins/hog-*`): computation, memory, messages (more requests at once than a turn
//! may hold; and requests past the pace with log lines past their limit) and storage. The first
//! two are stopped within their budget with the cause recorded, while the host and another plugin
//! go on; three real breaches suspend a plugin, requests that wait or are refused do not.

use geppio_plugin_api::Budget;
use geppio_plugin_host::activity::Verdict;

use super::pace::unhurried;
use super::*;

/// How many of `installation`'s requests were judged so.
fn judged(lab: &Lab, installation: InstallationId, verdict: &Verdict) -> u64 {
    lab.host
        .broker()
        .grants()
        .activity(installation)
        .map_or(0, |log| {
            log.decisions()
                .filter(|entry| entry.verdict == *verdict)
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
        for hog in [compute, memory] {
            assert_eq!(lab.run_state(hog), Some(Run::Suspended));
            assert_eq!(lab.host.broker().instance_of(hog), None);
        }
        assert!(lab.lines(memory).is_empty(), "its code never carried on");
        // The ticker ticked every second meanwhile.
        let ticks = lab.lines(ticker);
        assert_eq!(ticks.len(), 5, "{ticks:?}");
        assert!(ticks[4].starts_with("tick 4 at "));
        assert_eq!(lab.failures(ticker), 0);
    });
}

/// The author of the messages hog reads why it is slow, though it logged all that it may. The time
/// passes as the plugins' thread lives it, which wakes as soon as a request is made up for.
#[test]
fn a_plugin_that_logs_all_it_may_reads_why_it_waits() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let messages = lab.install(plugin!("hog-messages"));
        lab.start_up();
        lab.later(1_000);
        let own = lab.lines(messages);
        assert_eq!(own.len(), 100, "as many lines as it may write at once");
        for _ in 0..150 {
            lab.later(17);
        }
        let lines = lab.lines(messages).into_iter();
        let why = "requests came faster than 60 a second";
        let told: Vec<String> = lines.filter(|line| line.contains(why)).collect();
        assert!(
            matches!(&*told, [one] if one.starts_with("61 ")),
            "{told:?}"
        );
        assert_eq!(lab.ends(messages), []);
    });
}

/// However far past its pace a plugin asks, it waits for its answers and has them all.
#[test]
fn requests_that_wait_or_are_refused_never_suspend_a_plugin() {
    on_host_thread(|| {
        let mut lab = Lab::new();
        let flood = lab.install(plugin!("hog-flood"));
        let messages = lab.install(plugin!("hog-messages"));
        let storage = lab.install(plugin!("hog-storage"));
        lab.start_up();
        let hogs = [flood, messages, storage];
        let first = hogs.map(|hog| lab.host.broker().instance_of(hog));
        for _ in 0..4 {
            lab.later(1_000);
        }
        unhurried(&mut lab);
        // What it and the timer itself asked, each once and none refused; the log lines past their
        // limit are dropped and counted.
        for (hog, asked, done) in [
            (flood, 4 * 1_100, "answered: 1100"),
            (messages, 4 * 200, "answered: 200"),
        ] {
            let answered = lab.lines(hog).iter().filter(|line| *line == done).count();
            assert_eq!(answered, 4, "{done}");
            assert_eq!(judged(&lab, hog, &Verdict::Allowed), asked + 1, "{done}");
        }
        assert!(lab.host.broker().log_dropped(messages) > 0);
        // The storage hog's data stops at its quota: 17 values of 60,002 bytes fit in 1 MiB.
        assert_eq!(
            lab.lines(storage),
            vec!["refused at 17: budgetExceeded storage"; 4]
        );
        let full = Verdict::Refused(Budget::Storage);
        assert_eq!(judged(&lab, storage, &full), 4);
        for (hog, first) in hogs.into_iter().zip(first) {
            assert_eq!(lab.run_state(hog), Some(Run::Enabled));
            assert!(lab.ends(hog).is_empty(), "never ended");
            assert_eq!(lab.host.broker().instance_of(hog), first);
        }
    });
}
