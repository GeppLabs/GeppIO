//! Every reason the host has to be wanted at a time (`broker/due.rs`), together: over generated
//! runs, a host driven only when it says something is due does exactly what one driven ten times a
//! second does, and most of the time nothing is due.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use geppio_plugin_api::EndpointKind;
use geppio_plugin_api::protocol::{Event, UiEvent};
use serde_json::json;

use super::desk::{AGENTS, KINDS, Screen, click, draw, focus, show, surface};
use super::due::{Done, done};
use super::lab::*;
use super::*;
use crate::Due;
use crate::authority::tests::Lcg;
use crate::broker::Placement;
use crate::runtime::Breach;
use crate::testing::Script;

/// The most cycles one moment may take: a host that is due again and again without end fails
/// the run instead of holding it.
const CYCLES: usize = 24;
/// The step of a generated run, in ms: every time in it is a multiple of this.
const STEP: u64 = 100;

/// One generated plugin: what it does with each frame comes from `rng`, which its instances
/// share, so two hosts that hand it the same frames see it do the same.
fn generated(rng: &Rc<RefCell<Lcg>>) -> Script {
    let rng = Rc::clone(rng);
    Box::new(move |frame, guest| {
        let mut rng = rng.borrow_mut();
        let steps = |rng: &mut Lcg, n: usize| STEP * (1 + rng.below(n) as u64);
        match frame {
            // Some starts never finish.
            ToGuest::Init(_) if rng.below(6) == 0 => return,
            ToGuest::Init(_) => guest.started(),
            ToGuest::Call(call) if rng.below(4) > 0 => guest.reply(call.id, call.input.clone()),
            _ => {}
        }
        // Heavy at times, so some of them use up their time share.
        guest.compute(rng.below(4) as u64 * rng.below(5) as u64 * STEP);
        match rng.below(8) {
            0 | 1 => {
                let name = ["tick.a", "tick.b", "tick.c"][rng.below(3)];
                let after = 900 + steps(&mut rng, 400);
                let every = (rng.below(2) == 0).then(|| 900 + steps(&mut rng, 100));
                guest.request(timer(name, after, every));
            }
            2 | 3 => {
                let provider = [STORE, READER][rng.below(2)];
                let name = if provider == STORE {
                    "store.get"
                } else {
                    "reader.list"
                };
                let MethodCall::EndpointsCall {
                    provider,
                    kind,
                    name,
                    version,
                    input,
                    ..
                } = call(provider, CallKind::Service, name, json!(1))
                else {
                    unreachable!("a call");
                };
                let timeout_ms = Some(steps(&mut rng, 50));
                guest.request(MethodCall::EndpointsCall {
                    provider,
                    kind,
                    name,
                    version,
                    input,
                    timeout_ms,
                });
            }
            4 => {
                guest.request(emit("store.changed", json!(rng.below(9))));
            }
            5 => {
                guest.request(keep("n", json!(rng.below(9))));
            }
            _ => {}
        }
    })
}

/// The generated plugin that draws: it answers what happens in its panel by drawing, by asking for
/// the person's attention or by failing, and some of its starts never finish.
fn drawing_one(rng: &Rc<RefCell<Lcg>>) -> Script {
    let rng = Rc::clone(rng);
    Box::new(move |frame, guest| {
        let mut rng = rng.borrow_mut();
        match frame {
            ToGuest::Init(_) if rng.below(4) == 0 => {}
            ToGuest::Init(_) => guest.started(),
            ToGuest::Event(Event::Ui(_)) => {
                let asks = match rng.below(8) {
                    0 | 1 => show("conversation"),
                    2 | 3 => focus("agents", "send"),
                    4 | 5 => draw("agents", "x"),
                    6 => {
                        guest.breach(Breach::Trap);
                        return;
                    }
                    _ => return,
                };
                guest.request(asks);
            }
            _ => {}
        }
    })
}

