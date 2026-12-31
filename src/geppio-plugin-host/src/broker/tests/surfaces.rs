//! What a plugin's surfaces hold: the latest tree and the latest values, whose surface a name is,
//! what starts a plugin and keeps it awake, and what an ended, stopped or updated one leaves.
//! Who may have a surface is `allowed.rs`'s.

use std::sync::Arc;

use geppio_plugin_api::protocol::{InvalidReason, LogLevel, ReplyError, SourceValue};
use geppio_plugin_api::{Budget, Capability, Pointer, limits};

use super::desk::*;
use super::*;
use crate::activity::{About, Verdict};
use crate::broker::{
    EndCause, FAILURES, Handling, IDLE_MS, InterfaceChange, Placement, RESTART_WAITS_MS, Run,
};

const SHOWN: Placement = Placement::Shown;
const HIDDEN: Placement = Placement::Hidden;

fn done() -> Result<Value, ReplyError> {
    Ok(json!(null))
}

/// The refusal of a request for its member at `at`.
fn invalid(at: &str) -> ReplyError {
    let members = at.split('/').skip(1);
    let field = members.fold(Pointer::root(), |field, member| field.key(member));
    ReplyError::Invalid {
        reason: InvalidReason::Params,
        field: Some(field),
    }
}

/// What the plugin wrote in its log, or the host for it.
fn log(desk: &Desk) -> Vec<(LogLevel, String)> {
    let lines = desk.broker.log(desk.agents);
    lines
        .map(|line| (line.level(), line.raw().to_owned()))
        .collect()
}

// ---- Trees and values ---------------------------------------------------------------------

#[test]
fn only_the_latest_tree_waits() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    for note in ["one", "two", "three"] {
        assert_eq!(desk.ask(&mut guest, draw("agents", note), now()), done());
    }
    let latest = InterfaceChange::Tree {
        installation: desk.agents,
        surface: surface("agents"),
        tree: Arc::new(tree(board("three", 0))),
        run: guest.id,
        hears_from: 1,
    };
    assert_eq!(desk.changes(now()), [latest]);
    assert_eq!(desk.changes(now()), []);
}

#[test]
fn an_unchanged_tree_is_not_handed_over() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    assert_eq!(desk.ask(&mut guest, draw("agents", ""), now()), done());
    assert_eq!(desk.changes(now()), []);
    assert_eq!(desk.ask(&mut guest, draw("agents", "new"), now()), done());
    assert_eq!(names(&desk.changes(now())), ["tree agents"]);
}

/// Out of view it is open all the same: it shows what the plugin drew meanwhile as it comes back,
/// and the interface has nothing to do with it before.
#[test]
fn a_hidden_surface_takes_a_tree() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    desk.place("agents", HIDDEN, now());
    desk.takes(&guest, now());
    assert_eq!(desk.ask(&mut guest, draw("agents", "new"), now()), done());
    assert_eq!(desk.changes(now()), []);
    desk.place("agents", SHOWN, now());
    assert_eq!(names(&desk.changes(now())), ["tree agents"]);
}

/// The interface keeps what the person gave a control by an act this run hears, and applies the
/// rest of a run's first tree, so it has to come even when it is equal.
#[test]
fn a_runs_first_tree_is_handed_over_though_equal() {
    let mut desk = Desk::new();
    let first = desk.drawn();
    desk.does("agents", click("send"), now());
    desk.takes(&first, now());
    // Told by none yet: it waits as the first run ends.
    desk.does("agents", typed("a"), now());
    first.raw(&mut desk.broker, "{}");
    let mut second = Guest::start(&mut desk.broker, desk.agents);
    let (_, answer) = desk.ask_past(&mut second, draw("agents", ""), now());
    assert_eq!(answer, done());
    let tree = InterfaceChange::Tree {
        installation: desk.agents,
        surface: surface("agents"),
        tree: Arc::new(tree(board("", 0))),
        run: second.id,
        hears_from: 2,
    };
    assert_eq!(desk.changes(now()), [tree]);
    assert_eq!(desk.ask(&mut second, draw("agents", ""), now()), done());
    assert_eq!(desk.changes(now()), [], "only the first");
}

/// With each tree goes the first act its run hears: the first of those that waited as it started,
/// or the next one when none did. Numbers count from 1, those of the runs as well.
#[test]
fn a_tree_says_the_first_act_its_run_hears() {
    let mut desk = Desk::new();
    // This one started before the plugin had a surface.
    let mut run = Guest::start(&mut desk.broker, desk.agents);
    desk.place("agents", SHOWN, now());
    assert_eq!(run.id.number(), 1);
    assert_eq!(hears(&mut desk, &mut run), 1);
    // The run was told of 1: the next one hears from 2, which nobody did yet.
    desk.does("agents", click("send"), now());
    desk.takes(&run, now());
    assert_eq!(
        hears(&mut desk, &mut run),
        1,
        "the same for each of its trees"
    );
    run = next_run(&mut desk, &run);
    assert_eq!(run.id.number(), 2);
    assert_eq!(hears(&mut desk, &mut run), 2);
    // 2 and 3 wait as it ends.
    desk.does("agents", click("send"), now());
    desk.does("agents", typed("a"), now());
    run = next_run(&mut desk, &run);
    assert_eq!(hears(&mut desk, &mut run), 2);
    // Of 4 to 20 the first is lost, one more than may wait.
    for _ in 0..=limits::UI_ACTS {
        desk.does("agents", click("send"), now());
    }
    run = next_run(&mut desk, &run);
    assert_eq!(hears(&mut desk, &mut run), 5);
    // 21 is about nothing the tree has: no run is told of it.
    desk.does("agents", click("gone"), now());
    run = next_run(&mut desk, &run);
    assert_eq!(hears(&mut desk, &mut run), 22);
    // One that starts the plugin is the first its run hears.
    desk.broker.stop(desk.agents, now()).unwrap();
    desk.changes(now());
    desk.does("agents", click("send"), now());
    let id = desk.broker.instance_of(desk.agents).unwrap();
    assert!(id != run.id);
    run = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(hears(&mut desk, &mut run), 22);
}

