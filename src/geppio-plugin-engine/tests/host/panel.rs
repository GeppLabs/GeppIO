//! A plugin that draws, from the module its author writes to what the interface is told, which is
//! the test: its widget comes into view and it draws there, what the person does comes to its
//! handler, and nothing that they typed is in its log.

use geppio_plugin_api::protocol::{SourceValue, UiEvent, UiHappened, UiValue, UiValues};
use geppio_plugin_api::view::{Data, NodeKey, Target};
use geppio_plugin_api::{Capability, FieldName, SurfaceName, Texts, Tree};
use geppio_plugin_host::broker::{Act, Edition, InstanceId, InterfaceChange, Placement};

use super::*;

/// The widget of `plugins/panel-form`, and what the person writes in its field: one word, as the
/// name of an error is.
const FORM: &str = "form";
const SECRET: &str = "opensesame";

/// The interface over that plugin.
struct Interface {
    lab: Lab,
    id: InstallationId,
    edition: Edition,
    /// The last tree of the widget, and the run that drew it.
    drawn: Option<(Arc<Tree>, InstanceId)>,
    /// How many things the person did.
    count: u64,
}

fn form() -> SurfaceName {
    SurfaceName::parse(FORM).expect("a surface")
}

fn key(key: &str) -> NodeKey {
    NodeKey::parse(key).expect("a key")
}

fn node(name: &str) -> Target {
    Target::node(key(name))
}

fn text(text: &str) -> Data {
    Data::new(text).expect("it is short")
}

impl Interface {
    /// The plugin is installed with its texts and may have its widget; it does not run. Its code is
    /// `code`, or its own.
    fn new(code: Option<&'static str>) -> Interface {
        let mut plugin = plugin!("panel-form");
        plugin.code = code.map_or(plugin.code, str::as_bytes);
        let texts = Texts::parse(
            include_bytes!("../plugins/panel-form/texts/en.json"),
            Some(include_bytes!("../plugins/panel-form/texts/pt-br.json")),
        );
        let mut lab = Lab::new();
        let id = lab.install(plugin);
        let mut control = lab.host.control();
        let edition = control.edition(id).expect("it is installed");
        let texts = Arc::new(texts.expect("its text tables"));
        control.set_texts(id, edition, texts).expect("they are its");
        let give = Give::Capability {
            capability: Capability::Widget,
            scope: None,
            lifetime: Lifetime::UntilRevoked,
        };
        control.give(id, give).expect("it is allowed");
        control.interface_changes();
        Interface {
            lab,
            id,
            edition,
            drawn: None,
            count: 0,
        }
    }

    /// What the interface is told once the plugin did all that it does now.
    fn told(&mut self) -> Vec<InterfaceChange> {
        self.lab.drain();
        let changes = self.lab.host.control().interface_changes();
        for change in &changes {
            if let InterfaceChange::Tree { tree, run, .. } = change {
                self.drawn = Some((Arc::clone(tree), *run));
            }
        }
        changes
    }

    /// The widget is at `placement` now; what the interface is told.
    fn places(&mut self, placement: Placement) -> Vec<InterfaceChange> {
        let mut control = self.lab.host.control();
        let placed = control.place(self.id, &form(), placement);
        placed.expect("it may be there");
        self.told()
    }

    /// The person did `what` in what the widget shows; what the interface is told.
    fn does(&mut self, what: UiHappened) -> Vec<InterfaceChange> {
        self.acts(what);
        self.told()
    }

    /// The same, before the plugin hears of it.
    fn acts(&mut self, what: UiHappened) {
        self.count += 1;
        let (tree, run) = self.drawn.as_ref().expect("the widget shows something");
        let act = Act {
            number: self.count,
            ago_ms: 0,
            seen: what.seen_in(tree),
            run: Some(*run),
            edition: self.edition,
        };
        let event = UiEvent {
            surface: form(),
            what,
            dropped: 0,
        };
        self.lab.host.control().happened(self.id, event, act);
    }

