//! The interface's side of the tests: the plugin `acme.agents` (the widget `conversation`, the
//! panel `agents` and the status item `status`), whose surfaces the test places, acts on and
//! takes the changes of, as the application will. What the person acts on is what the interface
//! shows then: the view file until the plugin's first tree was taken, after it the latest taken.

use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_plugin_api::protocol::{
    Event, ReplyError, SourceValue, UiEvent, UiHappened, UiValue, UiValues,
};
use geppio_plugin_api::view::{Data, LongText, NodeKey, Target};
use geppio_plugin_api::{Capability, FieldName, SurfaceName, Tree};
use serde_json::{Value, json};

use super::*;
use crate::broker::{Act, Edition, InterfaceChange, Placement};
use crate::identity::Installation;

/// The plugin that draws.
pub(super) const AGENTS: &str = "acme.agents";
/// The capabilities of the three kinds.
pub(super) const KINDS: [Capability; 3] = [
    Capability::Widget,
    Capability::Panel,
    Capability::StatusItem,
];

/// `now()` plus `ms`, on both clocks.
pub(super) fn at(ms: u64) -> Now {
    now().after(ms)
}

pub(super) fn surface(name: &str) -> SurfaceName {
    SurfaceName::parse(name).unwrap()
}

/// The node whose key is `key`.
pub(super) fn node(key: &str) -> Target {
    Target::node(NodeKey::parse(key).unwrap())
}

/// The person activated the node `key`.
pub(super) fn click(key: &str) -> UiHappened {
    UiHappened::Activate {
        target: Some(node(key)),
    }
}

/// The person activated the status item.
pub(super) fn item() -> UiHappened {
    UiHappened::Activate { target: None }
}

/// The text field `draft` holds `text` now.
pub(super) fn typed(text: &str) -> UiHappened {
    UiHappened::Change {
        target: node("draft"),
        value: UiValue::Text(Data::new(text).unwrap()),
    }
}

/// Enter in the text field `draft`.
pub(super) fn submitted(text: &str) -> UiHappened {
    UiHappened::Submit {
        target: node("draft"),
        value: Data::new(text).unwrap(),
    }
}

pub(super) fn visible(shown: bool) -> UiHappened {
    UiHappened::Visible { shown }
}

/// An event as the plugin takes it: the surface, what happened there and how many were lost
/// before it.
pub(super) type Told = (String, UiHappened, u64);

pub(super) fn told(name: &str, what: UiHappened, dropped: u64) -> Told {
    (name.to_owned(), what, dropped)
}

/// `ui.render` of [`board`] with `note`, its text field of the revision 0.
pub(super) fn draw(name: &str, note: &str) -> MethodCall {
    render(name, board(note, 0))
}

/// `ui.render` of the tree whose root is `view`.
pub(super) fn render(name: &str, view: Value) -> MethodCall {
    MethodCall::UiRender {
        surface: surface(name),
        tree: Box::new(tree(view)),
    }
}

pub(super) fn focus(name: &str, key: &str) -> MethodCall {
    MethodCall::UiFocus {
        surface: surface(name),
        target: node(key),
    }
}

pub(super) fn show(name: &str) -> MethodCall {
    MethodCall::UiShow {
        surface: surface(name),
    }
}

/// `ui.values` of `agents`: a text sets a field, `None` removes it.
pub(super) fn values(fields: &[(&str, Option<&str>)]) -> MethodCall {
    let value = |text: &str| SourceValue::text(text).unwrap();
    let fields = fields.iter().map(|(name, text)| (*name, text.map(value)));
    values_of(fields.collect())
}

/// `ui.values` of `agents`, each field as it is given.
pub(super) fn values_of(fields: Vec<(&str, Option<SourceValue>)>) -> MethodCall {
    let fields = fields.into_iter();
    let fields = fields.map(|(name, value)| (FieldName::parse(name).unwrap(), value));
    MethodCall::UiValues {
        source: Name::parse_endpoint("agents").unwrap(),
        values: fields.collect::<UiValues>(),
    }
}