/// One that started before its plugin had a surface, or anything that is kept with them, hears from
/// the first there is.
#[test]
fn a_run_older_than_its_surfaces_hears_from_the_first_act() {
    let mut desk = Desk::new();
    let gone = desk.broker.uninstall(desk.agents, DataChoice::Keep, now());
    gone.unwrap();
    let surfaces: (&[&str], &[&str]) = (&["conversation"], &["agents"]);
    let manifest = drawing(AGENTS, surfaces, json!([]), json!([]));
    let again = installation(AGENTS, 7);
    let installed = desk.broker.install(again, manifest, Vec::new(), now());
    installed.unwrap();
    desk.gives_tables();
    let allowed = Lifetime::UntilRevoked;
    desk.allow(desk.agents, Capability::Panel, allowed, now());
    desk.changes(now());
    let mut run = Guest::start(&mut desk.broker, desk.agents);
    desk.place("agents", SHOWN, now());
    assert_eq!(hears(&mut desk, &mut run), 1);
}

/// `run` ends through no fault of its own, and the next one starts.
fn next_run(desk: &mut Desk, run: &Guest) -> Guest {
    desk.broker.end(run.id, EndCause::Slow, now());
    Guest::start(&mut desk.broker, desk.agents)
}

/// The first act that `run` hears, as the tree it draws now says. It takes what waited for it.
fn hears(desk: &mut Desk, run: &mut Guest) -> u64 {
    let drawn = format!("{} {}", run.id.number(), run.next);
    let (_, answer) = desk.ask_past(run, draw("agents", &drawn), now());
    assert_eq!(answer, done());
    let changes = desk.changes(now());
    match changes.as_slice() {
        [InterfaceChange::Tree { hears_from, .. }] => *hears_from,
        other => panic!("not its tree: {other:?}"),
    }
}

#[test]
fn a_plugin_cannot_name_anothers_surface() {
    let mut desk = Desk::new();
    desk.drawn();
    // Another plugin with a widget of the same name and a panel of its own, both open.
    let surfaces: (&[&str], &[&str]) = (&["conversation"], &["notes"]);
    let manifest = drawing("acme.notes", surfaces, json!([]), json!([]));
    let notes = desk.install(installation("acme.notes", 8), manifest);
    desk.place("conversation", SHOWN, now());
    let panel = surface("notes");
    desk.broker.place(notes, &panel, SHOWN, now()).unwrap();
    let mut guest = Guest::start(&mut desk.broker, notes);
    guest.frames(&mut desk.broker);
    let absent = Err(invalid("/surface"));
    let asks = [
        draw("agents", "x"),
        focus("agents", "send"),
        show("agents"),
        // A status item is no surface to draw in.
        draw("status", "x"),
        show("status"),
    ];
    for call in asks {
        assert_eq!(desk.ask(&mut guest, call, now()), absent);
    }
    // The name both have is each one's own: here it is not open, whatever the other's is.
    let own = desk.ask(&mut guest, draw("conversation", "x"), now());
    assert_eq!(own, Err(ReplyError::Unavailable));
    assert_eq!(desk.changes(now()), [], "nothing of the other's");
    let given = [draw("notes", "x"), values(&[("a", Some("x"))])];
    for call in given {
        assert_eq!(desk.ask(&mut guest, call, now()), done());
    }
    let changes = desk.changes(now());
    assert_eq!(names(&changes), ["tree notes", "values agents"]);
    let of_notes = |change: &InterfaceChange| match change {
        InterfaceChange::Tree { installation, .. }
        | InterfaceChange::Values { installation, .. } => *installation == notes,
        _ => false,
    };
    assert!(changes.iter().all(of_notes), "each under its own plugin");
}

#[test]
fn a_tree_is_checked_against_the_tables_and_its_fault_is_in_the_log() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    let label = |text: &str| json!({"kind": "button", "key": "a", "label": {"text": text}});
    let unknown = render("agents", label("agents.none"));
    let refused = desk.ask(&mut guest, unknown, now());
    assert_eq!(refused, Err(invalid("/tree/label/text")));
    // One the reader refuses, with the reason that its answer does not give.
    let long = "x".repeat(limits::TEXT_DATA_UNITS + 1);
    let long = json!({"kind": "text", "text": {"data": long}});
    let refused = desk.draw_as_written(&mut guest, "agents", &long);
    assert_eq!(refused, Err(invalid("/tree/text/data")));
    let line = |text: &str| (LogLevel::Warn, text.to_owned());
    let lines = [
        line("ui.render /tree/label/text: TextMissing"),
        line("ui.render /tree/text/data: TooLong"),
    ];
    assert_eq!(log(&desk), lines);
    assert_eq!(desk.changes(now()), []);
    let record = desk.broker.grants().activity(desk.agents).unwrap();
    let last = record.decisions().last();
    let last = last.map(|entry| (entry.about.clone(), entry.verdict, entry.count));
    let panel = About::Capability(Capability::Panel);
    assert_eq!(last, Some((panel, Verdict::Invalid, 2)));
    // The tree before goes on: the person acts on it, and the plugin still finds its nodes.
    desk.does("agents", click("send"), now());
    let clicked = [told("agents", click("send"), 0)];
    assert_eq!(desk.takes(&guest, now()), clicked);
    let moved = desk.ask(&mut guest, focus("agents", "draft"), now());
    assert_eq!(moved, done());
    assert_eq!(names(&desk.changes(now())), ["focus agents draft"]);
    // Drawing where nothing is open is no fault of a tree.
    let refused = desk.ask(&mut guest, draw("conversation", ""), now());
    assert_eq!(refused, Err(ReplyError::Unavailable));
    assert_eq!(log(&desk), lines);
}

