//! A start's deadline counts only the time in which the host owed the instance nothing: never
//! while a frame waits for it (its installation used its time share, or the pump was serving
//! others), and from each frame it took. A start that truly never finishes still ends.

use std::cell::RefCell;
use std::rc::Rc;

use geppio_plugin_api::protocol::{StartReason, ToGuest};
use serde_json::json;

use super::lab::*;
use super::pump::later;
use super::*;
use crate::broker::{EndCause, START_MS};
use crate::testing::{self, ManualClock};
use crate::time::Monotonic;

/// A start that awaits its own data before it sends `started`, after computing `ms`.
fn awaiting(ms: u64) -> impl Fn() -> testing::Script {
    move || {
        Box::new(
            move |frame: &ToGuest, guest: &mut testing::Guest<'_>| match frame {
                ToGuest::Init(_) => {
                    guest.compute(ms);
                    guest.request(read("n"));
                }
                ToGuest::Reply { .. } => guest.started(),
                _ => {}
            },
        )
    }
}

fn started(lab: &Lab, installation: InstallationId) -> bool {
    lab.host
        .broker()
        .instance_of(installation)
        .and_then(|id| lab.host.broker().instances.get(&id))
        .is_some_and(|instance| instance.channel.started())
}

/// The installation had used 14.5 s of its share (here by its start, as earlier instances
/// would have); its `init` computes 0.6 s and awaits its data: the share is used up, and the
/// reply waits for it for most of a minute. That wait is the host's, never the plugin's.
#[test]
fn a_start_whose_reply_waits_for_the_share_is_never_late() {
    let mut lab = Lab::timed(world(false));
    lab.host.runtime().start_cost(READER, 14_500);
    lab.script(READER, awaiting(600));
    lab.wake(lab.reader, now());
    assert!(!started(&lab, lab.reader), "its reply waits for the share");
    let mut waited = 0;
    while !started(&lab, lab.reader) && waited < 120_000 {
        later(&mut lab, 1_000);
        waited += 1_000;
        assert_eq!(lab.ended(lab.reader), None, "ended after {waited} ms");
    }
    assert!(started(&lab, lab.reader));
    assert!(waited > 4 * START_MS, "it waited {waited} ms");
}

/// Three plugins compute 1.9 s in each of their turns, within their budget; the victim's start
/// awaits its data, and the reply waits behind their turns longer than a start may take.
#[test]
fn a_start_whose_reply_waits_behind_other_plugins_is_never_late() {
    let w = world(false);
    let victim = installation("acme.victim", 9);
    let made =
        crate::fixtures::activated("acme.victim", "onDemand", json!([]), json!([]), json!([]));
    let mut lab = Lab::timed(w);
    lab.host
        .broker_mut()
        .install(victim.clone(), made, Vec::new(), now())
        .unwrap();
    let asking_busy = || {
        Box::new(|frame: &ToGuest, guest: &mut testing::Guest<'_>| {
            if let ToGuest::Init(_) = frame {
                for _ in 0..10 {
                    guest.request(read("n"));
                }
                guest.started();
            }
            guest.compute(1_900);
        }) as testing::Script
    };
    lab.script(READER, asking_busy);
    lab.script(STORE, asking_busy);
    lab.script(OTHER, asking_busy);
    // When the victim took its `init` and its reply.
    let taken: Rc<RefCell<Vec<Monotonic>>> = Rc::default();
    let (seen, clock): (_, ManualClock) = (Rc::clone(&taken), lab.clock.clone());
    lab.script("acme.victim", move || {
        let (seen, clock) = (Rc::clone(&seen), clock.clone());
        Box::new(move |frame: &ToGuest, guest: &mut testing::Guest<'_>| {
            seen.borrow_mut().push(clock.now().monotonic);
            match frame {
                // Its init takes the rest of its pump: its reply waits for its next turn.
                ToGuest::Init(_) => {
                    guest.compute(100);
                    guest.request(read("n"));
                }
                ToGuest::Reply { .. } => guest.started(),
                _ => {}
            }
        })
    });
    let other = installation(OTHER, 3).id();
    for plugin in [lab.reader, lab.store, other, victim.id()] {
        lab.host
            .broker_mut()
            .activate(plugin, StartReason::Demand, now());
    }
    for _ in 0..40 {
        lab.host.tick();
        let _ = lab.host.pump(50);
        if started(&lab, victim.id()) {
            break;
        }
    }
    assert!(started(&lab, victim.id()));
    assert_eq!(lab.ended(victim.id()), None);
    let taken = taken.borrow();
    assert_eq!(taken.len(), 2, "its init and its reply");
    assert!(
        taken[1].since(taken[0]) > START_MS,
        "its reply waited {} ms",
        taken[1].since(taken[0])
    );
}

/// A start that awaits nothing more from the host and never sends `started` still ends,
/// 5 s after the last frame it took.
#[test]
fn a_start_that_never_finishes_still_ends() {
    let mut lab = Lab::new(world(false));
    lab.script(READER, || {
        Box::new(|frame: &ToGuest, guest: &mut testing::Guest<'_>| {
            if let ToGuest::Init(_) = frame {
                guest.request(read("n"));
            }
        })
    });
    lab.wake(lab.reader, now());
    lab.tick(at(START_MS - 1));
    assert_eq!(lab.ended(lab.reader), None);
    lab.tick(at(START_MS));
    assert_eq!(lab.ended(lab.reader), Some(EndCause::StartTimeout));
}
