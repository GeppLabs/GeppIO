//! What a plugin shows, by way of its thread: what changed is handed over once the last of it was
//! taken, always the latest; what the person did is as old as it is, whatever it waited; and what
//! was shown ends with the host.

use std::collections::{BTreeMap, BTreeSet};

use geppio_plugin_api::protocol::{Event, UiEvent, UiHappened};
use geppio_plugin_api::view::{NodeKey, Target};
use geppio_plugin_api::{ApiLevel, Capability, SurfaceName, Texts, Tree, limits};
use geppio_plugin_host::broker::{Act, Edition, Give, InterfaceChange, Placement, Saved};
use geppio_plugin_host::grants_file::{FileProblem, Reported};
use geppio_plugin_host::testing;
use geppio_plugin_host::{HostError, Lifetime, StoreError, StoreProblem};

use super::super::cycle::Cycle;
use super::cycle::{Alone, opened};
use super::*;

pub(super) const AGENTS: &str = "acme.agents";

/// A plugin with a panel, its installation id made of the byte 3.
pub(super) fn agents() -> Installed {
    let text = format!(
        r#"{{"kind": "geppio-plugin", "version": 1, "api": "1.1", "id": "{AGENTS}",
            "name": {{"en": "Sample"}}, "pluginVersion": "1.0.0", "entry": "main.js",
            "activation": "onDemand", "texts": {{"en": "texts/en.json"}},
            "capabilities": [{{"name": "ui.panel", "purpose": {{"en": "Lists the agents."}}}}],
            "exposes": [], "consumes": [],
            "contributes": {{"panels": [{{"name": "agents", "title": "agents.title",
                "icon": "list", "place": "activity"}}]}}}}"#
    );
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse(AGENTS).unwrap(),
    };
    Installed {
        installation: Installation::new(plugin, id(3)),
        manifest: manifest::parse(text.as_bytes()).unwrap(),
        code: Arc::default(),
        enabled: true,
    }
}

pub(super) fn texts() -> Arc<Texts> {
    let en = r#"{"kind": "geppio-plugin-texts", "version": 1,
        "texts": {"agents.title": "Agents", "agents.send": "Send"}}"#;
    Arc::new(Texts::parse(en.as_bytes(), None).unwrap())
}

pub(super) fn panel() -> SurfaceName {
    SurfaceName::parse("agents").unwrap()
}

/// `note`, and the button `send`.
pub(super) fn board(note: &str) -> Tree {
    let file = format!(
        r#"{{"kind": "geppio-plugin-view", "version": 1, "view": {{"kind": "column", "children": [
            {{"kind": "text", "text": {{"data": "{note}"}}}},
            {{"kind": "button", "key": "send", "label": {{"text": "agents.send"}}}}]}}}}"#
    );
    Tree::parse_file(file.as_bytes(), ApiLevel::CURRENT).unwrap()
}

