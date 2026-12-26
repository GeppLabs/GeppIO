//! What the measurements of `measure_areas.rs` share: trees of several shapes, written as a plugin
//! writes them, and a host of scripted plugins that draw, on the machine's clocks. What a plugin
//! sends is written beforehand ([`Drawing::asks`]), so what writing it costs a plugin is in none of
//! the numbers.

use geppio_plugin_api::protocol::{Event, MethodCall, RequestId, ToGuest, ToHost};
use geppio_plugin_api::protocol::{UiEvent, UiHappened};
use geppio_plugin_api::view::{NodeKey, Target};
use geppio_plugin_api::{Capability, SurfaceName, Texts, Tree};
use geppio_plugin_host::broker::{Act, Edition, InstanceId, InterfaceChange, Placement};
use geppio_plugin_host::testing::{MemoryRuntime, starting};

use super::measure::{long_list, node, with_arguments};
use super::*;

/// The panel the person clicks in, and the one the status item shows.
pub(super) const PANEL: &str = "panel0";
/// The areas of a plugin: eight panels, the most a manifest has, and four widgets.
const PANELS: usize = 8;
const WIDGETS: usize = 4;

/// A tree's name, and what it has before its round, its field and its button.
pub(super) type Shape = (&'static str, fn() -> Vec<String>);

pub(super) const SMALL: Shape = ("20 nodes", || plain(16, 40));
pub(super) const MOST_NODES: Shape = ("256 KiB of small nodes", || plain(4_000, 28));
pub(super) const MOST_MEMORY: Shape = ("256 KiB of texts with every argument", || {
    with_arguments(261_000)
});

/// With 20 nodes, with a long list, and as large as a frame may be: in long texts, in small nodes
/// and in what takes the most memory.
pub(super) const SIZES: [Shape; 5] = [
    SMALL,
    ("a list of 200 rows", || {
        let (list, rows) = long_list();
        vec![node(list, &rows)]
    }),
    ("256 KiB of long texts", || plain(64, 3_950)),
    MOST_NODES,
    MOST_MEMORY,
];

/// The same for each of twelve areas, whose trees have one total.
pub(super) const OF_TWELVE: [Shape; 4] = [
    SMALL,
    ("80 KB of long texts", || plain(20, 3_950)),
    ("80 KB of small nodes", || plain(1_250, 28)),
    ("80 KB of texts with every argument", || {
        with_arguments(80_000)
    }),
];

/// `texts` texts of `bytes` each, no two alike.
fn plain(texts: usize, bytes: usize) -> Vec<String> {
    let text = |n: usize| {
        let text = format!("{n} ");
        format!(r#"{{"kind":"text","text":{{"data":"{text:x<bytes$}"}}}}"#)
    };
    (0..texts).map(text).collect()
}

/// A tree as a plugin writes it: `nodes`, then a text that no other `round` has, a field and a
/// button. These come last, so that whoever looks for one of them, or compares two rounds, walks
/// the whole tree.
pub(super) fn view(round: usize, mut nodes: Vec<String>) -> String {
    nodes.push(format!(
        r#"{{"kind":"text","text":{{"data":"round {round}"}}}}"#
    ));
    for (kind, key) in [("textField", "draft"), ("button", "more")] {
        nodes.push(format!(
            r#"{{"kind":"{kind}","key":"{key}","label":{{"text":"measure.more"}}}}"#
        ));
    }
    node(r#""kind":"column""#, &nodes)
}

/// The request `id` that renders `view` in `surface`, as the prelude writes it.
pub(super) fn render(id: u64, surface: &str, view: &str) -> String {
    let params = format!(r#"{{"surface":"{surface}","tree":{view}}}"#);
    format!(r#"{{"type":"request","id":{id},"method":"ui.render","params":{params}}}"#)
}

pub(super) fn texts() -> Texts {
    let en = br#"{"kind":"geppio-plugin-texts","version":1,"texts":{"measure.more":"More",
        "a":"All","chats":"Chats","open":"Open","state.working":"Working"}}"#;
    Texts::parse(en, None).expect("a text table")
}

/// The middle one of `times`, and the longest.
pub(super) fn middle_and_most(mut times: Vec<Duration>) -> (Duration, Duration) {
    times.sort_unstable();
    (times[times.len() / 2], times[times.len() - 1])
}

pub(super) fn surface(name: &str) -> SurfaceName {
    SurfaceName::parse(name).expect("a surface")
}

/// The node `key` of a [`view`].
pub(super) fn target(key: &str) -> Target {
    Target::node(NodeKey::parse(key).expect("a key"))
}

/// The person activated the button of a [`view`].
pub(super) fn click() -> UiHappened {
    UiHappened::Activate {
        target: Some(target("more")),
    }
}

/// The names of a plugin's areas, the panels first.
pub(super) fn areas() -> Vec<String> {
    let panels = (0..PANELS).map(|n| format!("panel{n}"));
    panels
        .chain((0..WIDGETS).map(|n| format!("widget{n}")))
        .collect()
}

/// The manifest of the plugin `id`: its panels, its widgets and a status item.
fn measured(id: &str) -> String {
    let panel = |n: usize| {
        format!(r#"{{"name":"panel{n}","title":"measure.more","icon":"list","place":"activity"}}"#)
    };
    let widget = |n: usize| {
        format!(
            r#"{{"name":"widget{n}","title":"measure.more","category":"development",
                "sizes":{{"min":{{"width":320,"height":240}},"default":{{"width":480,"height":640}}}},
                "regions":["main"]}}"#
        )
    };
    let panels: Vec<String> = (0..PANELS).map(panel).collect();
    let widgets: Vec<String> = (0..WIDGETS).map(widget).collect();
    let (panels, widgets) = (panels.join(","), widgets.join(","));
    format!(
        r#"{{"kind":"geppio-plugin","version":1,"api":"1.1","id":"{id}",
            "name":{{"en":"Measure"}},"pluginVersion":"1.0.0","entry":"main.js",
            "activation":"onDemand","capabilities":[
                {{"name":"ui.panel","purpose":{{"en":"Is measured."}}}},
                {{"name":"ui.widget","purpose":{{"en":"Is measured."}}}},
                {{"name":"status.item","purpose":{{"en":"Is clicked."}}}}],
            "exposes":[],"consumes":[],"texts":{{"en":"texts/en.json"}},
            "contributes":{{"panels":[{panels}],"widgets":[{widgets}],
                "statusItems":[{{"name":"status","title":"measure.more","icon":"bell"}}]}}}}"#
    )
}