/// `ui.render` in `name`, the next request of `guest`, in a frame of `bytes`: from 258,500 to the
/// most a frame may have.
fn filled(guest: &Guest, name: &str, bytes: usize) -> MethodCall {
    let text = |units: usize| json!({"kind": "text", "text": {"data": "x".repeat(units)}});
    let view = |last: usize| {
        let mut children = vec![text(4_000); 64];
        children.push(text(last));
        render(name, json!({"kind": "column", "children": children}))
    };
    let id = RequestId::new(guest.next + 1).unwrap();
    let length = |call: MethodCall| {
        ToHost::Request {
            id,
            held: None,
            call,
        }
        .encode()
        .len()
    };
    let call = view(1 + bytes - length(view(1)));
    assert_eq!(length(call.clone()), bytes);
    call
}

/// The largest request there can be: four of them fill the total of a plugin's trees.
const FULL: usize = limits::FRAME_BYTES;

/// `guest` draws in `name` at `at`, by a request of `bytes`.
fn fill(
    desk: &mut Desk,
    guest: &mut Guest,
    (name, bytes): (&str, usize),
    at: Now,
) -> Result<Value, ReplyError> {
    let call = filled(guest, name, bytes);
    desk.ask(guest, call, at)
}

/// The smallest tree there can be, in the panel `list`.
fn least() -> MethodCall {
    render("list", json!({"kind": "divider"}))
}

fn past_the_total() -> Result<Value, ReplyError> {
    Err(ReplyError::BudgetExceeded(Budget::UiTrees))
}

/// A plugin whose four widgets hold as much as its trees may together, all taken by the
/// interface, and whose panel `list` is closed.
fn full_of_trees() -> (Desk, Guest) {
    assert_eq!(limits::UI_TREES_BYTES, 4 * FULL);
    let mut desk = Desk::new();
    let notes = ["one", "two", "three", "four"];
    let surfaces: (&[&str], &[&str]) = (&notes, &["list"]);
    let manifest = drawing("acme.notes", surfaces, json!([]), json!([]));
    desk.agents = desk.install(installation("acme.notes", 8), manifest);
    for name in notes {
        desk.place(name, SHOWN, now());
    }
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    guest.frames(&mut desk.broker);
    for name in notes {
        assert_eq!(fill(&mut desk, &mut guest, (name, FULL), now()), done());
    }
    assert_eq!(names(&desk.changes(now())).len(), notes.len());
    (desk, guest)
}

/// The latest trees of a plugin share one total, each as the request that brought it. The surface
/// it just asked for counts as an open one: with the total full the smallest tree finds no room,
/// and none is read to say what is wrong in it.
#[test]
fn a_plugins_trees_have_a_total() {
    let (mut desk, mut guest) = full_of_trees();
    desk.does("status", item(), now());
    assert_eq!(desk.takes(&guest, now()), [told("status", item(), 0)]);
    assert_eq!(desk.ask(&mut guest, show("list"), now()), done());
    assert_eq!(desk.ask(&mut guest, least(), now()), past_the_total());
    let faulty = desk.draw_as_written(&mut guest, "list", &json!({"kind": "canvas"}));
    assert_eq!(faulty, past_the_total());
    assert_eq!(names(&desk.changes(now())), ["show list"]);
}

/// Nor is more read in one delivery than a plugin may show at once: a script that draws over itself
/// would keep the host reading. Past that a tree is refused unread, whatever is wrong in it, until
/// the plugin took its next frame.
#[test]
fn a_delivery_reads_no_more_trees_than_a_plugin_may_show() {
    let (mut desk, mut guest) = full_of_trees();
    for bytes in [FULL, FULL, FULL] {
        let call = filled(&guest, "one", bytes);
        guest.request(&mut desk.broker, call);
    }
    // One that has nowhere to be drawn is not read, and is no part of it.
    guest.request(&mut desk.broker, least());
    let last = filled(&guest, "one", FULL - 1);
    guest.request(&mut desk.broker, last);
    desk.sends_as_written(&mut guest, "one", &json!({"kind": "canvas"}));
    let small = render("one", json!({"kind": "divider"}));
    guest.request(&mut desk.broker, small.clone());
    let frames = guest.frames(&mut desk.broker).into_iter();
    let answers = frames.map(|frame| match frame {
        ToGuest::Reply { outcome, .. } => outcome.map(|value| value.value().clone()),
        other => panic!("not an answer: {other:?}"),
    });
    let answers: Vec<_> = answers.collect();
    let closed = Err(ReplyError::Unavailable);
    let (read, past) = answers.split_at(5);
    assert_eq!(read, [done(), done(), done(), closed, done()]);
    assert_eq!(past, [past_the_total(), past_the_total()]);
    assert_eq!(log(&desk), [], "nothing is said of one that is not read");
    assert_eq!(names(&desk.changes(now())), ["tree one"], "the last read");
    assert_eq!(desk.ask(&mut guest, small, now()), done());
}

