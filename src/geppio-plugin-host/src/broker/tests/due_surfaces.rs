//! What surfaces add to when the host is next wanted (`broker/due.rs`): one in view never lets
//! its plugin be due for suspension, a plugin whose instance ended meanwhile is due when the tick
//! starts it again, and only while it may run, and what a plugin asks for because of an act is due
//! when that act stops counting.

use geppio_plugin_api::{Capability, limits};

use super::desk::*;
use super::*;
use crate::Due;
use crate::broker::{EndCause, IDLE_MS, Placement, RESTART_WAITS_MS};

fn due(desk: &Desk, ms: u64) -> Due {
    desk.broker.next_due(at(ms))
}

fn due_at(ms: u64) -> Due {
    Due::At(at(ms).monotonic)
}

fn running(desk: &Desk) -> Option<InstanceId> {
    desk.broker.instance_of(desk.agents)
}

#[test]
fn a_plugin_in_view_is_due_for_nothing() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    assert_eq!(due(&desk, 0), Due::Never);
    desk.broker.tick(at(2 * IDLE_MS));
    assert_eq!(running(&desk), Some(guest.id));
    // Out of view, it is told at once, and suspended when it did nothing since.
    desk.place("agents", Placement::Hidden, at(2 * IDLE_MS));
    assert_eq!(due(&desk, 2 * IDLE_MS), Due::Now);
    let hidden = desk.takes(&guest, at(2 * IDLE_MS));
    assert_eq!(hidden, [told("agents", visible(false), 0)]);
    assert_eq!(due(&desk, 2 * IDLE_MS), due_at(3 * IDLE_MS));
    desk.broker.tick(at(3 * IDLE_MS));
    assert_eq!(running(&desk), None);
    assert_eq!(due(&desk, 3 * IDLE_MS), Due::Never);
}

/// A host that said "now" for a plugin the tick does not start would never sleep.
#[test]
fn a_plugin_to_start_again_is_due_only_while_it_may_run() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.broker.end(guest.id, EndCause::Narrowed, now());
    assert_eq!(due(&desk, 0), Due::Now, "no failure, no wait");
    desk.broker.tick(now());
    assert!(running(&desk).is_some_and(|id| id != guest.id));
    // In view all the same, and nobody starts it.
    desk.broker.pause(desk.agents, now()).unwrap();
    assert_eq!(due(&desk, 0), Due::Never, "paused");
    desk.broker.resume(desk.agents).unwrap();
    assert_eq!(due(&desk, 0), Due::Now, "allowed again");
    let refusing = Policy::open().denying(Capability::Surface);
    desk.broker.set_policy(refusing, now());
    assert_eq!(due(&desk, 0), Due::Never, "it may not draw");
}

/// The waits before a plugin in view starts again: the host sleeps through each and is on time.
#[test]
fn a_plugin_that_failed_in_view_is_due_when_its_wait_is_over() {
    let [first, second] = RESTART_WAITS_MS;
    let failure = EndCause::StartTimeout;
    for (causes, waits) in [
        (vec![failure.clone(), failure], vec![first, second]),
        (
            vec![EndCause::Slow, EndCause::Slow],
            vec![second, 2 * second],
        ),
    ] {
        let mut desk = Desk::new();
        desk.place("agents", Placement::Shown, now());
        let mut moment = 0;
        for (cause, wait) in causes.into_iter().zip(waits) {
            let run = running(&desk).unwrap();
            desk.broker.end(run, cause.clone(), at(moment));
            assert_eq!(due(&desk, moment), due_at(moment + wait), "{cause:?}");
            moment += wait;
            desk.broker.tick(at(moment - 1));
            assert_eq!(running(&desk), None);
            assert_eq!(due(&desk, moment - 1), due_at(moment));
            assert_eq!(due(&desk, moment), Due::Now);
            desk.broker.tick(at(moment));
            assert!(running(&desk).is_some());
        }
    }
}

/// A surface nobody opened and a move of the focus nobody took last as long as the act they answer:
/// the host wakes to drop them, and once.
#[test]
fn what_a_plugin_asked_for_is_due_when_its_act_stops_counting() {
    for (call, waited) in [
        (show("conversation"), 0),
        (show("conversation"), 700),
        (focus("agents", "send"), 0),
        (focus("agents", "send"), 700),
    ] {
        let mut desk = Desk::new();
        let mut guest = desk.drawn();
        // The act came `waited` ms after the person did it.
        desk.did("agents", click("send"), waited, now());
        let event = desk.takes_one(&guest, now());
        assert_eq!(event, Some(told("agents", click("send"), 0)));
        let asked = desk.ask(&mut guest, call.clone(), now());
        assert_eq!(asked, Ok(json!(null)));
        let end = limits::UI_ACT_MS - waited;
        assert_eq!(due(&desk, 0), due_at(end), "{call:?}");
        desk.broker.tick(at(end - 1));
        assert!(desk.broker.surfaces.asks(desk.agents));
        assert_eq!(due(&desk, end - 1), due_at(end));
        desk.broker.tick(at(end));
        assert!(!desk.broker.surfaces.asks(desk.agents));
        assert_eq!(due(&desk, end), Due::Never);
    }
}

/// What only a grant for once allowed is over at the tick after it was used, and the host does not
/// sleep before that tick.
#[test]
fn a_surface_that_was_allowed_once_is_due_to_close_at_once() {
    let mut desk = Desk::new();
    desk.allow(desk.agents, Capability::Panel, Lifetime::Once, now());
    desk.place("agents", Placement::Shown, now());
    let guest = Guest::start(&mut desk.broker, desk.agents);
    let events = desk.takes(&guest, now());
    assert_eq!(events, [told("agents", visible(true), 0)]);
    assert_eq!(due(&desk, 0), Due::Now, "used, and still open");
    desk.broker.tick(now());
    assert_eq!(names(&desk.changes(now())), ["closed agents"]);
    let events = desk.takes(&guest, now());
    assert_eq!(events, [told("agents", visible(false), 0)]);
    assert_eq!(due(&desk, 0), due_at(IDLE_MS));
}
