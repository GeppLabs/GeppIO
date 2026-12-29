//! One cycle after another, on the test's own thread and clock: what is read before a slice,
//! what a slice leaves for the next cycle, what is told, and how long the thread would sleep.

use std::collections::BTreeSet;
use std::sync::mpsc::sync_channel;

use geppio_plugin_api::Name;
use geppio_plugin_host::broker::{DataChoice, EXPIRY_CHECK_MS, IDLE_MS, Run};

use super::super::cycle::Cycle;
use super::*;

/// A cycle over `start` by the test's clock, with nothing to wake, the plugins installed.
pub(super) fn opened(start: Start<MemoryDisk>) -> Cycle<MemoryRuntime, MemoryDisk> {
    let clock = ManualClock::new(now()).boxed();
    let (_letters, seat) = seat(&Arc::default());
    let nothing = (Wake::default(), &seat);
    let (mut cycle, installed) = Cycle::open(start, nothing, MemoryRuntime::new(), clock);
    cycle.install(installed, &seat);
    cycle
}

/// The place of a thread that is not there, and what sends it letters.
pub(super) fn seat(numbers: &Arc<Numbers>) -> (SyncSender<Letter>, Seat) {
    let (letters, inbox) = sync_channel(INBOX);
    let seat = Seat {
        inbox,
        out: Arc::default(),
        fate: Arc::default(),
        numbers: Arc::clone(numbers),
        projects: ProjectViews::default(),
    };
    (letters, seat)
}

/// A thread's work without the thread.
pub(super) struct Alone {
    pub(super) cycle: Cycle<MemoryRuntime, MemoryDisk>,
    clock: ManualClock,
    letters: SyncSender<Letter>,
    pub(super) seat: Seat,
    began: Instant,
    sent: u64,
}

impl Alone {
    pub(super) fn over(installed: Vec<Installed>, set_up: impl FnOnce(&MemoryRuntime)) -> Alone {
        Alone::after(&Arc::default(), installed, set_up)
    }

    /// As [`Alone::over`], after the hosts that took their numbers from `numbers`.
    pub(super) fn after(
        numbers: &Arc<Numbers>,
        installed: Vec<Installed>,
        set_up: impl FnOnce(&MemoryRuntime),
    ) -> Alone {
        let clock = ManualClock::new(now());
        let runtime = MemoryRuntime::with_clock(clock.clone());
        set_up(&runtime);
        let (letters, seat) = seat(numbers);
        let nothing = (Wake::default(), &seat);
        let (mut cycle, installed) = Cycle::open(only(installed), nothing, runtime, clock.boxed());
        cycle.install(installed, &seat);
        Alone {
            cycle,
            clock,
            letters,
            seat,
            began: Instant::now(),
            sent: 0,
        }
    }

    pub(super) fn send(&mut self, message: Message) {
        self.send_at(Instant::now(), message);
    }

    /// Sends `message` as if at `sent`.
    pub(super) fn send_at(&mut self, sent: Instant, message: Message) {
        self.sent += 1;
        let no = RequestNo(self.sent);
        let letter = Letter::Message(Asked { no, sent, message });
        self.letters.try_send(letter).unwrap();
    }

    pub(super) fn turn(&mut self) -> Next {
        self.cycle.turn(None, &self.seat)
    }

    pub(super) fn close(&mut self) {
        self.cycle.close(None, &self.seat);
    }

    /// What was left since the last time, as if no time passed since; and whether there is more.
    pub(super) fn taken(&self) -> (Report, bool) {
        self.seat.out.take(self.began)
    }

    /// What was left since the last time.
    pub(super) fn take(&self) -> Report {
        self.taken().0
    }

    /// What a screen shows of the plugin `n`.
    pub(super) fn shown(&mut self, n: u8) -> Shown {
        self.send(Message::Show(id(n)));
        self.turn();
        match self.take().answers.pop() {
            Some((_, Answer::Shown(shown))) => *shown,
            other => panic!("not shown: {other:?}"),
        }
    }
}

/// Work without end: each answer costs 5 ms and asks for the next.
fn endless() -> Script {
    Box::new(|frame, guest| {
        if matches!(frame, ToGuest::Init(_)) {
            guest.started();
        } else {
            guest.compute(5);
        }
        let key = StorageKey::parse("n").unwrap();
        guest.request(MethodCall::StorageGet { key });
    })
}

#[test]
fn a_message_is_read_between_two_slices() {
    let mut alone = Alone::over(vec![plugin(READER, 1, true)], |runtime| {
        runtime.script(READER, endless);
    });
    for _ in 0..3 {
        assert_eq!(alone.turn(), Next::Again, "it always has work");
    }
    let from = alone.clock.now().monotonic;
    assert_eq!(alone.turn(), Next::Again);
    let slice = alone.clock.now().monotonic.since(from);
    assert!((SLICE_MS..SLICE_MS + 5).contains(&slice), "{slice} ms");
    let _ = alone.take();
    alone.send(Message::Stop(id(1)));
    assert_eq!(alone.turn(), Next::Wait, "stopped before another slice");
    let report = alone.take();
    assert_eq!(report.answers, vec![(RequestNo(1), Answer::Done)]);
    assert_eq!(report.changed, BTreeSet::from([id(1)]));
}