/// The machine's clocks, moved on by what a measurement does not wait for: a plugin asks at a
/// limited rate and works for a limited part of each minute.
struct Ahead {
    system: SystemClock,
    by_us: Rc<Cell<u64>>,
}

impl Clock for Ahead {
    fn monotonic_us(&self) -> u64 {
        self.system.monotonic_us() + self.by_us.get()
    }

    fn wall_ms(&self) -> u64 {
        self.system.wall_ms() + self.by_us.get() / 1_000
    }

    fn thread_us(&self) -> Option<u64> {
        self.system.thread_us()
    }
}

/// A scripted plugin, and what the interface has of it.
struct Drawer {
    id: InstallationId,
    edition: Edition,
    /// What it sends at the next event of its surfaces, and how many requests it wrote so far.
    next: Rc<RefCell<Vec<Vec<u8>>>>,
    written: u64,
    /// What [`PANEL`] shows.
    panel: Option<(Arc<Tree>, InstanceId)>,
}

/// A host of scripted plugins that draw.
pub(super) struct Drawing {
    pub(super) host: PluginHost<MemoryRuntime, MemoryDisk>,
    plugins: Vec<Drawer>,
    acts: u64,
    ahead_us: Rc<Cell<u64>>,
}

impl Drawing {
    /// With so many `plugins`, each allowed its surfaces, and none started.
    pub(super) fn of(plugins: u8) -> Drawing {
        let ahead_us = Rc::new(Cell::new(0));
        let clock = Ahead {
            system: SystemClock::new(),
            by_us: Rc::clone(&ahead_us),
        };
        let broker = Broker::new(setup(GrantStore::new()));
        let mut host = PluginHost::new(broker, MemoryRuntime::new(), Box::new(clock));
        let plugins = (1..=plugins).map(|n| Drawer::install(&mut host, n));
        let plugins = plugins.collect();
        host.control().interface_changes();
        Drawing {
            host,
            plugins,
            acts: 0,
            ahead_us,
        }
    }

    /// The clocks go on by `ms`.
    pub(super) fn skip(&self, ms: u64) {
        self.ahead_us.set(self.ahead_us.get() + ms * 1_000);
    }

