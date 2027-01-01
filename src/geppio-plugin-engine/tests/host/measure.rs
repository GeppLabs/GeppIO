//! What a plugin's trees cost the host, printed on demand (`docs/development/testing.md`,
//! "Measurements on demand"): the private bytes one takes while it is held, the time to read it
//! from its file, and what a file of nothing but nested members takes for a moment before it is
//! refused. The host is to hold the latest tree of each surface. And what a plugin's requests and
//! calls cost, with the engine and the broker.

use std::sync::atomic::{AtomicBool, Ordering};

use geppio_plugin_api::protocol::{MethodCall, Received, SourceValue, ToHost, UiValues};
use geppio_plugin_api::view::LongText;
use geppio_plugin_api::{ApiError, ApiLevel, Channel, FieldName, Tree, limits};
use geppio_plugin_host::activity::Verdict;
use geppio_plugin_host::broker::Placement;
use geppio_plugin_host::runtime::{MAX_TURN_FRAMES, TURN_BYTES};

use super::measure_drawing::{Drawing, PANEL, click, view};
use super::pace::{consumed, exposed};
use super::*;

/// Trees held at once: one takes its share of the private bytes they add.
const HELD: usize = 32;

/// The node of these `members` with these children.
pub(super) fn node(members: &str, children: &[String]) -> String {
    let children = children.join(",");
    format!(r#"{{{members},"children":[{children}]}}"#)
}

/// The view file of the node of these `members` with these children.
fn file(members: &str, children: &[String]) -> String {
    let view = node(members, children);
    format!(r#"{{"kind":"geppio-plugin-view","version":1,"view":{view}}}"#)
}

/// As many texts as `bytes` hold, each with every argument, a string of its own: close to the most
/// memory that a tree of this length asks for.
pub(super) fn with_arguments(bytes: usize) -> Vec<String> {
    let text = r#"{"kind":"text","text":{"text":"a","args":["0","1","2","3","4","5","6","7"]}}"#;
    vec![text.to_owned(); bytes / (text.len() + 1)]
}

/// The members of a long list, and its 200 rows of five nodes each.
pub(super) fn long_list() -> (&'static str, Vec<String>) {
    let row = |index: usize| {
        let parts = [
            r#"{"kind":"text","text":{"data":"Fix the build"}}"#,
            r#"{"kind":"badge","text":{"text":"state.working"},"color":"accent"}"#,
            r#"{"kind":"button","key":"open","label":{"text":"open"},"icon":"chevron-right"}"#,
        ];
        let parts = parts.join(",");
        format!(
            r#"{{"kind":"listItem","key":"c{index}","name":{{"data":"Fix the build"}},"children":[{{"kind":"row","children":[{parts}]}}]}}"#
        )
    };
    let list = r#""kind":"list","key":"chats","label":{"text":"chats"}"#;
    (list, (0..200).map(row).collect())
}

/// Trees at the limits, and one as large as a long list of a plugin's.
fn files() -> [(&'static str, String); 3] {
    let column = r#""kind":"column""#;
    let divider = String::from(r#"{"kind":"divider"}"#);
    let crowd = vec![divider; limits::TREE_NODES - 1];
    // The members of the file and of its column fit in the hundred bytes left.
    let texts = with_arguments(limits::VIEW_BYTES - 100);
    let (list, rows) = long_list();
    [
        ("the most nodes", file(column, &crowd)),
        ("texts with every argument", file(column, &texts)),
        ("a list of 200 rows", file(list, &rows)),
    ]
}

/// A file of as many maps as fit, each inside another: they become values before the first node
/// is looked at.
fn nested_maps() -> String {
    const LEVELS: usize = 60;
    let child = format!("{}{{}}{}", r#"{"":"#.repeat(LEVELS), "}".repeat(LEVELS));
    let count = (limits::VIEW_BYTES - 200) / (child.len() + 1);
    let children = vec![child; count];
    file(r#""kind":"column""#, &children)
}

pub(super) fn private_bytes() -> u64 {
    geppio_platform::process_memory().map_or(0, |memory| memory.private_bytes)
}

/// The most private bytes while `work` runs, above those of before.
fn peak(work: impl FnOnce()) -> u64 {
    let before = private_bytes();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut most = 0;
            while !done.load(Ordering::Acquire) {
                most = private_bytes().max(most);
            }
            most
        });
        work();
        done.store(true, Ordering::Release);
        watch.join().expect("it ends").saturating_sub(before)
    })
}

/// How long each round of a lab that `make` makes takes, two seconds after the one before: a timer
/// of one of its plugins fires, and `runs` turns do all there is to do. Ten rounds of each of five
/// labs: a plugin that does nothing but answer its own timer is suspended after 30 s.
fn rounds(make: impl Fn() -> Lab, runs: u64) -> Vec<Duration> {
    let ten = |_| -> Vec<Duration> {
        let mut lab = make();
        lab.start_up();
        let round = |_| {
            lab.clock.pass(2_000, 0);
            lab.host.tick();
            let before = lab.seen.runs.get();
            let begun = Instant::now();
            lab.drain();
            let took = begun.elapsed();
            assert_eq!(lab.seen.runs.get() - before, runs, "all of it done");
            took
        };
        (0..10).map(round).collect()
    };
    (0..5).flat_map(ten).collect()
}

/// Prints how long the rounds of `what` took.
fn print(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    println!(
        "measured: {what}: {:?}, at least {:?}, at most {:?}",
        times[times.len() / 2],
        times[0],
        times[times.len() - 1]
    );
}

/// What a call costs whose answer is a small one, as nearly all are: a hundred one after another,
/// each two turns.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_a_plugins_small_answers() {
    const CALLS: u64 = 100;
    const TASKS: &str = r#"
        geppio.endpoints.handle({ kind: "service", name: "tasks.get", version: 1 },
          ({ id }) => ({ id, title: "Fix the build", done: false }));"#;
    let make = || {
        let mut lab = Lab::new();
        let shares = exposed("service", "tasks.get");
        let tasks = lab.install_sharing("acme.tasks", &shares, "", TASKS);
        let reads = consumed("acme.tasks", "service", "tasks.get");
        let code = format!(
            r#"const provider = {{ publisher: "local", id: "acme.tasks" }};
            const target = {{ provider, kind: "service", name: "tasks.get", version: 1 }};
            geppio.timer.on("read", async () => {{
              for (let id = 0; id < {CALLS}; id++) await geppio.endpoints.call(target, {{ id }});
            }});
            await geppio.timer.set("read", {{ afterMs: 2000, everyMs: 2000 }});"#
        );
        let reader = lab.install_sharing("acme.reader", "", &reads, &code);
        lab.give_edge(reader, tasks, EndpointKind::Service, "tasks.get");
        lab
    };
    let times = on_host_thread(move || rounds(make, 1 + 2 * CALLS));
    print(&format!("{CALLS} calls with a small answer"), times);
}

/// What a request costs while its plugin owes none: a hundred reads at a time, one after another or
/// all at once, and two seconds between, which make up for them.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_a_plugins_reads() {
    const READS: u64 = 100;
    for (how, code) in [
        ("one after another", r#"await geppio.storage.get("k");"#),
        ("at once", r#"geppio.storage.get("k");"#),
    ] {
        let make = move || {
            let mut lab = Lab::new();
            lab.install_code(
                "acme.reader",
                &format!(
                    r#"geppio.timer.on("read", async () => {{
                      for (let i = 0; i < {READS}; i++) {{ {code} }}
                    }});
                    await geppio.timer.set("read", {{ afterMs: 2000, everyMs: 2000 }});"#
                ),
            );
            lab
        };
        let times = on_host_thread(move || rounds(make, 1 + READS));
        print(&format!("{READS} reads {how}"), times);
    }
}