/// `ui.append` to a field of `agents`.
pub(super) fn append(field: &str, at: usize, text: &str) -> MethodCall {
    MethodCall::UiAppend {
        source: Name::parse_endpoint("agents").unwrap(),
        field: FieldName::parse(field).unwrap(),
        at,
        text: LongText::new(text).unwrap(),
    }
}

/// What the interface shows in a surface: a tree, the run that drew it, `None` for the view file of
/// the manifest, and the edition of the plugin whose surface it is.
#[derive(Clone, Debug)]
pub(super) struct Screen {
    pub(super) tree: Arc<Tree>,
    pub(super) run: Option<InstanceId>,
    pub(super) edition: Edition,
}

impl Screen {
    /// The view file: every surface of the tests starts with [`board`].
    pub(super) fn of_file(edition: Edition) -> Screen {
        Screen {
            tree: Arc::new(tree(board("", 0))),
            run: None,
            edition,
        }
    }

    /// The act `number`, `ago_ms` ago, of a person who did `what` here.
    pub(super) fn act(&self, what: &UiHappened, number: u64, ago_ms: u64) -> Act {
        Act {
            number,
            ago_ms,
            seen: what.seen_in(&self.tree),
            run: self.run,
            edition: self.edition,
        }
    }
}

/// A broker with the plugin that draws.
pub(super) struct Desk {
    pub(super) broker: Broker<MemoryDisk>,
    pub(super) agents: InstallationId,
    /// What the interface shows in each surface of the plugin, but the view files.
    pub(super) screens: BTreeMap<SurfaceName, Screen>,
    /// The edition of each plugin that the interface last heard of.
    pub(super) editions: BTreeMap<InstallationId, Edition>,
    pub(super) acts: u64,
}

impl Desk {
    pub(super) fn new() -> Desk {
        Desk::with(json!([]), json!([]))
    }

    /// As [`Desk::new`], the plugin exposing and consuming endpoints too.
    pub(super) fn with(exposes: Value, consumes: Value) -> Desk {
        let mut desk = Desk {
            broker: Broker::new(setup(Policy::open())),
            agents: installation(AGENTS, 7).id(),
            screens: BTreeMap::new(),
            editions: BTreeMap::new(),
            acts: 0,
        };
        let manifest = drawing(AGENTS, (&["conversation"], &["agents"]), exposes, consumes);
        desk.install(installation(AGENTS, 7), manifest);
        desk
    }

    /// Installs a plugin that draws, with the texts of [`texts`] and its surfaces allowed. The
    /// interface takes that there is another one.
    pub(super) fn install(&mut self, plugin: Installation, manifest: Manifest) -> InstallationId {
        let id = plugin.id();
        self.broker
            .install(plugin, manifest, Vec::new(), now())
            .unwrap();
        let edition = self.broker.edition(id).unwrap();
        let given = self.broker.set_texts(id, edition, Arc::new(texts()));
        given.unwrap();
        for kind in KINDS {
            self.allow(id, kind, Lifetime::UntilRevoked, now());
        }
        assert_eq!(names(&self.changes(now())), ["cleared"]);
        id
    }

    /// A surface of the plugin that shows its view file.
    pub(super) fn file(&self) -> Screen {
        self.file_of(self.agents)
    }

    /// The same of the plugin `of`.
    pub(super) fn file_of(&self, of: InstallationId) -> Screen {
        Screen::of_file(self.editions[&of])
    }

    /// The person allows `of` the capability `kind`.
    pub(super) fn allow(
        &mut self,
        of: InstallationId,
        kind: Capability,
        lifetime: Lifetime,
        at: Now,
    ) {
        let give = Give::Capability {
            capability: kind,
            scope: None,
            lifetime,
        };
        self.broker.give(of, give, at).unwrap();
    }

    /// The plugin is updated to a version with these surfaces, whose tables nobody gave yet.
    pub(super) fn update(&mut self, surfaces: (&[&str], &[&str])) {
        self.update_to(drawing(AGENTS, surfaces, json!([]), json!([])));
    }