/// The next tree of a surface takes the place of its last, so a smaller one gives room back; and
/// one that finds none leaves what was there.
#[test]
fn a_tree_that_is_replaced_gives_its_room_back() {
    let (mut desk, mut guest) = full_of_trees();
    desk.place("list", SHOWN, now());
    desk.takes(&guest, now());
    assert_eq!(desk.ask(&mut guest, least(), now()), past_the_total());
    let smaller = fill(&mut desk, &mut guest, ("one", FULL - 1_000), now());
    assert_eq!(smaller, done());
    assert_eq!(desk.ask(&mut guest, least(), now()), done());
    assert_eq!(names(&desk.changes(now())), ["tree list", "tree one"]);
    let larger = fill(&mut desk, &mut guest, ("one", FULL), now());
    assert_eq!(larger, past_the_total());
    assert_eq!(desk.changes(now()), [], "it shows its last");
}

/// A surface that closes gives back the room of its tree, and so does one the plugin asked for
/// and nobody opened in time, at the next tick.
#[test]
fn a_surface_that_closes_gives_back_the_room_of_its_tree() {
    let (mut desk, mut guest) = full_of_trees();
    desk.place("two", Placement::Closed, now());
    desk.does("status", item(), now());
    desk.takes(&guest, now());
    assert_eq!(desk.ask(&mut guest, show("list"), now()), done());
    for _ in 0..2 {
        // The second in the room of the first.
        let asked = fill(&mut desk, &mut guest, ("list", FULL), now());
        assert_eq!(asked, done());
    }
    let late = at(limits::UI_ACT_MS);
    desk.place("two", SHOWN, late);
    desk.takes(&guest, late);
    let early = fill(&mut desk, &mut guest, ("two", FULL), late);
    assert_eq!(early, past_the_total());
    desk.broker.tick(late);
    let then = fill(&mut desk, &mut guest, ("two", FULL), late);
    assert_eq!(then, done());
}

/// The tables belong to a version of the plugin: until the application gave those of the new one,
/// nothing the plugin draws can be checked. The surfaces that were open stay and move as before,
/// no other opens, and a run that started meanwhile is told once more of those in view as the
/// tables come, or it would never draw them.
#[test]
fn an_updated_plugin_draws_nothing_before_its_tables_come() {
    let mut desk = Desk::new();
    desk.in_view();
    desk.update((&["conversation"], &["agents"]));
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    let shown = [told("agents", visible(true), 0)];
    assert_eq!(desk.takes(&guest, now()), shown);
    let early = desk.ask(&mut guest, draw("agents", ""), now());
    assert_eq!(early, Err(ReplyError::Unavailable));
    for placement in [HIDDEN, SHOWN] {
        desk.place("agents", placement, now());
    }
    assert_eq!(desk.takes(&guest, now()), shown);
    let closed = surface("conversation");
    let placed = desk.broker.place(desk.agents, &closed, SHOWN, now());
    assert_eq!(placed, Err(crate::HostError::NoTexts));
    desk.gives_tables();
    assert_eq!(desk.takes(&guest, now()), shown);
    assert_eq!(desk.ask(&mut guest, draw("agents", ""), now()), done());
    // Others in their place are no news.
    desk.gives_tables();
    assert_eq!(desk.takes(&guest, now()), []);
}

/// Those read from the files of the version before may come after the update, or after the plugin
/// was installed anew: they are refused, and what the plugin draws still waits for its own.
#[test]
fn the_tables_of_an_earlier_edition_are_refused() {
    let mut desk = Desk::new();
    desk.in_view();
    let tables = || Arc::new(texts());
    let first = desk.broker.edition(desk.agents).unwrap();
    desk.update((&["conversation"], &["agents"]));
    let second = desk.broker.edition(desk.agents).unwrap();
    let outdated = Err(crate::HostError::Outdated);
    let given = desk.broker.set_texts(desk.agents, first, tables());
    assert_eq!(given, outdated);
    let mut guest = Guest::start(&mut desk.broker, desk.agents);
    desk.takes(&guest, now());
    let early = desk.ask(&mut guest, draw("agents", ""), now());
    assert_eq!(early, Err(ReplyError::Unavailable));
    let given = desk.broker.set_texts(desk.agents, second, tables());
    assert_eq!(given, Ok(()));
    let shown = [told("agents", visible(true), 0)];
    assert_eq!(desk.takes(&guest, now()), shown);
    assert_eq!(desk.ask(&mut guest, draw("agents", ""), now()), done());

    let gone = desk.broker.uninstall(desk.agents, DataChoice::Keep, now());
    gone.unwrap();
    assert_eq!(desk.broker.edition(desk.agents), None);
    let given = desk.broker.set_texts(desk.agents, second, tables());
    assert_eq!(given, Err(crate::HostError::Unknown));
    let manifest = drawing(
        AGENTS,
        (&["conversation"], &["agents"]),
        json!([]),
        json!([]),
    );
    let again = installation(AGENTS, 7);
    let installed = desk.broker.install(again, manifest, Vec::new(), now());
    installed.unwrap();
    let given = desk.broker.set_texts(desk.agents, second, tables());
    assert_eq!(given, outdated);
}

/// The interface is told of every edition there is, and that there is none any more, though nothing
/// was drawn: only so can it say of which one it speaks.
#[test]
fn the_interface_is_told_of_each_edition() {
    let mut desk = Desk::new();
    let mut before = desk.file().edition;
    for _ in 0..2 {
        desk.update((&["conversation"], &["agents"]));
        let edition = desk.broker.edition(desk.agents);
        assert!(edition.is_some_and(|edition| edition != before));
        let told = InterfaceChange::Cleared {
            installation: desk.agents,
            edition,
        };
        assert_eq!(desk.changes(now()), [told]);
        assert_eq!(desk.changes(now()), []);
        before = desk.file().edition;
    }
    let gone = desk.broker.uninstall(desk.agents, DataChoice::Keep, now());
    gone.unwrap();
    let told = InterfaceChange::Cleared {
        installation: desk.agents,
        edition: None,
    };
    assert_eq!(desk.changes(now()), [told]);
}