#[test]
fn a_flood_of_messages_holds_no_plugin_back() {
    let mut alone = Alone::over(vec![plugin(READER, 1, true)], |_| {});
    for _ in 0..ROUND + 10 {
        alone.send(Message::Show(id(1)));
    }
    alone.turn();
    assert_eq!(alone.take().answers.len(), ROUND);
    assert_eq!(alone.cycle.host().runtime().starts(), 1, "it ran meanwhile");
    alone.turn();
    assert_eq!(alone.take().answers.len(), 10);
}

/// Each is one more plugin that starts, or one more second of what runs: none of it is begun, nor
/// any message done, once the end is asked.
#[test]
fn nothing_is_begun_once_the_end_is_asked() {
    let both = vec![plugin(READER, 1, true), plugin(STORE, 2, false)];
    let mut alone = Alone::over(both, |runtime| {
        runtime.script(READER, || {
            starting(|guest| {
                guest.started();
                guest.request(MethodCall::TimerSet {
                    name: Name::parse("tick").unwrap(),
                    after_ms: 2 * IDLE_MS,
                    every_ms: None,
                });
            })
        });
    });
    alone.turn();
    alone.clock.pass(IDLE_MS, 0);
    alone.turn();
    assert!(!alone.shown(1).running, "it sleeps until its timer");
    alone.clock.pass(IDLE_MS, 0);
    alone.send(Message::Resume(id(1)));
    alone.send(Message::Uninstall(id(2), DataChoice::Keep));
    assert!(!alone.seat.fate.ask());
    assert_eq!(alone.turn(), Next::Again);
    assert!(alone.take().is_empty(), "nothing was read");
    alone.close();
    let answers = alone.take().answers;
    assert!(
        matches!(*answers, [(_, Answer::Saved(_))]),
        "only the uninstall, which lasts: {answers:?}"
    );
    let host = alone.cycle.host();
    assert_eq!(host.broker().instance_of(id(1)), None);
    assert_eq!(host.runtime().starts(), 1);
}

#[test]
fn a_disabled_plugin_is_there_and_does_not_start() {
    let disabled = |n, startup| Installed {
        enabled: false,
        ..plugin(if n == 1 { READER } else { STORE }, n, startup)
    };
    let mut alone = Alone::over(vec![disabled(1, true)], |_| {});
    alone.send(Message::Install(Box::new(disabled(2, false))));
    alone.turn();
    for n in [1, 2] {
        let shown = alone.shown(n);
        assert_eq!((shown.run, shown.running), (Run::Disabled, false));
    }
    assert_eq!(alone.cycle.host().runtime().starts(), 0);
    alone.send(Message::Resume(id(1)));
    alone.turn();
    let _ = alone.take();
    assert_eq!(alone.shown(1).run, Run::Enabled);
}

#[test]
fn only_what_moved_is_told() {
    let both = vec![plugin(READER, 1, true), plugin(STORE, 2, true)];
    let mut alone = Alone::over(both, |_| {});
    alone.turn();
    assert_eq!(alone.take().changed, BTreeSet::from([id(1), id(2)]));
    alone.turn();
    assert!(alone.take().is_empty(), "nothing moved");
    alone.send(Message::Stop(id(1)));
    alone.turn();
    assert_eq!(alone.take().changed, BTreeSet::from([id(1)]));
    alone.send(Message::Uninstall(id(2), DataChoice::Keep));
    alone.turn();
    assert_eq!(alone.take().changed, BTreeSet::from([id(2)]), "gone");
    alone.turn();
    assert!(alone.take().is_empty());
}

#[test]
fn a_sleep_lasts_until_the_first_thing_due() {
    let ms = Duration::from_millis;
    let mut alone = Alone::over(vec![plugin(READER, 1, true)], |runtime| {
        runtime.script(READER, || {
            starting(|guest| {
                guest.started();
                guest.request(MethodCall::TimerSet {
                    name: Name::parse("tick").unwrap(),
                    after_ms: 2 * IDLE_MS,
                    every_ms: None,
                });
            })
        });
    });
    assert_eq!(alone.turn(), Next::After(ms(IDLE_MS)), "suspended then");
    // A message meanwhile: the sleep goes on for the rest.
    alone.clock.pass(12_000, 0);
    alone.send(Message::Show(id(1)));
    assert_eq!(alone.turn(), Next::After(ms(IDLE_MS - 12_000)));
    alone.clock.pass(IDLE_MS - 12_000, 0);
    assert_eq!(alone.turn(), Next::After(ms(IDLE_MS)), "its timer is left");
    alone.send(Message::Disable(id(1)));
    assert_eq!(alone.turn(), Next::Wait, "and nothing is");
}

/// The wait stands still while the computer sleeps and the clock does not, so what is due may come
/// late by what was left of the wait: never more than this.
#[test]
fn no_sleep_is_longer_than_an_hour_while_something_is_due() {
    let hour = Duration::from_millis(EXPIRY_CHECK_MS);
    let mut alone = Alone::over(vec![plugin(READER, 1, true)], |runtime| {
        runtime.script(READER, || {
            starting(|guest| {
                guest.started();
                guest.request(MethodCall::TimerSet {
                    name: Name::parse("late").unwrap(),
                    after_ms: 3 * EXPIRY_CHECK_MS,
                    every_ms: None,
                });
            })
        });
    });
    alone.turn();
    alone.clock.pass(IDLE_MS, 0);
    assert_eq!(alone.turn(), Next::After(hour), "its timer is left");
    alone.clock.pass(EXPIRY_CHECK_MS * 5 / 2, 0);
    let rest = Duration::from_millis(EXPIRY_CHECK_MS / 2 - IDLE_MS);
    assert_eq!(alone.turn(), Next::After(rest));
}