    /// The same, to the version of `manifest`.
    pub(super) fn update_to(&mut self, manifest: Manifest) {
        let plugin = installation(AGENTS, 7);
        let updated = self
            .broker
            .update(self.agents, plugin, manifest, Vec::new(), now());
        updated.unwrap();
    }

    /// The application gives the tables of the plugin.
    pub(super) fn gives_tables(&mut self) {
        let edition = self.broker.edition(self.agents).unwrap();
        let tables = Arc::new(texts());
        let given = self.broker.set_texts(self.agents, edition, tables);
        assert_eq!(given, Ok(()));
    }

    /// The surface `name` of the plugin is now at `placement`.
    pub(super) fn place(&mut self, name: &str, placement: Placement, at: Now) {
        let surface = surface(name);
        let placed = self.broker.place(self.agents, &surface, placement, at);
        assert_eq!(placed, Ok(()), "{name}");
        if placement == Placement::Closed {
            self.screens.remove(&surface);
        }
    }

    /// The person did `what` in the surface `name`, just now.
    pub(super) fn does(&mut self, name: &str, what: UiHappened, at: Now) {
        self.did(name, what, 0, at);
    }

    /// The person did `what` in the surface `name`, `ago_ms` ago, on what the interface shows.
    pub(super) fn did(&mut self, name: &str, what: UiHappened, ago_ms: u64, at: Now) {
        let screen = self.screens.get(&surface(name)).cloned();
        let screen = screen.unwrap_or_else(|| self.file());
        self.did_on(&screen, name, what, ago_ms, at);
    }

    /// As [`Desk::did`], on `screen`.
    pub(super) fn did_on(
        &mut self,
        screen: &Screen,
        name: &str,
        what: UiHappened,
        ago_ms: u64,
        at: Now,
    ) {
        self.acts += 1;
        let act = screen.act(&what, self.acts, ago_ms);
        let event = UiEvent {
            surface: surface(name),
            what,
            dropped: 0,
        };
        self.broker.happened(self.agents, event, act, at);
    }

    /// The panel `agents` in view, and the plugin's instance, which was told so.
    pub(super) fn in_view(&mut self) -> Guest {
        self.place("agents", Placement::Shown, now());
        let guest = Guest::start(&mut self.broker, self.agents);
        let events = self.takes(&guest, now());
        assert_eq!(events, [told("agents", visible(true), 0)]);
        guest
    }

    /// As [`Desk::in_view`], with [`board`] drawn there and taken by the interface.
    pub(super) fn drawn(&mut self) -> Guest {
        let mut guest = self.in_view();
        let drawn = self.ask(&mut guest, draw("agents", ""), now());
        assert_eq!(drawn, Ok(json!(null)));
        assert_eq!(names(&self.changes(now())), ["tree agents"]);
        guest
    }

    /// Sends a request of `guest` at `at` and takes its answer, the one frame that waits.
    pub(super) fn ask(
        &mut self,
        guest: &mut Guest,
        call: MethodCall,
        at: Now,
    ) -> Result<Value, ReplyError> {
        let (events, answer) = self.ask_past(guest, call, at);
        assert_eq!(events, [], "before the answer");
        answer
    }

    /// As [`Desk::ask`], with the events of its surfaces that waited before the answer.
    pub(super) fn ask_past(
        &mut self,
        guest: &mut Guest,
        call: MethodCall,
        at: Now,
    ) -> (Vec<Told>, Result<Value, ReplyError>) {
        let id = guest.request_at(&mut self.broker, call, at);
        let mut events = Vec::new();
        loop {
            match guest.next(&mut self.broker, at) {
                Some(ToGuest::Event(Event::Ui(event))) => {
                    events.push(told(event.surface.as_str(), event.what, event.dropped));
                }
                Some(ToGuest::Reply { id: got, outcome }) if got == id => {
                    return (events, outcome.map(|value| value.value().clone()));
                }
                other => panic!("not the answer to {id:?}: {other:?}"),
            }
        }
    }