/// Tables that come before the run took that a surface is in view: it is told once, and first.
#[test]
fn a_run_that_was_not_told_yet_is_not_told_twice_as_its_tables_come() {
    let mut desk = Desk::new();
    desk.in_view();
    desk.update((&["conversation"], &["agents"]));
    assert_eq!(names(&desk.changes(now())), ["cleared"]);
    let guest = Guest::start(&mut desk.broker, desk.agents);
    desk.does("agents", click("send"), now());
    desk.gives_tables();
    assert_eq!(
        desk.takes(&guest, now()),
        [
            told("agents", visible(true), 0),
            told("agents", click("send"), 0),
        ]
    );
}

#[test]
fn only_the_latest_values_wait_and_a_removed_one_that_was_never_taken_leaves_nothing() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let steps = [
        values(&[("count", Some("1")), ("note", Some("x"))]),
        values(&[("count", Some("2")), ("note", None)]),
    ];
    for step in steps {
        assert_eq!(desk.ask(&mut guest, step, now()), done());
    }
    let given = |changes: &[InterfaceChange]| match changes {
        [InterfaceChange::Values { values, .. }] => values.clone(),
        other => panic!("not one source: {other:?}"),
    };
    let only = |call: MethodCall| match call {
        MethodCall::UiValues { values, .. } => values,
        other => panic!("{other:?}"),
    };
    let count = values(&[("count", Some("2"))]);
    assert_eq!(given(&desk.changes(now())), only(count.clone()));
    // The same value again is no change; one the interface has is removed there too.
    assert_eq!(desk.ask(&mut guest, count, now()), done());
    assert_eq!(desk.changes(now()), []);
    let gone = values(&[("count", None)]);
    assert_eq!(desk.ask(&mut guest, gone.clone(), now()), done());
    assert_eq!(given(&desk.changes(now())), only(gone));
}

/// A text of a value is as long as its request may bring, and counts as long as it is.
#[test]
fn a_value_holds_a_long_text() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let long = "x".repeat(limits::FRAME_BYTES - 1_000);
    let moment = |n: u64| now().after(n * 1_000);
    let most = limits::UI_VALUES_BYTES / long.len();
    for n in 0..=most {
        let field = format!("f{n}");
        let answer = desk.ask(
            &mut guest,
            values(&[(&field, Some(&long))]),
            moment(n as u64),
        );
        let room = (n + 1) * ("agents".len() + field.len() + long.len()) <= limits::UI_VALUES_BYTES;
        let refused = Err(ReplyError::BudgetExceeded(Budget::UiValues));
        assert_eq!(answer, if room { done() } else { refused }, "{n}");
    }
    let changes = desk.changes(moment(9));
    let [InterfaceChange::Values { values, .. }] = changes.as_slice() else {
        panic!("not one source");
    };
    let whole = |value: &Option<SourceValue>| *value == SourceValue::text(&long);
    assert!(values.values().all(whole));
}

/// Past the number or the bytes the whole request is refused, and nothing of it is set.
#[test]
fn a_plugin_holds_so_many_values_and_no_more() {
    let refused = Err(ReplyError::BudgetExceeded(Budget::UiValues));
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    // Ten texts of 4,000 bytes a request, until one more would pass the bytes.
    let size = |field: &str| "agents".len() + field.len() + 4_000;
    let text = "x".repeat(4_000);
    let mut bytes = 0;
    let mut moment = now();
    for n in 0.. {
        moment = moment.after(100);
        let fields: Vec<String> = (0..10).map(|i| format!("f{n:03}x{i}")).collect();
        let given: Vec<_> = fields.iter().map(|f| (f.as_str(), Some(&*text))).collect();
        let more: usize = fields.iter().map(|f| size(f)).sum();
        let answer = desk.ask(&mut guest, values(&given), moment);
        if bytes + more > limits::UI_VALUES_BYTES {
            assert_eq!(answer, refused, "{bytes} bytes set");
            break;
        }
        assert_eq!(answer, done(), "{bytes} bytes set");
        bytes += more;
    }
    assert!(bytes > limits::UI_VALUES_BYTES / 2);
    // Setting fields again counts them once: there was no room for ten more.
    let fields: Vec<String> = (0..10).map(|i| format!("f000x{i}")).collect();
    let given: Vec<_> = fields.iter().map(|f| (f.as_str(), Some(&*text))).collect();
    assert_eq!(desk.ask(&mut guest, values(&given), moment), done());

    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let all: Vec<String> = (0..limits::UI_VALUES_HELD)
        .map(|n| format!("f{n}"))
        .collect();
    let mut moment = now();
    for fields in all.chunks(*limits::UI_VALUES.end()) {
        moment = moment.after(100);
        let given: Vec<_> = fields.iter().map(|f| (f.as_str(), Some("1"))).collect();
        assert_eq!(desk.ask(&mut guest, values(&given), moment), done());
    }
    let mixed = values(&[("f0", Some("2")), ("more", Some("1"))]);
    assert_eq!(desk.ask(&mut guest, mixed, moment), refused);
    let one = SourceValue::text("1");
    let changes = desk.changes(moment);
    let handed = changes.iter().map(|change| match change {
        InterfaceChange::Values { values, .. } => {
            assert!(values.values().all(|value| *value == one), "f0 as it was");
            values.len()
        }
        other => panic!("{other:?}"),
    });
    assert_eq!(handed.sum::<usize>(), limits::UI_VALUES_HELD);
}

