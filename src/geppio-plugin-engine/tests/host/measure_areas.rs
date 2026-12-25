//! What a plugin that draws costs the host, printed on demand (`docs/development/testing.md`,
//! "Measurements on demand"): the broker and scripted plugins on the machine's clocks, without a
//! window. The plugins are scripted and not JavaScript, since the engine's prelude knows no event
//! of the interface yet, so none of these numbers holds what a plugin's own code computes, nor
//! the copies of a frame that the engine makes, nor the way to the interface's thread.
//!
//! - `measure_reading_a_tree`: the time to read a frame that holds a tree, then to read the tree
//!   and check its texts, and the time to drop it.
//! - `measure_sixty_renders`: sixty clicks, each answered with a tree that the interface takes, as
//!   a part of one second of one core, beside the part that a plugin may use.
//! - `measure_a_delivery_of_many_trees`: the time of a delivery in which a plugin draws the largest
//!   trees over one another: five of them, and as many as it may send.
//! - `measure_the_trees_of_twelve_areas`: the private bytes of a plugin's run and of the latest
//!   trees of its twelve areas, and what closing the areas and stopping it give back.
//! - `measure_a_click_that_shows_a_panel`: the time from a click on the status item to the request
//!   to show the panel, then to its tree and the focus there, for a plugin that slept and for one
//!   that runs, a hundred times each.
//! - `measure_typing_a_long_text`: the time of each key in the last field of the largest tree,
//!   which the plugin answers with a value.
//! - `measure_all_the_values_of_a_plugin`: the time to set all that a plugin may set, and to take
//!   it.
//! - `measure_many_plugins_at_rest`: the time of a tick and of asking what changed while nothing
//!   does, for 1, 16 and 64 plugins with twelve areas in view and all their values, and of one
//!   click then.

use geppio_plugin_api::budget::DEFAULTS;
use geppio_plugin_api::protocol::{MethodCall, Opened, UiHappened, UiValue, UiValues};
use geppio_plugin_api::view::Data;
use geppio_plugin_api::{ApiLevel, Channel, FieldName, Texts, Tree, limits};
use geppio_plugin_host::broker::{InterfaceChange, Placement};

use super::measure::private_bytes;
use super::measure_drawing::*;
use super::*;

/// The fields that one request sets.
const AT_ONCE: usize = *limits::UI_VALUES.end();

/// Reads the frame `text`, the next request of `channel`, then its tree, and checks the texts of
/// it: the tree, and how long the frame took and the tree.
fn read(channel: &mut Channel, text: &str, texts: &Texts) -> Option<(Tree, [Duration; 2])> {
    let begun = Instant::now();
    let opened = channel.open(text.as_bytes());
    let frame = begun.elapsed();
    let Ok(Opened::Render(render)) = opened else {
        return None;
    };
    let tree = render.tree().ok()?;
    let known = tree.unknown_text(texts).is_none();
    let whole = begun.elapsed();
    known.then_some((tree, [frame, whole - frame]))
}

/// `ui.values` of the fields `names`, each with the text `of` it.
fn values(names: impl Iterator<Item = usize>, of: impl Fn(usize) -> String) -> MethodCall {
    let field = |n: usize| {
        let name = FieldName::parse(&format!("f{n}")).expect("a field");
        let text = Data::new(&of(n)).expect("a text");
        (name, Some(UiValue::Text(text)))
    };
    MethodCall::UiValues {
        source: Name::parse_endpoint("measure").expect("a source"),
        values: names.map(field).collect::<UiValues>(),
    }
}