    /// As [`Desk::ask`] just now, for `ui.render` of `view` as it is written: one the contract
    /// refuses is no tree.
    pub(super) fn draw_as_written(
        &mut self,
        guest: &mut Guest,
        name: &str,
        view: &Value,
    ) -> Result<Value, ReplyError> {
        let id = self.sends_as_written(guest, name, view);
        match guest.next(&mut self.broker, now()) {
            Some(ToGuest::Reply { id: got, outcome }) if got.get() == id => {
                outcome.map(|value| value.value().clone())
            }
            other => panic!("not the answer to {id}: {other:?}"),
        }
    }

    /// The request of [`Desk::draw_as_written`], without its answer: its id.
    pub(super) fn sends_as_written(&mut self, guest: &mut Guest, name: &str, view: &Value) -> u64 {
        guest.next += 1;
        let params = json!({"surface": name, "tree": view});
        let id = guest.next;
        let frame = json!({"type": "request", "id": id, "method": "ui.render", "params": params});
        let read = guest.raw(&mut self.broker, &frame.to_string());
        assert_eq!(read, Dispatched::Read);
        id
    }

    /// The next event of its surfaces, which `guest` takes at `at`.
    pub(super) fn takes_one(&mut self, guest: &Guest, at: Now) -> Option<Told> {
        match guest.next(&mut self.broker, at)? {
            ToGuest::Event(Event::Ui(event)) => {
                Some(told(event.surface.as_str(), event.what, event.dropped))
            }
            other => panic!("not an event of a surface: {other:?}"),
        }
    }

    /// Every event of its surfaces that waits for `guest` at `at`.
    pub(super) fn takes(&mut self, guest: &Guest, at: Now) -> Vec<Told> {
        std::iter::from_fn(|| self.takes_one(guest, at)).collect()
    }

    /// What the interface takes at `at`, and shows from then on. It answers for each area that the
    /// host closed; the status item has no place.
    pub(super) fn changes(&mut self, at: Now) -> Vec<InterfaceChange> {
        let changes = self.broker.interface_changes(at);
        for change in &changes {
            match change {
                InterfaceChange::Cleared {
                    installation,
                    edition,
                } => {
                    if let Some(edition) = edition {
                        self.editions.insert(*installation, *edition);
                    }
                    if *installation == self.agents {
                        self.screens.clear();
                    }
                }
                InterfaceChange::Closed {
                    installation,
                    surface,
                    kind,
                } => {
                    if *kind == Capability::StatusItem {
                        continue;
                    }
                    if *installation == self.agents {
                        self.screens.remove(surface);
                    }
                    let broker = &mut self.broker;
                    let answer = broker.place(*installation, surface, Placement::Closed, at);
                    assert_eq!(answer, Ok(()), "{surface:?}");
                }
                InterfaceChange::Tree {
                    installation,
                    surface,
                    tree,
                    run,
                    ..
                } if *installation == self.agents => {
                    let screen = Screen {
                        tree: Arc::clone(tree),
                        run: Some(*run),
                        edition: self.editions[installation],
                    };
                    self.screens.insert(surface.clone(), screen);
                }
                _ => {}
            }
        }
        changes
    }
}

/// Which changes these are, each with its surface or source: `tree agents`, `cleared`.
pub(super) fn names(changes: &[InterfaceChange]) -> Vec<String> {
    let name = |change: &InterfaceChange| match change {
        InterfaceChange::Cleared { .. } => "cleared".to_owned(),
        InterfaceChange::Closed { surface, .. } => format!("closed {}", surface.as_str()),
        InterfaceChange::Show { surface, .. } => format!("show {}", surface.as_str()),
        InterfaceChange::Tree { surface, .. } => format!("tree {}", surface.as_str()),
        InterfaceChange::Values { source, .. } => format!("values {}", source.as_str()),
        InterfaceChange::Focus {
            surface, target, ..
        } => format!("focus {} {}", surface.as_str(), target.key().as_str()),
    };
    changes.iter().map(name).collect()
}