/// The value stands where the status item's text does, among the host's own labels: it keeps
/// their rule each time it is set, and the last good one stays; what is wrong with it is in the
/// plugin's log. The same field of another source is any text, and a flag there is no text.
#[test]
fn a_status_items_value_keeps_the_rule_of_a_label() {
    let mut desk = Desk::new();
    let mut guest = desk.in_view();
    let mut sets = |desk: &mut Desk, text: &str| {
        let text = SourceValue::text(text).unwrap();
        let call = values_of(vec![("note", Some(text.clone())), ("state", Some(text))]);
        desk.ask(&mut guest, call, now())
    };
    assert_eq!(sets(&mut desk, "3 running"), done());
    desk.changes(now());
    let long = "x".repeat(limits::NAME_UNITS + 1);
    let bad = ["", "two\nlines", &long, "GeppIO needs you", " edge "];
    for text in bad {
        let refused = sets(&mut desk, text);
        assert_eq!(refused, Err(invalid("/values/state")), "{text:?}");
    }
    assert_eq!(desk.changes(now()), [], "nor is the other field set");
    let why = ["Empty", "Character", "TooLong", "Reserved", "Edge"];
    let line = |why: &str| (LogLevel::Warn, format!("ui.values /values/state: {why}"));
    assert_eq!(log(&desk), why.map(line));
    for (field, value) in [
        ("note", SourceValue::text(&long).unwrap()),
        ("state", SourceValue::Flag(true)),
    ] {
        let call = values_of(vec![(field, Some(value))]);
        assert_eq!(desk.ask(&mut guest, call, now()), done(), "{field}");
    }
    let MethodCall::UiValues { values, .. } = values(&[("state", Some(&long))]) else {
        panic!("not values");
    };
    let source = Name::parse_endpoint("other").unwrap();
    let other = MethodCall::UiValues { source, values };
    assert_eq!(
        desk.ask(&mut guest, other, now()),
        done(),
        "of another source"
    );
}

// ---- The plugin's life --------------------------------------------------------------------

#[test]
fn showing_a_surface_starts_the_plugin() {
    let mut desk = Desk::new();
    desk.place("agents", HIDDEN, now());
    assert_eq!(desk.broker.instance_of(desk.agents), None, "out of view");
    desk.place("agents", SHOWN, now());
    assert!(desk.broker.instance_of(desk.agents).is_some());
}

#[test]
fn a_shown_surface_keeps_it_awake_and_a_hidden_one_does_not() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.broker.tick(at(IDLE_MS * 4));
    assert_eq!(desk.broker.instance_of(desk.agents), Some(guest.id));
    desk.place("agents", HIDDEN, at(IDLE_MS * 4));
    desk.broker.tick(at(IDLE_MS * 4));
    assert!(desk.broker.instance_of(desk.agents).is_some(), "it is told");
    desk.takes(&guest, at(IDLE_MS * 4));
    desk.broker.tick(at(IDLE_MS * 5 - 1));
    assert!(desk.broker.instance_of(desk.agents).is_some(), "told last");
    desk.broker.tick(at(IDLE_MS * 5));
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    let end = desk.broker.ends(desk.agents).last().unwrap();
    assert_eq!(end.cause, EndCause::Idle);
}

#[test]
fn a_sleeping_plugin_keeps_what_it_drew() {
    let mut desk = Desk::new();
    let mut guest = desk.drawn();
    let set = values_of(vec![("busy", Some(SourceValue::Flag(true)))]);
    assert_eq!(desk.ask(&mut guest, set, now()), done());
    assert_eq!(names(&desk.changes(now())), ["values agents"]);
    desk.place("agents", HIDDEN, now());
    desk.takes(&guest, now());
    let later = at(IDLE_MS);
    desk.broker.tick(later);
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    assert_eq!(desk.changes(later), [], "nothing is cleared");
    // Its tree and its values still say what the person can act on, and an act there starts it.
    for off in ["no", "send"] {
        desk.does("agents", click(off), later);
        assert_eq!(desk.broker.instance_of(desk.agents), None, "{off}");
    }
    desk.does("agents", typed("a"), later);
    let again = Guest::start(&mut desk.broker, desk.agents);
    let events = desk.takes(&again, later);
    assert_eq!(events, [told("agents", typed("a"), 0)]);
}

/// An act that an instance ended without taking starts the next one too, with nothing in view.
#[test]
fn an_act_that_waits_starts_the_next_run() {
    let mut desk = Desk::new();
    desk.does("status", item(), now());
    let guest = Guest::start(&mut desk.broker, desk.agents);
    guest.raw(&mut desk.broker, "{}");
    desk.broker.tick(at(RESTART_WAITS_MS[0]));
    assert!(desk.broker.instance_of(desk.agents).is_some());
    let again = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(desk.takes(&again, now()), [told("status", item(), 0)]);
}

/// Its instance failed with a click waiting: the tick starts another once the wait is over, told
/// first of every surface in view, then of the click. What the ended one drew stays meanwhile.
#[test]
fn a_new_run_is_told_first_what_is_in_view() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    desk.place("conversation", SHOWN, now());
    desk.takes(&guest, now());
    // Neither the click nor that it left the view and came back reaches the first one.
    desk.does("agents", click("send"), now());
    desk.takes_one(&guest, now());
    desk.does("agents", click("send"), now());
    desk.place("agents", HIDDEN, now());
    desk.place("agents", SHOWN, now());
    assert_eq!(guest.raw(&mut desk.broker, "{}"), Dispatched::Ended);
    let end = desk.broker.ends(desk.agents).last().unwrap();
    assert_eq!(end.handling, Some(Handling::Interface));
    assert_eq!(desk.changes(now()), [], "one failure clears nothing");
    desk.broker.tick(at(RESTART_WAITS_MS[0] - 1));
    assert_eq!(desk.broker.instance_of(desk.agents), None);
    desk.broker.tick(at(RESTART_WAITS_MS[0]));
    let next = desk.broker.instance_of(desk.agents);
    assert!(next.is_some() && next != Some(guest.id));
    let again = Guest::start(&mut desk.broker, desk.agents);
    assert_eq!(
        desk.takes(&again, now()),
        [
            told("agents", visible(true), 0),
            told("conversation", visible(true), 0),
            told("agents", click("send"), 0),
        ]
    );
}