/// Writes one request more for the next turn: of which round, and which of that turn.
type Asks<'a> = &'a dyn Fn(&mut Drawing, usize, usize);

/// The request that sets `key` to a text of so many `letters`.
#[expect(clippy::panic, reason = "a test helper fails the test it runs")]
fn set(key: usize, letters: usize) -> MethodCall {
    let params = format!(r#"{{"key":"k{key}","value":"{}"}}"#, "x".repeat(letters));
    let frame = format!(r#"{{"type":"request","id":1,"method":"storage.set","params":{params}}}"#);
    let read = Channel::new(ApiLevel::CURRENT).receive(frame.as_bytes());
    let Ok(Received::Frame(frame)) = read else {
        panic!("a request");
    };
    let ToHost::Request { call, .. } = frame.into_frame() else {
        panic!("a request");
    };
    call
}

/// The units of the text that grows in the measurement, each of three bytes, and of its parts.
const LONG: usize = 240_000;
const PART: usize = 80_000;

/// The source and the field of that text.
fn long_text() -> (Name, FieldName) {
    let field = FieldName::parse("text").expect("a field");
    (Name::parse("answer").expect("a source"), field)
}

/// The request that puts `text` at the end of it.
fn append(at: usize, text: &str) -> MethodCall {
    let (source, field) = long_text();
    let text = LongText::new(text).expect("it is short");
    MethodCall::UiAppend {
        source,
        field,
        at,
        text,
    }
}

/// The text has [`LONG`] units again, before the turn that is measured. The plugin makes up for the
/// last one first: until then it is handed nothing, and would send these with the next.
fn fill(drawing: &mut Drawing) {
    drawing.skip(60_000);
    drawing.changes();
    let (source, field) = long_text();
    let values = UiValues::from([(field, SourceValue::text(""))]);
    drawing.asks(0, MethodCall::UiValues { source, values });
    for at in (0..LONG).step_by(PART) {
        drawing.asks(0, append(at, &"\u{4e00}".repeat(PART)));
    }
    drawing.does(0, PANEL, click());
    drawing.changes();
    drawing.skip(60_000);
}

/// What one turn costs the host that holds as many requests as a turn may: only code that writes the
/// prelude's frames itself sends so many. The time of the pump that runs it: the host reads each
/// request, does it and queues its answer. The plugin is scripted, so no code of its own is in it.
#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_a_plugins_largest_turns() {
    const ROUNDS: usize = 5;
    // What a turn may hold in all, and what the trees of one may, for each request.
    let letters = TURN_BYTES / MAX_TURN_FRAMES - 200;
    let bytes = limits::UI_TREES_BYTES / MAX_TURN_FRAMES;
    let label = r#"{"kind":"text","text":{"data":"a line of a few words"}}"#.to_owned();
    let allowed = |drawing: &Drawing| -> u64 {
        let grants = drawing.host.broker().grants();
        let log = grants.activity(InstallationId::from_bytes([1; 16]));
        let decisions = log.into_iter().flat_map(|log| log.decisions());
        let allowed = decisions.filter(|entry| entry.verdict == Verdict::Allowed);
        allowed.map(|entry| entry.count).sum()
    };
    let kinds: [(&str, Asks<'_>); 4] = [
        ("storage.set of 900 letters", &|drawing, _, n| {
            drawing.asks(0, set(n, 900));
        }),
        ("storage.set of 24 KB", &|drawing, _, n| {
            drawing.asks(0, set(n % 32, letters));
        }),
        ("ui.render of 1 KB", &|drawing, round, n| {
            let nodes = vec![label.clone(); 12];
            let taken = drawing.renders(0, PANEL, &view(round * MAX_TURN_FRAMES + n, nodes));
            assert!((900..=bytes).contains(&taken), "{taken} of {bytes}");
        }),
        ("ui.append of a letter to 720 KB", &|drawing, _, n| {
            if n == 0 {
                fill(drawing);
            }
            drawing.asks(0, append(LONG + n, "x"));
        }),
    ];
    for (what, ask) in kinds {
        let mut drawing = Drawing::of(1);
        drawing.renders(0, PANEL, &view(0, Vec::new()));
        drawing.place(0, PANEL, Placement::Shown);
        assert_eq!(drawing.changes().len(), 1, "its first tree");
        let mut times = Vec::with_capacity(ROUNDS);
        let mut done = 0;
        for round in 0..ROUNDS {
            for n in 0..MAX_TURN_FRAMES {
                ask(&mut drawing, round, n);
            }
            // It makes up for the last turn, and takes the answers that waited.
            drawing.skip(60_000);
            drawing.changes();
            drawing.skip(60_000);
            drawing.does(0, PANEL, click());
            let before = allowed(&drawing);
            let begun = Instant::now();
            // No turn begins after the first, which takes longer than this.
            drawing.host.pump(1);
            times.push(begun.elapsed());
            done = allowed(&drawing) - before;
            assert!(done > 0, "{what}: the turn came");
        }
        println!("a turn of {MAX_TURN_FRAMES} {what}: {done} done");
        print(&format!("a turn of {MAX_TURN_FRAMES} {what}"), times);
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_largest_trees() {
    on_host_thread(|| {
        // Every shape stays until the last was measured: what one gave back, the next would take.
        let mut kept = Vec::new();
        for (name, file) in files() {
            let read = || Tree::parse_file(file.as_bytes(), ApiLevel::CURRENT).expect("it reads");
            let nodes = read().nodes().count();
            let mut times = Vec::with_capacity(HELD);
            let before = private_bytes();
            let held: Vec<Tree> = (0..HELD)
                .map(|_| {
                    let start = Instant::now();
                    let tree = read();
                    times.push(start.elapsed());
                    tree
                })
                .collect();
            let each = private_bytes().saturating_sub(before) / held.len() as u64;
            assert!(each > 0, "the private bytes are read");
            times.sort_unstable();
            println!(
                "{name}: {} bytes of JSON, {nodes} nodes; {each} private bytes a tree; read in \
                 {:?}, at most {:?}",
                file.len(),
                times[HELD / 2],
                times[HELD - 1]
            );
            kept.push(held);
        }
        let file = nested_maps();
        let read = || Tree::parse_file(file.as_bytes(), ApiLevel::CURRENT);
        let Err(ApiError::View { path, .. }) = read() else {
            panic!("a map without a kind is no node");
        };
        assert_eq!(
            path.as_str(),
            "/view/children/0/kind",
            "all of it was read before"
        );
        let most = peak(|| {
            for _ in 0..HELD {
                drop(read());
            }
        });
        assert!(most > 0, "the private bytes are read");
        println!(
            "nested maps, refused: {} bytes of JSON; at most {most} private bytes while it is read",
            file.len()
        );
    });
}