    /// The person wrote [`SECRET`] in the field.
    fn writes(&mut self) -> Vec<InterfaceChange> {
        self.does(UiHappened::Change {
            target: node("note"),
            value: UiValue::Text(text(SECRET)),
        })
    }

    /// The change that sets the text of the widget to `says`.
    fn said(&self, says: &str) -> InterfaceChange {
        let field = FieldName::parse("said").expect("a field");
        InterfaceChange::Values {
            installation: self.id,
            source: Name::parse(FORM).expect("a source"),
            values: UiValues::from([(field, SourceValue::text(says))]),
        }
    }
}

/// What `told` draws in the widget: the one tree there is in it.
#[expect(clippy::panic, reason = "a test helper fails the test it runs")]
fn tree(told: &[InterfaceChange]) -> &Tree {
    let [InterfaceChange::Tree { surface, tree, .. }] = told else {
        panic!("{told:?}");
    };
    assert_eq!(*surface, form());
    tree
}

/// The way of a plugin that draws, whole: it starts because its widget comes into view, draws all
/// of it once, and answers each act with the value that changed and with the focus where the person
/// goes on.
#[test]
fn a_plugin_draws_and_hears_what_the_person_did() {
    on_host_thread(|| {
        let mut interface = Interface::new(None);
        assert_eq!(interface.lab.host.broker().instance_of(interface.id), None);
        let told = interface.places(Placement::Shown);
        let last = Target::row_of(key("rows"), key("row-499"));
        for shown in [node("note"), node("say"), last.clone()] {
            assert!(tree(&told).find(&shown).is_some(), "{shown:?}");
        }

        assert_eq!(interface.writes(), [], "it only keeps that");
        let say = UiHappened::Activate {
            target: Some(node("say")),
        };
        let told = interface.does(say);
        let [said, focus] = told.as_slice() else {
            panic!("{told:?}");
        };
        assert_eq!(*said, interface.said(SECRET));
        assert!(
            matches!(focus, InterfaceChange::Focus { surface, target, act: 2, .. }
                if *surface == form() && *target == node("note")),
            "{focus:?}"
        );

        let sent = UiHappened::Submit {
            target: node("note"),
            value: text("another"),
        };
        assert_eq!(interface.does(sent), [interface.said("another")]);
        let row = UiHappened::Activate { target: Some(last) };
        assert_eq!(interface.does(row), [interface.said("row-499")]);

        // Out of view nothing is drawn, and what comes into view again has all of it once more.
        assert_eq!(interface.places(Placement::Hidden), []);
        let told = interface.places(Placement::Shown);
        assert!(tree(&told).find(&node("rows")).is_some());

        assert_eq!(interface.lab.lines(interface.id), [""; 0]);
        assert_eq!(interface.lab.ends(interface.id), []);
    });
}

/// A request that had to wait goes out as the answers to those before it come, which were made for
/// another act. It is judged by its own, and the focus moves for that one.
#[test]
fn a_focus_that_waited_is_for_the_act_it_was_asked_in() {
    on_host_thread(|| {
        let mut interface = Interface::new(Some(
            r#"geppio.ui.on("form", (event) => {
              if (event.event === "visible") {
                geppio.ui.render("form", { kind: "textField", key: "note",
                  label: { text: "form.note" } });
              } else if (event.event === "change") {
                // As many as may be unanswered.
                for (let i = 0; i < 16; i++) geppio.ui.values("form", { said: "" + i });
              } else if (event.event === "submit") {
                geppio.ui.focus("form", { key: "note" });
              }
            });"#,
        ));
        interface.places(Placement::Shown);
        for what in [
            UiHappened::Change {
                target: node("note"),
                value: UiValue::Text(text("a")),
            },
            UiHappened::Submit {
                target: node("note"),
                value: text("a"),
            },
        ] {
            interface.acts(what);
        }
        let told = interface.told();
        let [said, focus] = told.as_slice() else {
            panic!("{told:?}");
        };
        assert_eq!(*said, interface.said("15"));
        assert!(
            matches!(focus, InterfaceChange::Focus { act: 2, .. }),
            "{focus:?}"
        );
    });
}