    /// `plugin` makes the request `call` at the next event of its surfaces, after those written
    /// before it.
    pub(super) fn asks(&mut self, plugin: usize, call: MethodCall) {
        let drawer = &mut self.plugins[plugin];
        drawer.written += 1;
        let id = RequestId::new(drawer.written).expect("an id");
        let frame = ToHost::Request {
            id,
            held: None,
            call,
        }
        .encode();
        drawer.next.borrow_mut().push(frame.into_bytes());
    }

    /// The same for the request that renders `view` in `surface`: how many bytes it has.
    pub(super) fn renders(&mut self, plugin: usize, surface: &str, view: &str) -> usize {
        let drawer = &mut self.plugins[plugin];
        drawer.written += 1;
        let frame = render(drawer.written, surface, view).into_bytes();
        let bytes = frame.len();
        drawer.next.borrow_mut().push(frame);
        bytes
    }

    pub(super) fn place(&mut self, plugin: usize, name: &str, placement: Placement) {
        let drawer = &mut self.plugins[plugin];
        if placement == Placement::Closed && name == PANEL {
            drawer.panel = None;
        }
        let mut control = self.host.control();
        let placed = control.place(drawer.id, &surface(name), placement);
        placed.expect("one of its areas");
    }

    /// The person did `what` in the surface `of` of `plugin`, just now, on what the interface has
    /// of its panel.
    pub(super) fn does(&mut self, plugin: usize, of: &str, what: UiHappened) {
        self.acts += 1;
        let drawer = &self.plugins[plugin];
        let act = Act {
            number: self.acts,
            ago_ms: 0,
            seen: drawer
                .panel
                .as_ref()
                .and_then(|(tree, _)| what.seen_in(tree)),
            run: drawer.panel.as_ref().map(|(_, run)| *run),
            edition: drawer.edition,
        };
        let event = UiEvent {
            surface: surface(of),
            what,
            dropped: 0,
        };
        self.host.control().happened(drawer.id, event, act);
    }

    /// The plugins do what they do now.
    pub(super) fn pump(&mut self) {
        while self.host.pump(1_000) == Pumped::More {}
    }

    /// What the interface takes once they did.
    pub(super) fn changes(&mut self) -> Vec<InterfaceChange> {
        self.pump();
        let changes = self.host.control().interface_changes();
        for change in &changes {
            if let InterfaceChange::Tree {
                installation,
                surface,
                tree,
                run,
                ..
            } = change
                && surface.as_str() == PANEL
                && let Some(drawer) = self.plugins.iter_mut().find(|d| d.id == *installation)
            {
                drawer.panel = Some((Arc::clone(tree), *run));
            }
        }
        changes
    }

    /// The person stops every plugin.
    pub(super) fn stop(&mut self) {
        for drawer in &self.plugins {
            let stopped = self.host.control().stop(drawer.id);
            stopped.expect("an installed plugin");
        }
        self.pump();
    }
}

impl Drawer {
    /// The plugin number `n`, installed in `host` with its texts and its three permissions.
    fn install(host: &mut PluginHost<MemoryRuntime, MemoryDisk>, n: u8) -> Drawer {
        let manifest = measured(&format!("test.measure{n}"));
        let manifest = manifest::parse(manifest.as_bytes()).expect("a manifest");
        let installation = installation_of(&manifest, n);
        let id = installation.id();
        let next: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
        let sends = Rc::clone(&next);
        host.runtime().script(manifest.id().as_str(), move || {
            let sends = Rc::clone(&sends);
            starting(move |frame, guest| {
                if let ToGuest::Event(Event::Ui(_)) = frame {
                    for frame in sends.take() {
                        guest.unchecked(frame);
                    }
                }
            })
        });
        let mut control = host.control();
        control
            .install(installation, manifest, Vec::new())
            .expect("installed");
        let edition = control.edition(id).expect("installed");
        control
            .set_texts(id, edition, Arc::new(texts()))
            .expect("its texts");
        for capability in [
            Capability::Panel,
            Capability::Widget,
            Capability::StatusItem,
        ] {
            let give = Give::Capability {
                capability,
                scope: None,
                lifetime: Lifetime::UntilRevoked,
            };
            control.give(id, give).expect("allowed");
        }
        Drawer {
            id,
            edition,
            next,
            written: 0,
            panel: None,
        }
    }
}
