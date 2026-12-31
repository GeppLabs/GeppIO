//! The areas of plugins that are scripts of a test, in a window that has nothing else. Their host is
//! turned by the test, so what is counted between two turns is only what the test did, and nothing
//! here waits.

mod doing;
mod focus;
mod language;
mod listed;
mod pace;
mod places;
mod preparing;
mod shown;
mod workbench;
mod written;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geppio_app_core::plugins::testing::ByHand;
use geppio_app_core::plugins::{Installed, Message, Over, Start};
use geppio_fs::disk::memory::MemoryDisk;
use geppio_plugin_api::protocol::{
    Event, MethodCall, SourceValue, ToGuest, UiEvent, UiHappened, UiValue,
};
use geppio_plugin_api::view::{Data, NodeKey, Target};
use geppio_plugin_api::{
    ApiLevel, DataPath, FieldName, Manifest, Name, PluginId, PluginRef, Publisher, Tree, manifest,
};
use geppio_plugin_host::authority::Policy;
use geppio_plugin_host::broker::Give;
use geppio_plugin_host::testing::{self, Counted, Counts, Guest, ManualClock, MemoryRuntime};
use geppio_plugin_host::{Installation, Lifetime, Monotonic, Now, Subject, Time};
use geppio_plugin_ui::Lock;
use geppui::AutomationId;
use geppui::testing::ViewTest;
use gpui::{
    AppContext, BackgroundExecutor, Entity, FocusHandle, Focusable, InteractiveElement,
    MouseButton, ParentElement, Render, Styled, TestAppContext, div, px,
};
use serde_json::{Value, json};

use super::*;
use crate::i18n::{self, I18n, Preference};

/// The plugins of the tests and the widgets of each. No two have one of the same name, so that a
/// name alone says which one is meant.
const PLUGINS: [(&str, [&str; 2]); 3] = [
    (FIRST, ["one", "two"]),
    (SECOND, ["three", "four"]),
    (THIRD, ["five", "six"]),
];
const FIRST: &str = "acme.first";
const SECOND: &str = "acme.second";
const THIRD: &str = "acme.third";
/// A widget that a layout names and the first plugin does not have, as after an update that took it
/// away.
const GONE: &str = "gone";

/// The most reports that one step of a test has the window follow.
const ROUNDS: usize = 100;

/// A second, in ms: how often a plugin of the tests looks for what it is to do ([`looking`]).
const LOOK_MS: u64 = 1_000;

gpui::actions!(geppio_areas_tests, [Bound]);

/// The key that the window of the tests takes for itself, bound to nothing.
const TAKEN: &str = "f7";

fn id(n: usize) -> InstallationId {
    let byte = u8::try_from(n + 1).expect("few plugins");
    InstallationId::from_bytes([byte; 16])
}

/// The number of the plugin that has `widget`.
fn owner(widget: &str) -> usize {
    let widget = if widget == GONE { "one" } else { widget };
    let mut all = PLUGINS.iter();
    all.position(|(_, own)| own.contains(&widget))
        .expect("a widget of the tests")
}

fn surface(widget: &str) -> SurfaceName {
    SurfaceName::parse(widget).expect("a name of the tests")
}

fn at(widget: &str) -> AreaKey {
    (id(owner(widget)), surface(widget))
}

fn node(key: &str) -> Target {
    Target::node(NodeKey::parse(key).expect("a key of the tests"))
}

/// The plugin of the number `n` in [`PLUGINS`], as the application has it.
fn installed(n: usize, version: &str) -> Installed {
    let (name, widgets) = &PLUGINS[n];
    // It has room in the Sidebar too.
    let least = json!({"width": 200, "height": 240});
    let size = json!({"width": 320, "height": 240});
    let widget = |name: &&str| {
        json!({
            "name": name, "title": "area.title", "category": "development",
            "sizes": {"min": least, "default": size}, "regions": ["main", "sidebar"],
        })
    };
    let widgets: Vec<Value> = widgets.iter().map(widget).collect();
    let text = json!({
        "kind": "geppio-plugin", "version": 1, "api": "1.1", "id": name,
        "name": {"en": "Notes", "pt-BR": "Notas"}, "pluginVersion": version,
        "entry": "main.js", "activation": "onDemand",
        "texts": {"en": "texts/en.json", "pt-BR": "texts/pt-br.json"},
        "capabilities": [{"name": "ui.widget", "purpose": {"en": "Shows what it has."}}],
        "exposes": [], "consumes": [], "contributes": {"widgets": widgets},
    });
    let plugin = PluginRef {
        publisher: Publisher::Local,
        id: PluginId::parse(name).expect("an id of the tests"),
    };
    Installed {
        installation: Installation::new(plugin, id(n)),
        manifest: manifest::parse(text.to_string().as_bytes()).expect("a manifest of the tests"),
        code: Arc::default(),
        enabled: true,
    }
}