/// A handler that fails ends nothing: its author reads which one and with what error, and not what
/// the person wrote, which the error quotes, or a record that is thrown in the place of one.
#[test]
fn a_handler_that_fails_writes_nothing_that_the_person_typed() {
    on_host_thread(|| {
        let mut interface = Interface::new(Some(
            r#"let failed = 0;
            geppio.ui.on("form", async (event) => {
              if (event.event === "visible") {
                await geppio.ui.render("form", { kind: "textField", key: "note",
                  label: { text: "form.note" } });
              } else if (event.event === "change") {
                await geppio.ui.values("form", { said: event.value });
                if (failed++ > 0) throw { name: event.value };
                throw new RangeError("No such note: " + event.value);
              }
            });"#,
        ));
        interface.places(Placement::Shown);
        assert_eq!(interface.writes(), [interface.said(SECRET)]);
        assert_eq!(interface.writes(), [], "it says the same");
        let lines = interface.lab.lines(interface.id);
        assert_eq!(
            lines,
            ["RangeError", "Error"]
                .map(|name| format!("The handler of change in form failed: {name}"))
        );
        assert_eq!(interface.lab.ends(interface.id), []);
    });
}

/// Each of its two handlers sends 24 pieces, one letter each, to the field that the person wrote,
/// and waits for no answer: eight more than may be unanswered, from one handler alone.
const SENDS: &str = r#"
const there = {};
const sends = async (letter, field) => {
  const pieces = Array.from({ length: 24 }, () => {
    const at = there[field] ?? 0;
    there[field] = at + 1;
    return geppio.ui.append("form", field, at, letter).then(() => 0, () => 1);
  });
  const refused = (await Promise.all(pieces)).reduce((sum, one) => sum + one);
  geppio.log.info(`${letter}: ${refused} refused`);
};
geppio.ui.on("form", (event) => {
  if (event.event === "visible") {
    geppio.ui.render("form", { kind: "textField", key: "note", label: { text: "form.note" } });
  } else if (event.event === "change") {
    sends("a", event.value);
  } else if (event.event === "submit") {
    sends("b", event.value);
  }
});"#;

/// What waits goes out by turns, that of each handler in its order. So two handlers with a field
/// each have both texts whole. In one field the pieces of the second come before the last of the
/// first: each is refused, which its handler hears, and the text of the first is whole.
#[test]
fn pieces_of_two_handlers_come_in_the_order_of_each() {
    on_host_thread(|| {
        let (a, b) = ("a".repeat(24), "b".repeat(24));
        let both = [("said", a.as_str()), ("other", b.as_str())];
        for (field, refused, expected) in [("other", 0, &both[..]), ("said", 24, &both[..1])] {
            let mut interface = Interface::new(Some(SENDS));
            interface.places(Placement::Shown);
            let target = node("note");
            interface.acts(UiHappened::Change {
                target: target.clone(),
                value: UiValue::Text(text("said")),
            });
            interface.acts(UiHappened::Submit {
                target,
                value: text(field),
            });
            let values = expected.iter().map(|(field, text)| {
                let field = FieldName::parse(field).expect("a field");
                (field, SourceValue::text(text))
            });
            let expected = InterfaceChange::Values {
                installation: interface.id,
                source: Name::parse(FORM).expect("a source"),
                values: values.collect::<UiValues>(),
            };
            assert_eq!(interface.told(), [expected], "{field}");
            let lines = interface.lab.lines(interface.id).into_iter();
            let lines: Vec<String> = lines.filter(|line| line.ends_with("refused")).collect();
            let of_b = format!("b: {refused} refused");
            assert_eq!(lines, ["a: 0 refused", &of_b]);
            assert_eq!(interface.lab.ends(interface.id), []);
        }
    });
}
