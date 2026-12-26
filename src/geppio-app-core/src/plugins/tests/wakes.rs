//! What wakes the interface: what is in view, what it asked for and what is to be acted on. Never a
//! message that was only read, nor what a plugin does where nobody sees it.

use std::cell::Cell;
use std::rc::Rc;

use geppio_plugin_api::protocol::Event;
use geppio_plugin_api::{Capability, Name};
use geppio_plugin_host::Subject;
use geppio_plugin_host::broker::{Edition, IDLE_MS, InterfaceChange, Placement, Run};
use geppio_plugin_host::testing::quiet;

use super::super::testing::ByHand;
use super::interface::{AGENTS, agents, board, click, edition, grant, panel, texts, trees};
use super::*;

/// The plugin with a panel, its host turned by the test.
struct Held {
    plugins: Plugins,
    host: ByHand<MemoryRuntime, MemoryDisk>,
    clock: ManualClock,
    edition: Edition,
}

impl Held {
    /// The panel at `placement` once it was in view, so that the plugin runs; all it told is taken.
    fn new(script: impl Fn() -> Script + 'static, placement: Placement) -> Held {
        let plugins = Plugins::default();
        let clock = ManualClock::new(now());
        let runtime = MemoryRuntime::with_clock(clock.clone());
        runtime.script(AGENTS, script);
        let start = only(vec![agents()]);
        let host = ByHand::start(&plugins, start, runtime, clock.boxed());
        let mut host = host.unwrap();
        let given = host.host().control().give(id(3), grant());
        assert!(given.is_ok());
        host.settle();
        let mut held = Held {
            edition: edition(&plugins.take()),
            plugins,
            host,
            clock,
        };
        held.asks(Message::Texts(id(3), held.edition, texts()));
        held.place(Placement::Shown);
        held.place(placement);
        held
    }

    /// Sends `message` and takes what comes of it, with its answer.
    fn asks(&mut self, message: Message) -> Report {
        let no = self.plugins.send(message).unwrap();
        self.host.settle();
        assert!(self.woken(), "an answer is waited for");
        let report = self.plugins.take();
        assert_eq!(report.answers, [(no, Answer::Done)]);
        report
    }

    fn place(&mut self, placement: Placement) -> Report {
        self.asks(Message::Place(id(3), panel(), placement))
    }

    /// Whether the interface was woken since the last time.
    fn woken(&self) -> bool {
        self.plugins.changed().hold(Duration::ZERO)
    }

    /// Some time passes, and the host does what is due.
    fn pass(&mut self, ms: u64) {
        self.clock.pass(ms, 0);
        self.host.settle();
    }
}

/// Draws how many times its timer fired, once a second, in `ticks`; nobody asked for it.
fn ticking(ticks: &Rc<Cell<u64>>) -> impl Fn() -> Script + 'static {
    let ticks = Rc::clone(ticks);
    move || {
        let ticks = Rc::clone(&ticks);
        Box::new(move |frame, guest| match frame {
            ToGuest::Init(_) => {
                guest.started();
                guest.request(MethodCall::TimerSet {
                    name: Name::parse("tick").unwrap(),
                    after_ms: 1_000,
                    every_ms: Some(1_000),
                });
            }
            ToGuest::Event(Event::Timer { .. }) => {
                ticks.set(ticks.get() + 1);
                guest.request(MethodCall::UiRender {
                    surface: panel(),
                    tree: Box::new(board(&ticks.get().to_string())),
                });
            }
            _ => {}
        })
    }
}

/// A key that the plugin does nothing about ends there: nobody is woken to hear that it was read,
/// nothing is told, and its place in the inbox is free again.
#[test]
fn an_event_alone_wakes_nobody() {
    let mut held = Held::new(quiet, Placement::Shown);
    let acts = 2 * INBOX as u64;
    for number in 1..=acts {
        let sent = held.plugins.send(click(held.edition, number, 0));
        assert!(sent.is_ok(), "{number}: {sent:?}");
        held.host.settle();
        assert!(!held.woken(), "{number}");
    }
    assert!(held.plugins.take().is_empty());
    let heard = held.host.host().runtime().take_received();
    let heard = heard.iter().filter(
        |(_, frame)| matches!(frame, ToGuest::Event(Event::Ui(event)) if event.what.by_person()),
    );
    assert_eq!(heard.count() as u64, acts, "each reached the plugin");
}

/// Whoever found the inbox full waits for nothing that comes by itself, since an act has no answer:
/// they are woken once there is room.
#[test]
fn who_found_no_room_is_woken_when_there_is_some() {
    let mut held = Held::new(quiet, Placement::Shown);
    for number in 1..=INBOX as u64 {
        assert!(held.plugins.send(click(held.edition, number, 0)).is_ok());
    }
    let late = || Message::Texts(id(3), held.edition, texts());
    assert_eq!(held.plugins.send(late()), Err(SendProblem::Full));
    assert!(!held.woken());
    held.host.turn();
    assert!(held.woken(), "some of them were read");
    assert!(held.plugins.take().is_empty() && held.plugins.send(late()).is_ok());
}