/// The text tables of every plugin, by their paths: what its button says differs by the language.
fn table(path: &DataPath) -> Option<Vec<u8>> {
    let (title, go) = match path.as_str() {
        "texts/en.json" => ("Area", "Go"),
        "texts/pt-br.json" => ("\u{c1}rea", "Ir"),
        _ => return None,
    };
    let texts = json!({"area.title": title, "go": go});
    let table = json!({"kind": "geppio-plugin-texts", "version": 1, "texts": texts});
    Some(table.to_string().into_bytes())
}

/// What the person gives a plugin that may have its widgets.
fn give() -> Give {
    Give::Capability {
        capability: Capability::Widget,
        scope: None,
        lifetime: Lifetime::UntilRevoked,
    }
}

fn now() -> Now {
    Now {
        monotonic: Monotonic::from_millis(5_000_000),
        wall: Time::from_millis(1_765_000_000_000),
    }
}

// ---- What a plugin draws ------------------------------------------------------------------

fn tree(view: &Value) -> Tree {
    let file = json!({"kind": "geppio-plugin-view", "version": 1, "view": view}).to_string();
    Tree::parse_file(file.as_bytes(), ApiLevel::CURRENT).expect("a view of the tests")
}

fn text(key: &str, says: &str) -> Value {
    json!({"kind": "text", "key": key, "text": {"data": says}})
}

/// What the field `status.count` of the plugin says.
fn count() -> Value {
    json!({"kind": "badge", "key": "count", "text": {"bind": "status.count"}})
}

/// A node of `kind` that says "Go", or is named so.
fn control(kind: &str, key: &str) -> Value {
    json!({"kind": kind, "key": key, "label": {"text": "go"}})
}

/// Rows without anything in them, `r0` to `r<count>`.
fn rows(count: usize) -> Value {
    let row = |n: usize| {
        let key = format!("r{n}");
        json!({"kind": "listItem", "key": key, "name": {"data": key}, "children": []})
    };
    let mut list = control("list", "rows");
    list["children"] = (0..count).map(row).collect();
    list
}

fn column(children: &[Value]) -> Value {
    json!({"kind": "column", "children": children})
}

/// The view file of every widget.
fn view_file() -> Value {
    column(&[text("file", "File"), control("button", "send")])
}

fn render(widget: &str, view: &Value) -> MethodCall {
    MethodCall::UiRender {
        surface: surface(widget),
        tree: Box::new(tree(view)),
    }
}

/// Sets what [`count`] says.
fn counts(says: &str) -> MethodCall {
    let field = FieldName::parse("count").expect("a field of the tests");
    let value = SourceValue::text(says).expect("it is short");
    MethodCall::UiValues {
        source: Name::parse("status").expect("a source of the tests"),
        values: BTreeMap::from([(field, Some(value))]),
    }
}

// ---- What a plugin does -------------------------------------------------------------------

/// What each plugin is to ask, once it looks.
type Asks = Rc<RefCell<Vec<MethodCall>>>;

/// A plugin that looks once a second for what the test has it ask, and asks it.
fn looking(asks: &Asks) -> impl Fn() -> testing::Script + 'static {
    let asks = Rc::clone(asks);
    move || {
        let asks = Rc::clone(&asks);
        Box::new(move |frame, guest| match frame {
            ToGuest::Init(_) => {
                guest.started();
                guest.request(MethodCall::TimerSet {
                    name: Name::parse("look").expect("a timer of the tests"),
                    after_ms: LOOK_MS,
                    every_ms: Some(LOOK_MS),
                });
            }
            ToGuest::Event(Event::Timer { .. }) => {
                for call in asks.borrow_mut().drain(..) {
                    guest.request(call);
                }
            }
            _ => {}
        })
    }
}