/// Does `each` with the number of every click it hears.
fn clicked(each: impl Fn(u64, &mut Guest<'_>) + 'static) -> Script {
    let mut clicks = 0;
    testing::starting(move |frame, guest| {
        if let ToGuest::Event(Event::Ui(event)) = frame
            && matches!(event.what, UiHappened::Activate { .. })
        {
            clicks += 1;
            each(clicks, guest);
        }
    })
}

/// Draws the number of each click.
fn counting() -> Script {
    clicked(|clicks, guest| {
        guest.request(MethodCall::UiRender {
            surface: panel(),
            tree: Box::new(board(&clicks.to_string())),
        });
    })
}

/// The person clicked the button of the view file `ago_ms` ago, their act `number`.
pub(super) fn click(edition: Edition, number: u64, ago_ms: u64) -> Message {
    let what = UiHappened::Activate {
        target: Some(Target::node(NodeKey::parse("send").unwrap())),
    };
    let act = Act {
        number,
        ago_ms,
        seen: what.seen_in(&board("")),
        run: None,
        edition,
    };
    let event = UiEvent {
        surface: panel(),
        what,
        dropped: 0,
    };
    Message::Happened(id(3), Box::new(Did { event, act }))
}

/// The edition of the plugin that `report` tells of.
pub(super) fn edition(report: &Report) -> Edition {
    let told = report.interface.iter().find_map(|change| match change {
        InterfaceChange::Cleared { edition, .. } => *edition,
        _ => None,
    });
    told.unwrap()
}

/// The trees `report` hands over.
pub(super) fn trees(report: &Report) -> Vec<Tree> {
    let changes = report.interface.iter();
    let trees = changes.filter_map(|change| match change {
        InterfaceChange::Tree { tree, .. } => Some(Tree::clone(tree)),
        _ => None,
    });
    trees.collect()
}

/// What the person gives a plugin that may have its panel.
pub(super) fn grant() -> Give {
    Give::Capability {
        capability: Capability::Panel,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    }
}

/// The person lets the plugin have its panel.
fn allowed(cycle: &mut Cycle<MemoryRuntime, MemoryDisk>) -> Saved {
    cycle.host().control().give(id(3), grant()).unwrap()
}

/// The plugin with its panel in view, doing as `script` says, and its edition; all it told so far
/// is taken.
fn in_view(script: fn() -> Script) -> (Alone, Edition) {
    in_view_after(&Arc::default(), script)
}

/// As [`in_view`], after the hosts that took their numbers from `numbers`.
fn in_view_after(numbers: &Arc<Numbers>, script: fn() -> Script) -> (Alone, Edition) {
    let set_up = |runtime: &MemoryRuntime| runtime.script(AGENTS, script);
    let mut alone = Alone::after(numbers, vec![agents()], set_up);
    allowed(&mut alone.cycle);
    alone.turn();
    let edition = edition(&alone.take());
    alone.send(Message::Texts(id(3), edition, texts()));
    alone.send(Message::Place(id(3), panel(), Placement::Shown));
    alone.turn();
    let answers = alone.take().answers.into_iter();
    let answers: Vec<_> = answers.map(|(_, answer)| answer).collect();
    assert_eq!(answers, [Answer::Done, Answer::Done]);
    (alone, edition)
}

#[test]
fn what_changed_is_handed_over_once_the_last_was_taken() {
    let (mut alone, edition) = in_view(counting);
    for number in 1..=3 {
        alone.send(click(edition, number, 0));
        alone.turn();
    }
    let (report, again) = alone.taken();
    assert!(report.answers.is_empty(), "nobody asked anything");
    assert_eq!(trees(&report), [board("1")], "one, however many it drew");
    assert!(again, "there is more");
    alone.turn();
    let (report, again) = alone.taken();
    assert_eq!(trees(&report), [board("3")], "the latest");
    assert!(!again);
    // Nothing changed since: nothing is told, and nobody is woken for it.
    alone.turn();
    let (report, again) = alone.taken();
    assert!(report.is_empty() && !again);
}

/// What the thread left with the host while nobody took the last of it comes by itself once
/// somebody does.
#[test]
fn a_late_taker_is_handed_the_rest() {
    let folder = Folder::new("panel");
    let mut cycle = opened(folder.with(vec![agents()]));
    assert_eq!(allowed(&mut cycle), Saved::Queued);
    drop(cycle);
    folder.settle();

    let plugins = Plugins::default();
    started(&plugins, folder.with(vec![agents()]), |runtime| {
        runtime.script(AGENTS, counting);
    });
    let edition = edition(&until(&plugins, |report| !report.interface.is_empty()));
    let place = Message::Place(id(3), panel(), Placement::Shown);
    let early = asked(&plugins, place.clone());
    assert_eq!(early, Answer::Refused(HostError::NoTexts));
    let given = asked(&plugins, Message::Texts(id(3), edition, texts()));
    assert_eq!(given, Answer::Done);
    assert_eq!(asked(&plugins, place), Answer::Done);

    // What the thread leaves behind wakes nobody: the test looks after each of its cycles.
    let rests = plugins.rests();
    let left = |look: fn(&Report, bool) -> bool| {
        while !plugins.inner.out.peek(look) {
            next_rest(&rests);
        }
    };
    plugins.send(click(edition, 1, 0)).unwrap();
    left(|report, _| !report.interface.is_empty());
    plugins.send(click(edition, 2, 0)).unwrap();
    left(|_, behind| behind);
    assert_eq!(trees(&plugins.take()), [board("1")]);
    let rest = until(&plugins, |report| !report.interface.is_empty());
    assert_eq!(trees(&rest), [board("2")]);
    assert!(plugins.end(PATIENCE));
}

/// The thread left some of it behind and sleeps: whoever takes the last of it wakes the thread.
#[test]
fn taking_the_last_wakes_the_thread_for_the_rest() {
    let plugins = Plugins::default();
    let ((tell, left), (say, woken)) = (channel(), channel());
    let work = move |seat: &Seat, _| {
        let cleared = InterfaceChange::Cleared {
            installation: id(3),
            edition: None,
        };
        seat.out.put(Report {
            interface: vec![cleared],
            ..Report::default()
        });
        assert!(!seat.out.takes_interface(), "the last is still there");
        tell.send(()).unwrap();
        let letter = seat.inbox.recv_timeout(PATIENCE);
        say.send(matches!(letter, Ok(Letter::Wake))).unwrap();
        Over::Ended
    };
    plugins.spawn(Builder::new(), true, work).unwrap();
    left.recv_timeout(PATIENCE).unwrap();
    assert_eq!(plugins.take().interface.len(), 1);
    // Longer than the thread itself waits, which then says that nothing came.
    assert_eq!(woken.recv_timeout(2 * PATIENCE), Ok(true));
    assert!(plugins.end(PATIENCE));
}

/// An act lets a plugin ask for the person's attention for two seconds from the act itself: the
/// time its message waited is part of them.
#[test]
fn what_the_person_did_is_as_old_as_its_message_makes_it() {
    let shows = || {
        clicked(|_, guest| {
            guest.request(MethodCall::UiShow { surface: panel() });
        })
    };
    let ago = limits::UI_ACT_MS - 500;
    let waited = Duration::from_millis(600);
    let now = Instant::now();
    // The first is read before the moment it was sent at, so it waited no time at all.
    for (sent, asks) in [(now + PATIENCE, true), (now - waited, false)] {
        let (mut alone, edition) = in_view(shows);
        alone.send_at(sent, click(edition, 1, ago));
        alone.turn();
        let report = alone.take();
        let show = InterfaceChange::Show {
            installation: id(3),
            surface: panel(),
            act: 1,
            left_ms: 500,
        };
        assert_eq!(report.interface.contains(&show), asks);
    }
}

/// What the person did in the plugin before they stopped it is not done after, though Stop goes
/// before the other messages: it would start the plugin again. Nor does what they did in the one an
/// earlier host had.
#[test]
fn an_act_from_before_starts_nothing_after() {
    let numbers = Arc::default();
    let (mut alone, edition) = in_view_after(&numbers, counting);
    alone.send(Message::Show(id(1)));
    alone.send(click(edition, 1, 0));
    alone.send(Message::Stop(id(3)));
    alone.turn();
    let order: Vec<_> = alone.take().answers.iter().map(|(no, _)| no.0).collect();
    assert_eq!(order, [5, 3], "before the other's");
    assert_eq!(alone.cycle.host().broker().instance_of(id(3)), None);
    // One made since starts it: what stopped it was the person, and so is this.
    alone.send(click(edition, 2, 0));
    alone.turn();
    let _ = alone.take();
    assert!(alone.shown(3).running);

    let (mut next, now) = in_view_after(&numbers, counting);
    next.send(click(edition, 1, 0));
    next.send(click(now, 2, 0));
    next.turn();
    assert_eq!(trees(&next.take()), [board("1")], "only the one of now");
}

/// What the plugin asks for then waits for the interface too, which may be busy.
#[test]
fn what_asks_for_attention_is_not_followed_late() {
    let out = Out::default();
    let show = |left_ms| InterfaceChange::Show {
        installation: id(3),
        surface: panel(),
        act: 1,
        left_ms,
    };
    let cleared = InterfaceChange::Cleared {
        installation: id(3),
        edition: None,
    };
    out.put(Report {
        interface: vec![show(1_000), cleared.clone(), show(limits::UI_ACT_MS)],
        ..Report::default()
    });
    let later = Instant::now() + Duration::from_secs(1);
    let (report, _) = out.take(later);
    let [first, InterfaceChange::Show { left_ms, .. }] = &*report.interface else {
        panic!("{:?}", report.interface);
    };
    assert_eq!(*first, cleared, "it says how things are, however late");
    let left = limits::UI_ACT_MS - 1_000;
    assert!((1..=left).contains(left_ms), "{left_ms} ms");
}

/// Where nothing shows a plugin, what one drew stays with the host and nobody is woken because one
/// moved or stands otherwise: that is there when something else is told.
#[test]
fn where_nothing_shows_a_plugin_only_what_is_to_be_acted_on_wakes() {
    let out = Out::default();
    out.restart(false);
    let signal = out.changed();
    let stands = || Report {
        standing: BTreeMap::from([(id(1), None)]),
        ..Report::default()
    };
    let moved = || Report {
        changed: BTreeSet::from([id(1)]),
        waited: Duration::from_millis(1),
        ..stands()
    };
    out.put(moved());
    assert!(!signal.hold(Duration::ZERO), "woken because one moved");
    assert!(!out.takes_interface() && !out.take(Instant::now()).1);
    let failed = HostError::Unknown;
    let news = [
        Report {
            answers: vec![(RequestNo(1), Answer::Done)],
            ..moved()
        },
        Report {
            started: Some(Saved::Unchanged),
            ..moved()
        },
        Report {
            refused: vec![(id(1), failed.clone())],
            ..moved()
        },
        Report {
            grant_problems: vec![Reported {
                problem: FileProblem::NotSaved(failed),
                times: 1,
            }],
            ..moved()
        },
        Report {
            data_problems: vec![StoreProblem {
                installation: id(1),
                error: StoreError::Write,
            }],
            ..moved()
        },
    ];
    for one in news {
        out.put(moved());
        out.put(one.clone());
        assert!(signal.hold(Duration::ZERO), "{one:?}");
        assert_eq!(out.take(Instant::now()).0, one, "and what waited with it");
    }
    out.end(Over::Ended, || {});
    assert!(signal.hold(Duration::ZERO), "the end");
    // The next start may be shown: then how one stands wakes, and still not that one moved.
    out.restart(true);
    out.put(Report {
        changed: BTreeSet::from([id(1)]),
        ..Report::default()
    });
    assert!(!signal.hold(Duration::ZERO), "woken because one moved");
    out.put(stands());
    assert!(signal.hold(Duration::ZERO) && out.takes_interface());
}

#[test]
fn what_was_shown_ends_with_the_host() {
    let out = Out::default();
    let told = |edition| Report {
        interface: vec![InterfaceChange::Cleared {
            installation: id(3),
            edition,
        }],
        ..Report::default()
    };
    out.put(told(None));
    assert!(!out.takes_interface(), "the last is still here");
    out.end(Over::Ended, || {});
    let (report, again) = out.take(Instant::now());
    assert_eq!(report.over, Some(Over::Ended));
    assert!(report.interface.is_empty() && !again);
    assert!(out.takes_interface(), "and the next host's may come");
}