/// A host over four generated plugins, every edge between them granted, and the last one's
/// surfaces allowed.
fn generated_lab(seed: u64) -> Lab {
    let mut w = world(false);
    w.grant(w.reader, w.store, EndpointKind::Service, "store.get");
    w.grant(w.reader, w.store, EndpointKind::Event, "store.changed");
    w.grant(w.other, w.reader, EndpointKind::Service, "reader.list");
    let agents = installation(AGENTS, 7);
    let id = agents.id();
    let areas: (&[&str], &[&str]) = (&["conversation"], &["agents"]);
    let manifest = drawing(AGENTS, areas, json!([]), json!([]));
    w.broker
        .install(agents, manifest, Vec::new(), now())
        .unwrap();
    let edition = w.broker.edition(id).unwrap();
    w.broker.set_texts(id, edition, Arc::new(texts())).unwrap();
    for capability in KINDS {
        let give = Give::Capability {
            capability,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        w.broker.give(id, give, now()).unwrap();
    }
    let lab = Lab::new(w);
    for (n, plugin) in [READER, STORE, OTHER].into_iter().enumerate() {
        let rng = Rc::new(RefCell::new(Lcg(seed * 31 + n as u64)));
        lab.host.runtime().script(plugin, move || generated(&rng));
    }
    let rng = Rc::new(RefCell::new(Lcg(seed * 31 + 3)));
    lab.host.runtime().script(AGENTS, move || drawing_one(&rng));
    lab
}

/// What reaches both hosts from outside at one moment, `number` being that of the person's act, if
/// it is one.
fn act(lab: &mut Lab, what: usize, number: u64, moment: Now) {
    let agents = installation(AGENTS, 7).id();
    let ids = [lab.reader, lab.store, installation(OTHER, 3).id(), agents];
    let who = ids[what % ids.len()];
    lab.clock.set(moment);
    match what / ids.len() {
        0 | 1 => {
            let broker = lab.host.broker_mut();
            let _ = broker.activate(who, StartReason::Demand, moment);
        }
        2 => lab.host.control().stop(who).unwrap(),
        3 => lab.host.control().pause(who).unwrap(),
        4 | 5 => lab.host.control().resume(who).unwrap(),
        6 => {
            let at = [Placement::Shown, Placement::Shown, Placement::Hidden];
            let at = at[number as usize % at.len()];
            let mut control = lab.host.control();
            control.place(agents, &surface("agents"), at).unwrap();
        }
        _ => {
            let what = click("send");
            let screen = Screen::of_file(lab.host.broker().edition(agents).unwrap());
            let act = screen.act(&what, number, 300 * (number % 5));
            let event = UiEvent {
                surface: surface("agents"),
                what,
                dropped: 0,
            };
            lab.host.control().happened(agents, event, act);
        }
    }
}

/// What a host did since the last time, and whether the plugin that draws still waits for an answer
/// of the interface.
fn seen(lab: &Lab) -> (Done, bool) {
    let agents = installation(AGENTS, 7).id();
    (done(lab), lab.host.broker().surfaces.asks(agents))
}

/// Drives `lab` at `moment` while it says something is due; how many cycles that took.
fn while_due(lab: &mut Lab, moment: Now) -> usize {
    lab.clock.set(moment);
    let mut cycles = 0;
    while lab.host.next_due() == Due::Now {
        assert!(cycles < CYCLES, "due again and again at {moment:?}");
        lab.tick(moment);
        cycles += 1;
    }
    cycles
}

#[test]
fn a_host_driven_only_when_due_does_what_one_driven_all_the_time_does() {
    let (mut asleep, mut frames, mut asked) = (0, 0, 0);
    for seed in 0..10u64 {
        let mut rng = Lcg(seed + 1_000);
        let (mut lazy, mut always) = (generated_lab(seed), generated_lab(seed));
        for step in 1..=3_000u64 {
            let moment = at(step * STEP);
            if step % 50 == 1 || rng.below(60) == 0 {
                let what = rng.below(40);
                act(&mut lazy, what, step, moment);
                act(&mut always, what, step, moment);
            }
            asleep += usize::from(while_due(&mut lazy, moment) == 0);
            for _ in 0..CYCLES / 4 {
                always.tick(moment);
            }
            let _ = while_due(&mut always, moment);
            let (mine, theirs) = (seen(&lazy), seen(&always));
            assert_eq!(mine, theirs, "seed {seed}, {} ms", step * STEP);
            frames += mine.0.0.len();
            asked += usize::from(mine.1);
            // The interface takes what changed now and then, so that what it did not take ends by
            // its time in between.
            if step % 70 == 0 {
                let mine = lazy.host.control().interface_changes();
                assert_eq!(mine, always.host.control().interface_changes());
            }
        }
    }
    assert!(frames > 900, "the runs did something: {frames} frames");
    assert!(asked > 450, "and asked for the person: {asked} steps");
    assert!(asleep > 28_500, "asleep in {asleep} of 30,000 steps");
}