/// A plugin that does `does` with each thing that happens in its areas, one that came into view
/// among them, and nothing by itself.
fn answering(
    does: impl Fn(&UiEvent, &mut Guest<'_>) + 'static,
) -> impl Fn() -> testing::Script + 'static {
    let does = Rc::new(does);
    move || {
        let does = Rc::clone(&does);
        testing::starting(move |frame, guest| {
            if let ToGuest::Event(Event::Ui(event)) = frame {
                does(event, guest);
            }
        })
    }
}

// ---- The window ---------------------------------------------------------------------------

/// The areas in view, one below another, and something of GeppIO's above them.
struct Shell {
    areas: Entity<Areas>,
    drawing: Drawing,
    open: BTreeMap<AreaKey, Placement>,
    /// Those that the last frame has.
    there: Vec<AreaKey>,
    /// How large each of them is.
    size: (f32, f32),
    own: FocusHandle,
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = super::frame(&self.drawing, window, cx);
        let (width, height) = self.size;
        let areas = self.areas.read(cx);
        let painted = areas.paints.marker();
        let shown = self
            .open
            .iter()
            .filter(|(_, at)| **at == Placement::Shown)
            .filter_map(|(key, _)| Some((key.clone(), areas.area(key)?)));
        let (there, shown): (Vec<_>, Vec<_>) = shown.unzip();
        self.there = there;
        let places = shown.into_iter().map(|area| {
            let place = div().flex_none().w(px(width)).h(px(height));
            place.child(area.element(Lock::Open))
        });
        let own = div().automation_id("own").track_focus(&self.own);
        // This one keeps a press for itself, and takes no focus.
        let keeps = div()
            .automation_id("keeps")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let own = div()
            .flex_none()
            .flex()
            .child(own.size(px(20.0)))
            .child(keeps.size(px(20.0)));
        div()
            .size_full()
            .flex()
            .flex_col()
            // A key that is bound to something ends here, and so does one that this takes itself.
            .on_action(|_: &Bound, _, _| {})
            .on_key_down(|press, _, cx| {
                if press.keystroke.key == TAKEN {
                    cx.stop_propagation();
                }
            })
            .child(first)
            .child(own)
            .children(places)
            .child(painted)
    }
}

/// The view files of the plugins of the tests.
#[derive(Default)]
struct Folder {
    files: BTreeMap<AreaKey, Arc<Tree>>,
    /// The manifests of those that were updated with another than the first.
    manifests: BTreeMap<usize, Manifest>,
    /// No text table can be read.
    without_tables: bool,
    /// The one that a defect of GeppIO's ends the reading of.
    broken: Option<AreaKey>,
    /// The widgets whose files were read, in that order.
    read: Vec<String>,
    /// What says which thread a file is read on, and whether each was read on the interface's.
    threads: Option<BackgroundExecutor>,
    on_the_interface: Vec<bool>,
}

impl Folder {
    /// A file is read now.
    fn reads(&mut self) {
        let threads = self.threads.iter();
        self.on_the_interface
            .extend(threads.map(BackgroundExecutor::is_main_thread));
    }
}

type Views = Arc<Mutex<Folder>>;

fn folder(views: &Views) -> MutexGuard<'_, Folder> {
    views.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The window, and the host of its plugins.
struct Held {
    app: ViewTest<Shell>,
    plugins: Plugins,
    host: ByHand<Counted<MemoryRuntime>, MemoryDisk>,
    clock: ManualClock,
    /// What the plugins' code ran.
    ran: Arc<Counts>,
    /// What each plugin is to ask.
    to_ask: [Asks; PLUGINS.len()],
    views: Views,
}

impl Held {
    /// The plugins may have their widgets, none is open, and each plugin is [`looking`].
    fn new(cx: &mut TestAppContext) -> Held {
        Held::with(cx, |_| {})
    }