/// `plugin` sets, at the next event of its surfaces, as many fields as it may have, each to a
/// thousand bytes that no other `round` has: close to all the bytes it may have.
fn sets_all(drawing: &mut Drawing, plugin: usize, round: usize) {
    for first in (0..limits::UI_VALUES_HELD).step_by(AT_ONCE) {
        let text = |n: usize| format!("{:x<1000}", format!("{round} {n} "));
        drawing.asks(plugin, values(first..first + AT_ONCE, text));
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_reading_a_tree() {
    const ROUNDS: u32 = 200;
    let known = texts();
    for (name, nodes) in SIZES {
        let mut channel = Channel::new(ApiLevel::CURRENT);
        let mut length = 0;
        let mut times = [const { Vec::new() }; 3];
        for id in 1..=ROUNDS {
            let frame = render(id.into(), PANEL, &view(id as usize, nodes()));
            length = frame.len();
            let (held, [opened, whole]) = read(&mut channel, &frame, &known).expect(name);
            let begun = Instant::now();
            drop(held);
            let dropped = begun.elapsed();
            for (times, took) in times.iter_mut().zip([opened, whole, dropped]) {
                times.push(took);
            }
        }
        let [frame, tree, dropped] = times.map(middle_and_most);
        println!(
            "{name}: a frame of {length} bytes in {:?}, at most {:?}; its tree in {:?}, at most \
             {:?}; dropped in {:?}, at most {:?}",
            frame.0, frame.1, tree.0, tree.1, dropped.0, dropped.1
        );
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_sixty_renders() {
    const RENDERS: usize = 60;
    let share = DEFAULTS.share_ms() as f64 / 60_000.0;
    for (name, nodes) in SIZES {
        let mut drawing = Drawing::of(1);
        drawing.renders(0, PANEL, &view(0, nodes()));
        drawing.place(0, PANEL, Placement::Shown);
        assert_eq!(drawing.changes().len(), 1, "{name}: its first tree");
        let mut took = Duration::ZERO;
        for round in 1..=RENDERS {
            drawing.renders(0, PANEL, &view(round, nodes()));
            let begun = Instant::now();
            drawing.does(0, PANEL, click());
            let changes = drawing.changes();
            took += begun.elapsed();
            assert!(matches!(*changes, [InterfaceChange::Tree { .. }]), "{name}");
        }
        println!(
            "{name}: {RENDERS} clicks, each answered with a tree, in {took:?}: {:.1} % of one core \
             at {RENDERS} a second, of the {:.0} % a plugin may use over a minute",
            took.as_secs_f64() * 100.0,
            share * 100.0
        );
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_a_delivery_of_many_trees() {
    const ROUNDS: usize = 10;
    // A delivery may send no more bytes than the last.
    const COUNTS: [usize; 2] = [5, 96];
    for (name, nodes) in [MOST_NODES, MOST_MEMORY] {
        for count in COUNTS {
            let mut drawing = Drawing::of(1);
            drawing.renders(0, PANEL, &view(0, nodes()));
            drawing.place(0, PANEL, Placement::Shown);
            assert_eq!(drawing.changes().len(), 1, "{name}: its first tree");
            let (mut times, mut bytes) = (Vec::new(), 0);
            for round in 0..ROUNDS {
                bytes = 0;
                for n in 1..=count {
                    let view = view(round * count + n, nodes());
                    bytes += drawing.renders(0, PANEL, &view);
                }
                let begun = Instant::now();
                drawing.does(0, PANEL, click());
                let changes = drawing.changes();
                times.push(begun.elapsed());
                assert!(matches!(*changes, [InterfaceChange::Tree { .. }]), "{name}");
                // What it used of its minute is over.
                drawing.skip(60_000);
            }
            let (middle, most) = middle_and_most(times);
            println!(
                "{name}: a delivery that draws {count} of them over one another, {bytes} bytes, \
                 and their answers in {middle:?}, at most {most:?}"
            );
        }
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_the_trees_of_twelve_areas() {
    const PLUGINS: u8 = 8;
    let areas = areas();
    let share = |bytes: u64| bytes / u64::from(PLUGINS);
    // Every shape stays until the last was measured: what one gave back, the next would take.
    let mut kept = Vec::new();
    for (name, nodes) in OF_TWELVE {
        let mut drawing = Drawing::of(PLUGINS);
        let views: Vec<String> = (0..areas.len()).map(|n| view(n, nodes())).collect();
        let all: usize = views.iter().map(String::len).sum();
        let before = private_bytes();
        for plugin in 0..PLUGINS.into() {
            for (area, view) in areas.iter().zip(&views) {
                drawing.renders(plugin, area, view);
                drawing.place(plugin, area, Placement::Shown);
            }
            let changes = drawing.changes();
            assert_eq!(changes.len(), areas.len(), "{name}: a tree in each");
        }
        let held = share(private_bytes().saturating_sub(before));
        assert!(held > 0, "the private bytes are read");
        println!(
            "{name}: a plugin's run and the latest trees of its {} areas, {all} of the {} bytes \
             they may have, take {held} private bytes",
            areas.len(),
            limits::UI_TREES_BYTES,
        );
        kept.push((name, drawing));
    }
    for (name, drawing) in &mut kept {
        let before = private_bytes();
        for plugin in 0..PLUGINS.into() {
            for area in &areas {
                drawing.place(plugin, area, Placement::Closed);
            }
        }
        drawing.pump();
        let closed = share(before.saturating_sub(private_bytes()));
        drawing.stop();
        let stopped = share(before.saturating_sub(private_bytes()));
        println!(
            "{name}: closing its areas gives back {closed} private bytes a plugin, and stopping \
             it then {stopped} in all"
        );
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_a_click_that_shows_a_panel() {
    const ROUNDS: usize = 100;
    const RUNS: [&str; 2] = ["a plugin that slept", "a plugin that runs"];
    let (_, nodes) = SMALL;
    let view = view(0, nodes());
    let mut times = [const { [const { Vec::new() }; 2] }; RUNS.len()];
    for _ in 0..ROUNDS {
        let mut drawing = Drawing::of(1);
        for (run, [shown, whole]) in RUNS.iter().zip(&mut times) {
            let surface = surface(PANEL);
            drawing.asks(
                0,
                MethodCall::UiShow {
                    surface: surface.clone(),
                },
            );
            drawing.renders(0, PANEL, &view);
            let target = target("more");
            drawing.asks(0, MethodCall::UiFocus { surface, target });
            let begun = Instant::now();
            drawing.does(0, "status", UiHappened::Activate { target: None });
            let asked = drawing.changes();
            shown.push(begun.elapsed());
            assert!(matches!(*asked, [InterfaceChange::Show { .. }]), "{run}");
            drawing.place(0, PANEL, Placement::Shown);
            let drawn = drawing.changes();
            whole.push(begun.elapsed());
            let focused = matches!(
                *drawn,
                [InterfaceChange::Tree { .. }, InterfaceChange::Focus { .. }]
            );
            assert!(focused, "{run}");
            drawing.place(0, PANEL, Placement::Closed);
            assert!(drawing.changes().is_empty(), "{run}: nothing is left");
        }
    }
    for (run, times) in RUNS.iter().zip(times) {
        let [shown, whole] = times.map(middle_and_most);
        println!(
            "{run}: the panel is asked for after {:?}, at most {:?}; drawn and focused after \
             {:?}, at most {:?}",
            shown.0, shown.1, whole.0, whole.1
        );
    }
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_typing_a_long_text() {
    let (name, nodes) = MOST_NODES;
    let mut drawing = Drawing::of(1);
    drawing.renders(0, PANEL, &view(0, nodes()));
    drawing.place(0, PANEL, Placement::Shown);
    assert_eq!(drawing.changes().len(), 1, "its tree");
    let mut times = Vec::with_capacity(limits::TEXT_DATA_UNITS);
    for length in 1..=limits::TEXT_DATA_UNITS {
        let text = "x".repeat(length);
        drawing.asks(0, values(0..1, |_| text.clone()));
        let what = UiHappened::Change {
            target: target("draft"),
            value: UiValue::Text(Data::new(&text).expect("a text")),
        };
        let begun = Instant::now();
        drawing.does(0, PANEL, what);
        let changes = drawing.changes();
        times.push(begun.elapsed());
        assert!(matches!(*changes, [InterfaceChange::Values { .. }]));
        drawing.skip(20);
    }
    let whole: Duration = times.iter().sum();
    let (middle, most) = middle_and_most(times);
    println!(
        "{name}: {} keys in its last field, each answered with a value: a key in {middle:?}, at \
         most {most:?}; all in {whole:?}",
        limits::TEXT_DATA_UNITS
    );
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_all_the_values_of_a_plugin() {
    const ROUNDS: usize = 50;
    let (_, nodes) = SMALL;
    let mut drawing = Drawing::of(1);
    drawing.renders(0, PANEL, &view(0, nodes()));
    drawing.place(0, PANEL, Placement::Shown);
    assert_eq!(drawing.changes().len(), 1, "its tree");
    let mut times = [const { Vec::new() }; 2];
    for round in 0..ROUNDS {
        sets_all(&mut drawing, 0, round);
        let begun = Instant::now();
        drawing.does(0, PANEL, click());
        drawing.pump();
        let set = begun.elapsed();
        let begun = Instant::now();
        let changes = drawing.host.control().interface_changes();
        let taken = begun.elapsed();
        let [InterfaceChange::Values { values, .. }] = &*changes else {
            panic!("not its values: {}", changes.len());
        };
        assert_eq!(values.len(), limits::UI_VALUES_HELD, "all changed");
        for (times, took) in times.iter_mut().zip([set, taken]) {
            times.push(took);
        }
        drawing.skip(1_000);
    }
    let [set, taken] = times.map(middle_and_most);
    println!(
        "{} values of 1,000 bytes: all set after a click in {:?}, at most {:?}; taken in {:?}, at \
         most {:?}",
        limits::UI_VALUES_HELD,
        set.0,
        set.1,
        taken.0,
        taken.1
    );
}

#[test]
#[ignore = "a measurement: prints numbers"]
fn measure_many_plugins_at_rest() {
    const LOOKS: u32 = 1_000;
    const CLICKS: usize = 50;
    let (_, nodes) = SMALL;
    let view = |n: usize| view(n, nodes());
    let areas = areas();
    for plugins in [1, 16, 64_u8] {
        let mut drawing = Drawing::of(plugins);
        for plugin in 0..plugins.into() {
            for (n, area) in areas.iter().enumerate() {
                drawing.renders(plugin, area, &view(n));
                drawing.place(plugin, area, Placement::Shown);
            }
            sets_all(&mut drawing, plugin, 0);
        }
        let given = drawing.changes().len();
        assert_eq!(given, usize::from(plugins) * (areas.len() + 1), "all drawn");
        let begun = Instant::now();
        for _ in 0..LOOKS {
            drawing.host.tick();
        }
        let tick = begun.elapsed() / LOOKS;
        let begun = Instant::now();
        for _ in 0..LOOKS {
            assert!(drawing.host.control().interface_changes().is_empty());
        }
        let asked = begun.elapsed() / LOOKS;
        let mut times = Vec::new();
        for round in 1..=CLICKS {
            drawing.renders(0, PANEL, &view(100 + round));
            let begun = Instant::now();
            drawing.does(0, PANEL, click());
            let changes = drawing.changes();
            times.push(begun.elapsed());
            assert!(matches!(*changes, [InterfaceChange::Tree { .. }]));
            drawing.skip(1_000);
        }
        let (middle, most) = middle_and_most(times);
        println!(
            "{plugins} plugins of {} areas in view and {} values each: at rest a tick in {tick:?} \
             and what changed in {asked:?}; a click answered with a tree in {middle:?}, at most \
             {most:?}",
            areas.len(),
            limits::UI_VALUES_HELD
        );
    }
}