/// A surface in view never stays with what an ended instance drew, except after the person's
/// Stop: then only showing it, an act on it or starting the plugin again starts it.
#[test]
fn a_plugin_in_view_starts_again_until_the_person_stops_it() {
    let mut desk = Desk::new();
    desk.in_view();
    let running = |desk: &Desk| desk.broker.instance_of(desk.agents).is_some();
    desk.broker.stop(desk.agents, now()).unwrap();
    desk.broker.tick(now());
    assert!(!running(&desk), "stopped");
    desk.place("agents", SHOWN, now());
    desk.broker.tick(now());
    assert!(!running(&desk), "where it was is no news");
    desk.broker.resume(desk.agents).unwrap();
    desk.broker.tick(now());
    assert!(running(&desk), "started again");
    desk.broker.stop(desk.agents, now()).unwrap();
    desk.place("agents", HIDDEN, now());
    desk.broker.tick(now());
    assert!(!running(&desk), "nothing is in view");
    desk.place("agents", SHOWN, now());
    assert!(running(&desk), "shown again");
    // Once something else started it, its surface wants it as before.
    desk.broker.stop(desk.agents, now()).unwrap();
    let started = desk
        .broker
        .activate(desk.agents, StartReason::Demand, now());
    let ended = started.unwrap();
    desk.broker.end(ended, EndCause::Narrowed, now());
    desk.broker.tick(now());
    assert!(running(&desk), "started by something else");
}

/// Never a loop: with its panel in view, a plugin that fails each time starts as often as its
/// failures allow and no more, a second after the first and ten after the second, however long the
/// panel stays and whatever the person does there.
#[test]
fn a_plugin_in_view_that_keeps_failing_ends_suspended() {
    let mut desk = Desk::new();
    desk.place("agents", SHOWN, now());
    // The seconds in which it runs and fails.
    let fails = |desk: &mut Desk, seconds: std::ops::Range<u64>| -> Vec<u64> {
        let ran = seconds.filter(|second| {
            let moment = at(second * 1_000);
            desk.broker.tick(moment);
            let running = desk.broker.instance_of(desk.agents);
            let ended = running.map(|id| desk.broker.dispatch(id, b"{}", moment));
            assert!(matches!(ended, None | Some(Ok(Dispatched::Ended))));
            running.is_some()
        });
        ran.collect()
    };
    assert_eq!(fails(&mut desk, 0..60), [0, 1, 11]);
    assert_eq!(desk.broker.run_state(desk.agents), Some(Run::Suspended));
    desk.does("agents", click("send"), at(60_000));
    desk.place("agents", HIDDEN, at(60_000));
    desk.place("agents", SHOWN, at(60_000));
    assert!(fails(&mut desk, 60..120).is_empty(), "nor by an act");
    // Only the person's word starts it again.
    desk.broker.resume(desk.agents).unwrap();
    assert_eq!(fails(&mut desk, 120..180), [120, 121, 131]);
}

/// Nor is a machine that is slow made slower: a plugin in view that it ended waits ten seconds
/// before it starts again, and longer each time (`slow_ends.rs`), as often as that happens, since it
/// is no failure.
#[test]
fn a_plugin_in_view_that_a_slow_machine_ends_waits_and_is_never_suspended() {
    let mut desk = Desk::new();
    desk.place("agents", SHOWN, now());
    let starts = |second: &u64| {
        let moment = at(second * 1_000);
        desk.broker.tick(moment);
        let running = desk.broker.instance_of(desk.agents);
        if let Some(id) = running {
            desk.broker.end(id, EndCause::Slow, moment);
        }
        running.is_some()
    };
    let started: Vec<u64> = (0..75).filter(starts).collect();
    assert_eq!(started, [0, 10, 30, 70]);
    assert_eq!(desk.broker.run_state(desk.agents), Some(Run::Enabled));
    // The person starts it at once, and so does their word.
    let running = |desk: &Desk| desk.broker.instance_of(desk.agents).is_some();
    desk.broker.tick(at(75_000));
    assert!(!running(&desk));
    desk.broker.resume(desk.agents).unwrap();
    desk.broker.tick(at(75_000));
    assert!(running(&desk));
}

/// After a failure and a slow end the later of the two waits counts.
#[test]
fn a_slow_end_after_a_failure_waits_for_the_later_of_the_two() {
    let [first, second] = RESTART_WAITS_MS;
    let failure = EndCause::StartTimeout;
    for (causes, wait) in [
        ([EndCause::Slow, failure.clone()], second),
        ([failure.clone(), EndCause::Slow], first + second),
        ([failure.clone(), failure], first + second),
    ] {
        let mut desk = Desk::new();
        desk.place("agents", SHOWN, now());
        for (cause, ms) in causes.into_iter().zip([0, first]) {
            let run = desk
                .broker
                .activate(desk.agents, StartReason::Demand, at(ms));
            desk.broker.end(run.unwrap(), cause, at(ms));
        }
        for (ms, runs) in [(wait - 1, false), (wait, true)] {
            desk.broker.tick(at(ms));
            let running = desk.broker.instance_of(desk.agents).is_some();
            assert_eq!(running, runs, "{ms} ms");
        }
    }
}

