//! How long a plugin in view, or one with a timer, waits after a slow machine ended it: longer each
//! time, and what makes the next wait the first one again.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::Event;

use super::desk::*;
use super::*;
use crate::broker::{Due, EndCause, Placement, RESTART_WAITS_MS, Run, SLOW_WAIT_MAX_MS};

/// An hour, in ms.
const HOUR: u64 = 3_600_000;

fn running(desk: &Desk) -> Option<InstanceId> {
    desk.broker.instance_of(desk.agents)
}

/// Ends the run of `desk` at `ms` because the machine was slow, and gives how long the tick waits
/// before it starts another.
fn waits(desk: &mut Desk, ms: u64) -> u64 {
    let run = running(desk).unwrap();
    desk.broker.end(run, EndCause::Slow, at(ms));
    let due = desk.broker.wakes_at(desk.agents).unwrap();
    due.since(at(ms).monotonic)
}

/// Ends its runs `times` times for that, each as soon as it started: the moment the last started.
fn slowed(desk: &mut Desk, times: u32) -> u64 {
    let mut ms = 0;
    for _ in 0..times {
        ms += waits(desk, ms);
        desk.broker.tick(at(ms));
        assert!(running(desk).is_some(), "started after its wait");
    }
    ms
}

fn in_view() -> Desk {
    let mut desk = Desk::new();
    desk.place("agents", Placement::Shown, now());
    desk
}

/// Each start makes a busy machine busier, and nobody asked for it: the waits double, up to ten
/// minutes, however often it happens, and it is never suspended for it.
#[test]
fn a_slow_plugin_in_view_waits_longer_each_time() {
    let mut desk = in_view();
    let [_, first] = RESTART_WAITS_MS;
    let mut ms = 0;
    for turn in 0..40 {
        let wait = waits(&mut desk, ms);
        let doubled = first.saturating_mul(2_u64.saturating_pow(turn));
        assert_eq!(wait, doubled.min(SLOW_WAIT_MAX_MS), "{turn}");
        desk.broker.tick(at(ms + wait - 1));
        assert_eq!(running(&desk), None, "{turn}");
        ms += wait;
        desk.broker.tick(at(ms));
        assert!(running(&desk).is_some(), "{turn}");
    }
    assert_eq!(desk.broker.run_state(desk.agents), Some(Run::Enabled));
}

/// A machine that had time again, and a person who wants the plugin now: the next slow end is the
/// first one.
#[test]
fn a_good_run_or_an_act_forgets_the_slow_ends() {
    type Between = fn(&mut Desk, u64) -> u64;
    let [_, first] = RESTART_WAITS_MS;
    let cases: [(&str, Between, u64); 6] = [
        ("nothing", |_, ms| ms, 8 * first),
        (
            "a run a little shorter",
            |_, ms| ms + SLOW_WAIT_MAX_MS - 1,
            8 * first,
        ),
        (
            "a run as long as the longest wait",
            |_, ms| ms + SLOW_WAIT_MAX_MS,
            first,
        ),
        (
            "a run that ended otherwise",
            |desk, ms| {
                let run = running(desk).unwrap();
                desk.broker.end(run, EndCause::Narrowed, at(ms));
                // It waits for the last slow end, once more the first one.
                let due = desk.broker.wakes_at(desk.agents);
                let ms = ms.max(due.unwrap().since(now().monotonic));
                desk.broker.tick(at(ms));
                ms
            },
            first,
        ),
        (
            "an act",
            |desk, ms| {
                desk.does("agents", click("send"), at(ms));
                ms
            },
            first,
        ),
        (
            "their word while it waits",
            |desk, ms| {
                waits(desk, ms);
                desk.broker.pause(desk.agents, at(ms)).unwrap();
                desk.broker.resume(desk.agents).unwrap();
                desk.broker.tick(at(ms));
                ms
            },
            first,
        ),
    ];
    for (name, between, wait) in cases {
        let mut desk = in_view();
        let ms = slowed(&mut desk, 3);
        let ms = between(&mut desk, ms);
        assert_eq!(waits(&mut desk, ms), wait, "{name}");
    }
}

/// A plugin with a timer of a second, which it set in its first run and which fires again `every` so
/// often; `shown` says whether it has an area in view.
fn timed(shown: bool, every: Option<u64>) -> Desk {
    let mut desk = if shown { in_view() } else { Desk::new() };
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    desk.takes(&guest, now());
    let timer = MethodCall::TimerSet {
        name: Name::parse("tick").unwrap(),
        after_ms: 1_000,
        every_ms: every,
    };
    assert!(desk.ask(&mut guest, timer, now()).is_ok());
    desk
}

/// The same with a timer of every second.
fn ticking(shown: bool) -> Desk {
    timed(shown, Some(1_000))
}

/// How many timers' events the run of `desk`, which starts at `ms`, takes.
fn fired(desk: &mut Desk, ms: u64) -> usize {
    let guest = Guest::start_at(&mut desk.broker, desk.agents, at(ms));
    let frames = std::iter::from_fn(|| guest.next(&mut desk.broker, at(ms)));
    let timer = |frame: &ToGuest| matches!(frame, ToGuest::Event(Event::Timer { .. }));
    frames.filter(timer).count()
}