    /// The same, after `set_up` gave the plugins other scripts.
    fn with(cx: &mut TestAppContext, set_up: impl FnOnce(&MemoryRuntime)) -> Held {
        let plugins = Plugins::default();
        let clock = ManualClock::new(now());
        let runtime = MemoryRuntime::with_clock(clock.clone());
        let to_ask: [Asks; PLUGINS.len()] = Default::default();
        for ((name, _), asks) in PLUGINS.iter().zip(&to_ask) {
            runtime.script(name, looking(asks));
        }
        set_up(&runtime);
        let (host, ran) = hosted(&plugins, runtime, &clock);
        let file = Arc::new(tree(&view_file()));
        let all = PLUGINS.iter().flat_map(|(_, widgets)| widgets);
        let all = all.chain([&GONE]);
        let files = all.map(|widget| (at(widget), Arc::clone(&file)));
        let folder = Folder {
            files: files.collect(),
            threads: Some(cx.executor()),
            ..Folder::default()
        };
        let views: Views = Arc::new(Mutex::new(folder));
        let app = window(cx, plugins.clone(), reads(&views));
        let mut held = Held {
            app,
            plugins,
            host,
            clock,
            ran,
            to_ask,
            views,
        };
        held.follow();
        held
    }

    /// The plugins' thread ends, and the window follows that; after `meanwhile` another one starts,
    /// which the window did not follow yet.
    fn another(self, meanwhile: impl FnOnce(&ViewTest<Shell>)) -> Held {
        let Held {
            mut app,
            plugins,
            host,
            clock,
            to_ask,
            views,
            ..
        } = self;
        host.end(Over::Ended);
        let report = plugins.take();
        assert_eq!(report.over, Some(Over::Ended));
        app.update(|shell, window, cx| {
            shell
                .areas
                .update(cx, |areas, cx| areas.follow(report, window, cx));
        });
        meanwhile(&app);
        let runtime = MemoryRuntime::with_clock(clock.clone());
        let (host, ran) = hosted(&plugins, runtime, &clock);
        Held {
            app,
            plugins,
            host,
            clock,
            ran,
            to_ask,
            views,
        }
    }

    /// Whether the window was woken since it took the last report.
    fn woken(&self) -> bool {
        self.plugins.changed().hold(Duration::ZERO)
    }

    /// Takes what was told, and has the window follow it.
    fn takes(&mut self) {
        let report = self.plugins.take();
        self.follows(report);
    }

    fn follows(&mut self, report: Report) {
        self.app.update(|shell, window, cx| {
            shell
                .areas
                .update(cx, |areas, cx| areas.follow(report, window, cx));
        });
    }

    /// The host does all that it has to do, and the window follows what it is woken for, as its own
    /// task does, until neither has more. How many reports there were.
    fn follow(&mut self) -> usize {
        for reports in 0..ROUNDS {
            self.host.settle();
            if !self.woken() {
                return reports;
            }
            self.takes();
        }
        panic!("the plugins always have something to tell");
    }

    /// One cycle of the host, and what it told followed.
    fn step(&mut self) {
        self.host.turn();
        if self.woken() {
            self.takes();
        }
    }

    /// The window has its areas at `places` from now on, and no other; all that comes of it is
    /// followed.
    fn wants(&mut self, places: &[(&str, Placement)]) {
        self.asks_for(places);
        self.follow();
    }

    /// The same, nothing that comes of it followed yet.
    fn asks_for(&mut self, places: &[(&str, Placement)]) {
        let places = places.iter().map(|(widget, place)| (at(widget), *place));
        let places: BTreeMap<_, _> = places.collect();
        self.app.update(|shell, _, cx| {
            shell.areas.update(cx, |areas, cx| areas.want(&places, cx));
            shell.open = places;
            cx.notify();
        });
    }

    /// The window has `widgets` in view, and no other area.
    fn shows(&mut self, widgets: &[&str]) {
        let places = widgets.iter().map(|widget| (*widget, Placement::Shown));
        self.wants(&places.collect::<Vec<_>>());
    }

    /// The plugin of `widget` asks `call` when it looks next.
    fn asks(&self, widget: &str, call: MethodCall) {
        self.to_ask[owner(widget)].borrow_mut().push(call);
    }