/// The wait is the tick's: an act of the person starts it at once, and so does a surface that
/// comes into view; saying where one is does not.
#[test]
fn an_act_of_the_person_starts_a_failed_plugin_at_once() {
    type Does = fn(&mut Desk);
    let cases: [(&str, Does, bool); 3] = [
        (
            "clicks",
            |desk| desk.does("agents", click("send"), now()),
            true,
        ),
        (
            "shows it again",
            |desk| {
                desk.place("agents", HIDDEN, now());
                desk.place("agents", SHOWN, now());
            },
            true,
        ),
        ("nothing", |desk| desk.place("agents", SHOWN, now()), false),
    ];
    for (name, does, starts) in cases {
        for cause in [EndCause::StartTimeout, EndCause::Slow] {
            let mut desk = Desk::new();
            let guest = desk.in_view();
            desk.broker.end(guest.id, cause.clone(), now());
            desk.broker.tick(now());
            does(&mut desk);
            let runs = desk.broker.instance_of(desk.agents).is_some();
            assert_eq!(runs, starts, "{name}, {cause:?}");
        }
    }
}

#[test]
fn stopping_pausing_failing_updating_and_uninstalling_clear_the_surface() {
    type End = fn(&mut Desk, &Guest);
    let cases: [(&str, End); 6] = [
        ("stop", |desk, _| {
            desk.broker.stop(desk.agents, now()).unwrap();
        }),
        ("pause", |desk, _| {
            desk.broker.pause(desk.agents, now()).unwrap();
        }),
        ("disable", |desk, _| {
            desk.broker.disable(desk.agents, now()).unwrap();
        }),
        ("fail", |desk, guest| {
            guest.raw(&mut desk.broker, "{}");
            for _ in 1..FAILURES {
                let guest = Guest::start(&mut desk.broker, desk.agents);
                guest.raw(&mut desk.broker, "{}");
            }
        }),
        ("update", |desk, _| {
            // The new manifest has the widget and no panel.
            desk.update((&["conversation"], &[]));
        }),
        ("uninstall", |desk, _| {
            desk.broker
                .uninstall(desk.agents, DataChoice::Keep, now())
                .unwrap();
        }),
    ];
    for (name, end) in cases {
        let mut desk = Desk::new();
        let mut guest = desk.drawn();
        desk.place("conversation", HIDDEN, now());
        // Another tree, a value, a click and a move of the focus wait as it ends.
        desk.does("agents", click("send"), now());
        desk.takes(&guest, now());
        let asks = [
            draw("agents", "new"),
            values(&[("count", Some("1"))]),
            focus("agents", "send"),
        ];
        for call in asks {
            assert_eq!(desk.ask(&mut guest, call, now()), done(), "{name}");
        }
        desk.does("agents", click("send"), now());
        end(&mut desk, &guest);
        let changes = names(&desk.changes(now()));
        if name == "update" {
            assert_eq!(changes, ["cleared", "closed agents"]);
        } else {
            assert_eq!(changes, ["cleared"], "{name}");
        }
        assert_eq!(desk.broker.acts_bytes(desk.agents), 0, "{name}");
        // Where its surfaces are stays, but those the new manifest has no more: an act there is
        // told, by a plugin that may run then. The one in view it is told of in any case.
        let clicked = |of: &str| told(of, click("send"), 0);
        let shown = told("agents", visible(true), 0);
        let expected = match name {
            "stop" => vec![shown, clicked("agents"), clicked("conversation")],
            "update" => vec![clicked("conversation")],
            "uninstall" => Vec::new(),
            _ => vec![shown],
        };
        for of in ["agents", "conversation"] {
            desk.does(of, click("send"), now());
        }
        let installed = desk.broker.resume(desk.agents).is_ok();
        assert_eq!(installed, name != "uninstall");
        let events = installed.then(|| {
            let next = Guest::start(&mut desk.broker, desk.agents);
            desk.takes(&next, now())
        });
        assert_eq!(events.unwrap_or_default(), expected, "{name}");
    }
}

/// What the person allowed was a panel: a widget of the same name is another surface, which the
/// interface places anew.
#[test]
fn an_update_that_changes_a_surfaces_kind_closes_it() {
    let mut desk = Desk::new();
    let guest = desk.in_view();
    desk.update((&["agents"], &["conversation"]));
    assert!(!desk.broker.is_live(guest.id));
    assert_eq!(names(&desk.changes(now())), ["cleared", "closed agents"]);
    desk.broker.tick(now());
    assert_eq!(desk.broker.instance_of(desk.agents), None, "none in view");
}

/// Ending a running plugin would end the work it has under way.
#[test]
fn a_change_of_language_restarts_nothing() {
    let mut desk = Desk::new();
    let guest = desk.drawn();
    desk.broker.set_locale(Locale::PtBr);
    desk.broker.tick(now());
    assert_eq!(desk.broker.instance_of(desk.agents), Some(guest.id));
    assert_eq!(guest.frames(&mut desk.broker), [], "nor is it told");
    assert_eq!(desk.changes(now()), [], "what it drew stays");
    desk.broker.stop(desk.agents, now()).unwrap();
    let demand = StartReason::Demand;
    let next = desk.broker.activate(desk.agents, demand, now()).unwrap();
    let bytes = desk.broker.next_frame(next, now()).unwrap();
    match ToGuest::decode(&bytes).unwrap() {
        ToGuest::Init(init) => assert_eq!(init.locale, Locale::PtBr),
        other => panic!("not its init: {other:?}"),
    }
}