/// A timer that repeats would start it again at once each time, and undo the wait: it stays due
/// until the wait is over, and nothing is due before that. It fires once then, however often it
/// would have in the meantime.
#[test]
fn a_timer_of_a_slow_plugin_waits_with_it() {
    for shown in [false, true] {
        let mut desk = ticking(shown);
        let [_, first] = RESTART_WAITS_MS;
        let mut ms = 0;
        for turn in 0..3 {
            let run = running(&desk).unwrap();
            desk.broker.end(run, EndCause::Slow, at(ms));
            let wait = first << turn;
            for early in [1_000, wait - 1] {
                desk.broker.tick(at(ms + early));
                assert_eq!(running(&desk), None, "{shown} {turn} {early}");
            }
            let until = at(ms + wait);
            let due = desk.broker.next_due(at(ms + wait - 1));
            assert_eq!(due, Due::At(until.monotonic), "{shown} {turn}");
            ms += wait;
            desk.broker.tick(at(ms));
            assert_eq!(fired(&mut desk, ms), 1, "{shown} {turn}");
        }
    }
}

/// What the person does starts it at once, and its timer goes on with it. One that ended for
/// anything else is started by its timer as ever, a failure too.
#[test]
fn a_timer_waits_for_nothing_else() {
    let mut desk = ticking(true);
    let run = running(&desk).unwrap();
    desk.broker.end(run, EndCause::Slow, at(0));
    desk.broker.tick(at(2_000));
    assert_eq!(running(&desk), None);
    desk.does("agents", click("send"), at(2_000));
    assert!(running(&desk).is_some());
    desk.broker.tick(at(2_000));
    assert_eq!(fired(&mut desk, 2_000), 1);
    for cause in [EndCause::Idle, EndCause::StartTimeout] {
        let mut desk = ticking(false);
        let run = running(&desk).unwrap();
        desk.broker.end(run, cause.clone(), at(0));
        desk.broker.tick(at(1_000));
        assert!(running(&desk).is_some(), "{cause:?}");
    }
}

/// A timer starts a plugin whose run ends before it took the event, as a slow machine has it, or
/// because a permission went: the timer is due again, one that repeats seldom and one that fires a
/// single time too, and fires once as the plugin runs. After a failure it does not, or a plugin that
/// fails would be started at once each time; nor when the run took it.
#[test]
fn a_timer_whose_event_nobody_took_fires_again() {
    let [_, first] = RESTART_WAITS_MS;
    for every in [None, Some(HOUR)] {
        for (cause, again) in [
            (EndCause::Slow, Some(first)),
            (EndCause::Narrowed, Some(0)),
            (EndCause::StartTimeout, None),
        ] {
            let mut desk = timed(false, every);
            let run = running(&desk).unwrap();
            desk.broker.end(run, EndCause::Idle, at(0));
            desk.broker.tick(at(1_000));
            let run = running(&desk).unwrap();
            desk.broker.end(run, cause.clone(), at(1_000));
            let later = 1_000 + again.unwrap_or(HOUR / 2);
            desk.broker.tick(at(later));
            let ran = running(&desk).is_some();
            assert_eq!(ran, again.is_some(), "{every:?} {cause:?}");
            if ran {
                assert_eq!(fired(&mut desk, later), 1, "{every:?} {cause:?}");
                let run = running(&desk).unwrap();
                desk.broker.end(run, cause.clone(), at(later));
                desk.broker.tick(at(HOUR / 2));
                assert_eq!(running(&desk), None, "{every:?} {cause:?}");
            }
        }
    }
}

/// A plugin that clears a timer as it starts still takes the event that started it. A slow machine
/// ends that run first: the event comes in the next one, and the timer does not repeat again.
#[test]
fn a_timer_cleared_at_the_start_comes_once_more() {
    let [_, first] = RESTART_WAITS_MS;
    let mut desk = ticking(false);
    let run = running(&desk).unwrap();
    desk.broker.end(run, EndCause::Idle, at(0));
    desk.broker.tick(at(1_000));
    let id = running(&desk).unwrap();
    let name = Name::parse("tick").unwrap();
    let clear = MethodCall::TimerClear { name };
    Guest { id, next: 0 }.request_at(&mut desk.broker, clear, at(1_000));
    assert_eq!(running(&desk), Some(id));
    desk.broker.end(id, EndCause::Slow, at(1_000));
    let later = 1_000 + first;
    desk.broker.tick(at(later));
    assert_eq!(fired(&mut desk, later), 1);
    let run = running(&desk).unwrap();
    desk.broker.end(run, EndCause::Idle, at(later));
    desk.broker.tick(at(HOUR));
    assert_eq!(running(&desk), None, "nothing starts it again");
}

/// The event of a timer comes back only within what a plugin may have of them: those it set since
/// stay.
#[test]
fn a_timer_comes_back_only_while_there_is_room() {
    let most = usize::try_from(DEFAULTS.timers()).unwrap();
    for set in [most - 1, most] {
        let mut desk = timed(false, None);
        let id = running(&desk).unwrap();
        desk.broker.tick(at(1_000));
        let mut guest = Guest { id, next: 1 };
        for n in 0..set {
            let timer = MethodCall::TimerSet {
                name: Name::parse(&format!("t{n}")).unwrap(),
                after_ms: 60_000,
                every_ms: None,
            };
            guest.request_at(&mut desk.broker, timer, at(1_000));
        }
        desk.broker.end(id, EndCause::Slow, at(1_000));
        let owner = desk.broker.registry.get(desk.agents).unwrap();
        let owner = owner.installation.clone();
        let has: Vec<_> = desk
            .broker
            .timers
            .of(&owner)
            .map(|(name, _)| name)
            .collect();
        assert_eq!(has.len(), most, "{has:?}");
        assert_eq!(has.contains(&&Name::parse("tick").unwrap()), set < most);
    }
}

/// An act that nothing on screen has a use for is none: it neither starts the plugin nor shortens
/// its wait.
#[test]
fn an_act_without_use_shortens_no_wait() {
    let mut desk = in_view();
    let ms = slowed(&mut desk, 3);
    desk.does("agents", click("absent"), at(ms));
    let [_, first] = RESTART_WAITS_MS;
    assert_eq!(waits(&mut desk, ms), 8 * first);
}