    /// The plugin of `widget` draws `view` there when it looks next.
    fn draws(&self, widget: &str, view: &Value) {
        self.asks(widget, render(widget, view));
    }

    /// The plugins look, and the host does what they ask; the window did not follow it yet.
    fn looks(&mut self) {
        self.clock.pass(LOOK_MS, 0);
        self.host.settle();
    }

    /// The plugins look, and the window follows it.
    fn look(&mut self) {
        self.looks();
        self.follow();
    }

    /// `view` is what `widget` shows, drawn by its plugin.
    fn drawn(&mut self, widget: &str, view: &Value) {
        self.draws(widget, view);
        self.look();
    }

    /// The plugin of `widget` is `version` of it now, which has its permission too. The window did
    /// not follow it yet.
    fn updates(&mut self, widget: &str, version: &str) {
        let Installed {
            installation,
            manifest,
            code,
            ..
        } = installed(owner(widget), version);
        let mut control = self.host.host().control();
        let updated = control.update(installation.id(), installation, manifest, code);
        assert!(updated.is_ok(), "{updated:?}");
        self.host.settle();
    }

    /// The person takes back what the plugin of `widget` may have.
    fn revokes(&mut self, widget: &str) {
        let subject = Subject::Capability(Capability::Widget);
        let mut control = self.host.host().control();
        let saved = control.revoke(id(owner(widget)), &subject);
        assert!(saved.is_ok(), "{saved:?}");
        self.host.settle();
    }

    /// The person gives it again.
    fn gives(&mut self, widget: &str) {
        let saved = self.host.host().control().give(id(owner(widget)), give());
        assert!(saved.is_ok(), "{saved:?}");
    }

    /// What the person did that reached the plugins since the last time.
    fn heard(&mut self) -> Vec<UiEvent> {
        self.host.settle();
        let received = self.host.host().runtime().inner().take_received();
        let events = received.into_iter().filter_map(|(_, frame)| match frame {
            ToGuest::Event(Event::Ui(event)) if event.what.by_person() => Some(event),
            _ => None,
        });
        events.collect()
    }

    /// The widgets whose view files were read since the last time, by name: those of several
    /// plugins are read side by side.
    fn read(&self) -> Vec<String> {
        let mut read = std::mem::take(&mut folder(&self.views).read);
        read.sort();
        read
    }

    /// How many messages the window sent, or found no room for.
    fn said(&self) -> usize {
        self.areas(|areas| areas.speaker.said)
    }

    fn areas<T>(&self, read: impl FnOnce(&Areas) -> T) -> T {
        self.app.read(|shell, cx| read(shell.areas.read(cx)))
    }

    /// What the window keeps of the area `widget`.
    fn area<T>(&self, widget: &str, read: impl FnOnce(&Area) -> T) -> T {
        let (of, surface) = at(widget);
        self.areas(|areas| read(&areas.owners[&of].areas[&surface]))
    }

    /// The id that the node `key` of `widget` has on screen.
    fn node(&self, widget: &str, key: &str) -> String {
        self.area(widget, |area| format!("{}-{key}", area.id))
    }

    /// Has all of the area `widget` drawn, when the window has it: what a frame paints from the one
    /// before is in no list of its elements.
    fn whole(&mut self, widget: &str) {
        let id = self.area(widget, |area| area.id.to_string());
        let there = self.app.read(|shell, _| shell.there.contains(&at(widget)));
        let mut listed = self.app.elements().into_iter();
        if there && !listed.any(|shown| shown.id == id.as_str()) {
            self.app.update(|_, window, _| window.refresh());
        }
    }

    /// What the node `key` of `widget` says; `None` when it is not on screen.
    fn says(&mut self, widget: &str, key: &str) -> Option<String> {
        self.whole(widget);
        self.drew(widget, key)
    }

    /// The same in the last frame, which nothing here asked for: only what changed is in it.
    fn drew(&mut self, widget: &str, key: &str) -> Option<String> {
        let own = self.node(widget, key);
        let mut all = self.app.elements().into_iter();
        let own = all.find(|shown| shown.id == own.as_str())?;
        own.name.map(|name| name.to_string())
    }

    fn click(&mut self, widget: &str, key: &str) {
        self.whole(widget);
        let own = self.node(widget, key);
        self.app.click(&own);
    }