/// A plugin that draws without end behind another tab: what it draws waits with the host, one tree
/// however many it drew, and comes as the panel does.
#[test]
fn a_plugin_out_of_view_wakes_nobody() {
    let ticks = Rc::new(Cell::new(0));
    let mut held = Held::new(ticking(&ticks), Placement::Hidden);
    for second in 0..100 {
        held.pass(1_000);
        assert!(!held.woken(), "{second}");
    }
    assert!(ticks.get() >= 90, "it drew: {}", ticks.get());
    let shown = held.place(Placement::Shown);
    let drawn = board(&ticks.get().to_string());
    assert_eq!(trees(&shown), [drawn], "the last, with the answer");
    // In view each of them is for the person who looks.
    for _ in 0..3 {
        held.pass(1_000);
        assert!(held.woken());
        let drawn = board(&ticks.get().to_string());
        assert_eq!(trees(&held.plugins.take()), [drawn]);
    }
}

/// Whoever takes what was told turns the thread once more only when it left something with the host
/// that is wanted now: what a plugin draws out of view is not.
#[test]
fn what_is_drawn_out_of_view_leaves_nothing_behind() {
    let ticks = Rc::new(Cell::new(0));
    let mut held = Held::new(ticking(&ticks), Placement::Shown);
    let behind = |held: &Held| held.plugins.inner.out.peek(|_, behind| behind);
    held.pass(1_000);
    held.pass(1_000);
    assert!(behind(&held), "a second tree in view, the first not taken");
    assert_eq!(trees(&held.plugins.take()), [board("1")]);
    held.host.settle();
    let hidden = Message::Place(id(3), panel(), Placement::Hidden);
    assert!(held.plugins.send(hidden).is_ok());
    held.pass(1_000);
    assert_eq!(ticks.get(), 3);
    assert!(!behind(&held));
    assert_eq!(trees(&held.plugins.take()), [board("2")]);
}

/// What a plugin drew out of view and is over is let go of when it is, not once somebody looks.
#[test]
fn what_is_over_wakes_whoever_holds_it() {
    let ticks = Rc::new(Cell::new(0));
    let mut held = Held::new(ticking(&ticks), Placement::Hidden);
    held.pass(1_000);
    assert!(!held.woken());
    let subject = Subject::Capability(Capability::Panel);
    let mut control = held.host.host().control();
    assert!(control.revoke(id(3), &subject).is_ok());
    held.host.settle();
    assert!(held.woken());
    let report = held.plugins.take();
    let closed = |change: &InterfaceChange| matches!(change, InterfaceChange::Closed { .. });
    assert!(report.interface.iter().any(closed), "{report:?}");
    // Its timer goes on, and draws nothing.
    let stopped = held.asks(Message::Stop(id(3)));
    assert!(trees(&stopped).is_empty());
}

/// How a plugin stands is told as it moves, and only then: that it sleeps and wakes is no part of
/// it.
#[test]
fn a_standing_that_moves_wakes_and_the_rest_does_not() {
    let mut held = Held::new(quiet, Placement::Hidden);
    held.pass(IDLE_MS);
    assert!(!held.woken(), "it sleeps");
    let report = held.asks(Message::Pause(id(3)));
    let standing = report.standing.get(&id(3)).copied().flatten().unwrap();
    assert_eq!(
        (standing.run, standing.edition),
        (Run::Paused, held.edition)
    );
    assert!(report.changed.contains(&id(3)), "told with it");
    let report = held.asks(Message::Resume(id(3)));
    let standing = report.standing.get(&id(3)).copied().flatten().unwrap();
    assert_eq!(standing.run, Run::Enabled);
    // Nothing more of it is told by the end but that it is over.
    held.host.host().control().pause(id(3)).unwrap();
    held.host.settle();
    assert!(held.woken(), "whoever shows it goes by that");
    let Held { plugins, host, .. } = held;
    host.end(Over::Ended);
    let report = plugins.take();
    assert_eq!(report.over, Some(Over::Ended));
    assert!(report.standing.is_empty(), "{report:?}");
}

/// Ending a running plugin would end the work it has under way: only the next run is told.
#[test]
fn the_language_reaches_the_next_run_and_restarts_nothing() {
    let mut held = Held::new(quiet, Placement::Shown);
    let started = |held: &mut Held| {
        let received = held.host.host().runtime().take_received();
        let told = received.into_iter().filter_map(|(_, frame)| match frame {
            ToGuest::Init(init) => Some(init.locale),
            _ => None,
        });
        told.collect::<Vec<_>>()
    };
    assert_eq!(started(&mut held), [Locale::En]);
    held.asks(Message::Locale(Locale::PtBr));
    assert_eq!(started(&mut held), []);
    held.asks(Message::Stop(id(3)));
    held.asks(Message::Resume(id(3)));
    assert_eq!(started(&mut held), [Locale::PtBr]);
}