    /// The area that the focus is in.
    fn focused(&mut self) -> Option<AreaKey> {
        self.app.update(|shell, window, cx| {
            let areas = shell.areas.read(cx);
            let mut open = shell.open.keys();
            open.find(|key| {
                let area = areas.area(key);
                area.is_some_and(|area| area.focus_handle(cx).contains_focused(window, cx))
            })
            .cloned()
        })
    }
}

/// A host of `plugins` over `runtime`, every plugin of the tests allowed its widgets.
fn hosted(
    plugins: &Plugins,
    runtime: MemoryRuntime,
    clock: &ManualClock,
) -> (ByHand<Counted<MemoryRuntime>, MemoryDisk>, Arc<Counts>) {
    let all: Vec<_> = (0..PLUGINS.len()).map(|n| installed(n, "1.0.0")).collect();
    let start = Start {
        known: all.iter().map(|one| one.installation.clone()).collect(),
        installed: all,
        folder: None,
        policy: Policy::open(),
        locale: Locale::En,
        shown: true,
    };
    let runtime = Counted::new(runtime);
    let ran = runtime.counts();
    let host = ByHand::start(plugins, start, runtime, clock.boxed());
    let mut host = host.expect("the handle has no other host");
    for n in 0..PLUGINS.len() {
        let given = host.host().control().give(id(n), give());
        assert!(given.is_ok(), "{given:?}");
    }
    (host, ran)
}

/// What reads the files of the plugins of the tests, their view files out of `views`. The plugins
/// are installed in the opposite order to that of their ids.
fn reads(views: &Views) -> ReadFiles {
    let views = Arc::clone(views);
    Arc::new(move |of| {
        let views = Arc::clone(&views);
        folder(&views).reads();
        let own = Arc::clone(&views);
        let view = move |widget: &SurfaceName| {
            let mut folder = folder(&own);
            folder.reads();
            let key = (of, widget.clone());
            folder.read.push(widget.as_str().to_owned());
            if folder.broken.as_ref() == Some(&key) {
                panic!("a defect of the tests");
            }
            folder.files.get(&key).cloned()
        };
        let n = (0..PLUGINS.len()).find(|n| id(*n) == of)?;
        let plugin = installed(n, "1.0.0");
        let (manifest, without) = {
            let folder = folder(&views);
            let manifest = folder.manifests.get(&n).cloned();
            (manifest.unwrap_or(plugin.manifest), folder.without_tables)
        };
        let table = move |path: &DataPath| table(path).filter(|_| !without);
        let own = (&plugin.installation, &manifest);
        let mut files = Files::of(PLUGINS.len() - n, own, Arc::new(table))?;
        files.view = Arc::new(view);
        Some(files)
    })
}

/// A window, in English, with the areas of `plugins`.
fn window(cx: &mut TestAppContext, plugins: Plugins, read: ReadFiles) -> ViewTest<Shell> {
    ViewTest::open(cx, (640.0, 480.0), move |window, cx| {
        speaks(Preference::En, cx);
        let drawing = Drawing::default();
        let window = (window.window_handle(), Rc::clone(&drawing));
        Shell {
            areas: cx.new(|cx| Areas::new(plugins, read, window, cx)),
            drawing,
            open: BTreeMap::new(),
            there: Vec::new(),
            size: (300.0, 100.0),
            own: cx.focus_handle(),
        }
    })
}

/// The person reads this language from now on.
fn speaks(preference: Preference, cx: &mut App) {
    let system = geppio_i18n::Locale::En;
    i18n::install(cx, I18n { preference, system });
}

/// The person pressed the button `key`, or activated it.
fn pressed(key: &str) -> UiHappened {
    UiHappened::Activate {
        target: Some(node(key)),
    }
}

/// The field `key` holds `text` now.
fn typed(key: &str, text: &str) -> UiHappened {
    UiHappened::Change {
        target: node(key),
        value: UiValue::Text(Data::new(text).expect("it is short")),
    }
}

/// `what` in `widget`, nothing lost before it.
fn event(widget: &str, what: UiHappened) -> UiEvent {
    UiEvent {
        surface: surface(widget),
        what,
        dropped: 0,
    }
}
