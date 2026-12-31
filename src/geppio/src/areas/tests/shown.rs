//! A plugin's widget in the application's own window: in the catalog, in the layout, in Edit, and
//! what becomes of it with its plugin. The host is turned by the test, and the window follows it by
//! its own task.

use geppio_app_core::contributor;
use geppio_app_core::surfaces;
use geppio_core::workbench::model::UserBar;
use geppio_core::workbench::product;
use geppio_plugin_host::Control;
use geppio_plugin_host::broker::DataChoice;
use geppio_plugin_host::runtime::Breach;
use geppio_plugin_host::testing::Script;
use gpui::{Bounds, Modifiers, Pixels, Point, WindowVisibility, point};

use super::*;
use crate::app_host::SWITCH_DEFER_MS;
use crate::identity::kebab;
use crate::plugins_start::{self, Had};
use crate::testkit::{self, Profile};
use crate::workbench::Workbench;

mod asked;
mod edited;
mod timed;
mod why;

/// The widget that the tests place, of the first plugin.
const WIDGET: &str = "one";
/// What the first widget of a plugin that the window had in a frame says in the place of its area.
const NOTICE: &str = "plugin-notice-1";

/// The window, over a data folder of its own, and the host of its plugins.
struct Desk {
    app: ViewTest<Workbench>,
    plugins: Plugins,
    /// None once the plugins' thread is over.
    host: Option<ByHand<Counted<MemoryRuntime>, MemoryDisk>>,
    clock: ManualClock,
    ran: Arc<Counts>,
    views: Views,
    /// The data folder, when nothing else has it. Without one the layout is not saved, and Edit goes
    /// on.
    _folder: Option<Profile>,
}

/// What the plugins of these tests draw: the text "Drawn" as `drawn`, and a button.
fn drawn() -> Value {
    column(&[text("drawn", "Drawn"), control("button", "send")])
}

/// A plugin that draws that in what comes into view.
fn draws() -> Script {
    let own = drawn();
    answering(move |event, guest| {
        if event.what == (UiHappened::Visible { shown: true }) {
            guest.request(render(event.surface.as_str(), &own));
        }
    })()
}

/// A plugin that draws that in what comes into view, and fails with each press.
fn fails() -> Script {
    let own = drawn();
    answering(move |event, guest| match &event.what {
        UiHappened::Visible { shown: true } => {
            guest.request(render(event.surface.as_str(), &own));
        }
        UiHappened::Activate { .. } => guest.breach(Breach::Trap),
        _ => {}
    })()
}

/// The plugins of the tests as GeppIO has them when it opens, each `enabled` or not.
fn had(enabled: bool) -> Had {
    let all = (0..PLUGINS.len()).map(|n| Installed {
        enabled,
        ..installed(n, "1.0.0")
    });
    plugins_start::tests::had(all.collect())
}

/// The type that the layout has for `widget`.
fn type_of(widget: &str) -> String {
    let plugin = installed(owner(widget), "1.0.0");
    let own = contributor::Owner::of(&plugin.installation);
    let any = product::types()[0].clone();
    let widget = surfaces::Widget::of_plugin(own, &surface(widget), any);
    widget.type_id().to_owned()
}

/// The tile of `widget` in the catalog.
fn tile(widget: &str) -> String {
    format!("catalog-tile-{}", kebab(&type_of(widget)))
}

/// What the file of the layout in `profile` holds.
fn layout(profile: &Profile) -> Vec<u8> {
    std::fs::read(profile.0.join("workbench.json")).expect("the layout was saved")
}

impl Desk {
    fn new(cx: &mut TestAppContext, profile: &Profile) -> Desk {
        Desk::with(cx, profile, |_| {})
    }

    /// The same over a folder that is of this window alone, after `set_up` gave the plugins other
    /// scripts.
    fn alone(cx: &mut TestAppContext, set_up: impl FnOnce(&MemoryRuntime)) -> Desk {
        let folder = Profile::create();
        let mut desk = Desk::with(cx, &folder, set_up);
        desk._folder = Some(folder);
        desk
    }

    fn with(
        cx: &mut TestAppContext,
        profile: &Profile,
        set_up: impl FnOnce(&MemoryRuntime),
    ) -> Desk {
        let mut app = testkit::open_with_profile(cx, profile);
        let plugins = app.read(|wb, _| wb.plugins.held.thread.clone());
        let clock = ManualClock::new(now());
        let runtime = MemoryRuntime::with_clock(clock.clone());
        for (name, _) in PLUGINS {
            runtime.script(name, draws);
        }
        set_up(&runtime);
        let (host, ran) = hosted(&plugins, runtime, &clock);
        let file = Arc::new(tree(&view_file()));
        let views: Views = Arc::new(Mutex::new(Folder {
            files: BTreeMap::from([(at(WIDGET), file)]),
            ..Folder::default()
        }));
        app.update(|wb, window, cx| {
            wb.plugins.known = Known::of(&had(true));
            wb.show_plugins(reads(&views), window, cx);
            wb.follow_plugins(window, cx);
        });
        let mut desk = Desk {
            app,
            plugins,
            host: Some(host),
            clock,
            ran,
            views,
            _folder: None,
        };
        desk.follow();
        desk
    }

    /// The host does all that it has to do, and the window follows it.
    fn follow(&mut self) {
        for _ in 0..6 {
            if let Some(host) = &mut self.host {
                host.settle();
            }
            self.app.advance(Duration::from_millis(16));
        }
    }

    /// Time passes for the plugins.
    fn pass(&mut self, ms: u64) {
        self.clock.pass(ms, 0);
        self.follow();
    }

    /// What the person decides about the plugins.
    fn control(&mut self) -> Control<'_, MemoryDisk> {
        let host = self.host.as_mut().expect("the thread is not over");
        host.host().control()
    }

    /// The plugins' thread is over.
    fn ends(&mut self) {
        let host = self.host.take().expect("the thread is not over");
        host.end(Over::Ended);
        self.follow();
    }

    /// Whether the catalog has `widget`, open or not.
    fn listed(&self, widget: &str) -> bool {
        let type_id = type_of(widget);
        self.app
            .read(|wb, _| wb.session.registry().contributed(&type_id).is_some())
    }

    /// Edits the layout, and puts [`WIDGET`] in Main.
    fn places(&mut self) {
        self.places_in("main");
    }

    /// The same in `area`.
    fn places_in(&mut self, area: &str) {
        self.app.click("edit-layout");
        self.puts(WIDGET, area);
    }

    /// Puts `widget` in `area` from the catalog, while the layout is edited.
    fn puts(&mut self, widget: &str, area: &str) {
        self.app.click(&tile(widget));
        self.app.click(&format!("catalog-place-{area}"));
        self.follow();
    }

    /// [`WIDGET`] is in Main, and the layout is saved.
    fn placed(&mut self) {
        self.places();
        self.app.click("edit-conclude");
        self.follow();
    }

    fn areas<T>(&self, read: impl FnOnce(&Areas) -> T) -> T {
        self.app.read(|wb, cx| {
            let areas = wb.plugins.areas.as_ref().expect("it shows plugins");
            read(areas.read(cx))
        })
    }

    /// The id that the node `key` of [`WIDGET`] has on screen; `None` while it has no area.
    fn node(&self, key: &str) -> Option<String> {
        let (of, surface) = at(WIDGET);
        self.areas(|areas| {
            let area = areas.owners.get(&of)?.areas.get(&surface)?;
            Some(format!("{}-{key}", area.id))
        })
    }

    /// Whether the node `key` of [`WIDGET`] is on screen.
    fn shows(&mut self, key: &str) -> bool {
        self.app.update(|_, window, _| window.refresh());
        let node = self.node(key);
        node.is_some_and(|node| self.app.exists(&node))
    }

    /// Where the host was told that [`WIDGET`] is.
    fn told(&self) -> Placement {
        self.told_of(WIDGET)
    }

    /// The same of `widget`.
    fn told_of(&self, widget: &str) -> Placement {
        self.placement(widget, |area| area.told)
    }

    /// Where the window has [`WIDGET`], which the host may not have heard yet.
    fn wanted(&self) -> Placement {
        self.placement(WIDGET, |area| area.wanted)
    }

    fn placement(&self, widget: &str, of_area: impl FnOnce(&Area) -> Placement) -> Placement {
        let (of, surface) = at(widget);
        self.areas(|areas| {
            let own = areas.owners.get(&of);
            let area = own.and_then(|own| own.areas.get(&surface));
            area.map_or(Placement::Closed, of_area)
        })
    }

    /// How many messages the window sent.
    fn said(&self) -> usize {
        self.areas(|areas| areas.speaker.said)
    }

    /// The person presses the node `key` of [`WIDGET`], whatever is over it.
    fn click(&mut self, key: &str) {
        assert!(self.shows(key), "{key}");
        let node = self.node(key).expect("it is on screen");
        self.app.click(&node);
        self.follow();
    }

    /// The person presses the button of `widget`.
    fn presses(&mut self, widget: &str) {
        let (of, surface) = at(widget);
        let button = self.areas(|areas| {
            let area = &areas.owners[&of].areas[&surface];
            format!("{}-send", area.id)
        });
        self.app.click(&button);
        self.follow();
    }

    /// The plugin of `widget`, which [`fails`], does so until it is suspended.
    fn stops_working(&mut self, widget: &str) {
        for failure in 1..=3 {
            if failure > 1 {
                self.pass(60_000);
            }
            self.presses(widget);
        }
    }

    /// Whether the keyboard is in the frame of `widget`.
    fn is_in(&mut self, widget: &str) -> bool {
        self.app.update(|wb, window, cx| {
            let around = wb.plugins.around(&at(widget), cx);
            around.focus.contains_focused(window, cx)
        })
    }

    /// While the layout is edited, the person makes the bar `own` with the widgets of the types
    /// `members`, which is in use from then on.
    fn makes_bar(&mut self, own: &str, members: Vec<String>) {
        let bar = UserBar {
            id: format!("bar:{own}"),
            name: own.into(),
            user_named: true,
            icon: "widgets".into(),
            archived: false,
            members,
            positions: Default::default(),
        };
        self.app.update(|wb, _, cx| {
            let store = &mut wb.store.waited();
            let saved = wb.session.save_bar(&bar, &wb.ports.surfaces, store);
            saved.expect("the bar in the draft");
            cx.notify();
        });
    }

    /// The view that [`WIDGET`] has in the layout, as the ids on screen name it.
    fn view(&self) -> String {
        self.view_of(WIDGET)
    }

    /// The same of `widget`.
    fn view_of(&self, widget: &str) -> String {
        let type_id = type_of(widget);
        self.app.read(|wb, _| {
            let mut views = wb.session.draft().organization.views.iter();
            let own = views.find(|view| view.type_id == type_id);
            kebab(&own.expect("it has a place").id)
        })
    }

    /// Where the frame of [`WIDGET`] is.
    fn frame(&mut self) -> Bounds<Pixels> {
        let view = self.view();
        self.app.bounds(&format!("frame-{view}"))
    }

    /// The person holds the middle of `id`, whose place is given.
    fn holds(&mut self, id: &str) -> Point<Pixels> {
        let at = self.app.bounds(id).center();
        self.app.hover(id);
        let (left, none) = (MouseButton::Left, Modifiers::none());
        self.app.cx().simulate_mouse_down(at, left, none);
        self.app.settle();
        at
    }

    /// The person moves what they hold to `at`.
    fn drags_to(&mut self, at: Point<Pixels>) {
        let (held, none) = (Some(MouseButton::Left), Modifiers::none());
        self.app.cx().simulate_mouse_move(at, held, none);
        self.app.advance(Duration::from_secs(1));
    }

    /// The person lets go of what they hold, at `at`, after they gave up the drag.
    fn gives_up(&mut self, at: Point<Pixels>) {
        self.app.press("escape");
        let (left, none) = (MouseButton::Left, Modifiers::none());
        self.app.cx().simulate_mouse_up(at, left, none);
        self.app.advance(Duration::from_secs(1));
    }

    /// What the place of [`WIDGET`] says of its plugin; `None` while the plugin's area is there.
    fn reason(&mut self) -> Option<String> {
        self.app.update(|_, window, _| window.refresh());
        self.seen()
    }

    /// What the element `id` says in the last frame.
    fn says(&mut self, id: &str) -> Option<String> {
        let mut all = self.app.elements().into_iter();
        let own = all.find(|own| own.id == id)?;
        own.name.map(|name| name.to_string())
    }

    /// What the place of [`WIDGET`] says of its plugin in the last frame, which nothing here has
    /// drawn: whoever changed it did.
    fn seen(&mut self) -> Option<String> {
        let missing = format!("missing-plugin-{}", self.view());
        let all = self.app.elements().into_iter();
        let mut says = all.filter(|own| own.id == missing.as_str() || own.id == NOTICE);
        let own = says.next()?;
        assert!(says.next().is_none(), "one place says one thing");
        own.name.map(|name| name.to_string())
    }

    /// The plugin of [`WIDGET`] is another version from now on, whose manifest is that of the first
    /// after `change`.
    fn updates(&mut self, change: impl FnOnce(&mut Value)) {
        let n = owner(WIDGET);
        let plugin = installed(n, "2.0.0");
        let text = plugin.manifest.canonical_json();
        let mut manifest: Value = serde_json::from_str(&text).expect("it is JSON");
        change(&mut manifest);
        let manifest = manifest::parse(manifest.to_string().as_bytes());
        let manifest = manifest.expect("a manifest of the tests");
        folder(&self.views).manifests.insert(n, manifest.clone());
        let (of, code) = (plugin.installation.id(), plugin.code);
        let updated = self
            .control()
            .update(of, plugin.installation, manifest, code);
        assert!(updated.is_ok(), "{updated:?}");
        self.follow();
    }
}

#[gpui::test]
fn a_plugin_widget_appears_in_the_catalog_without_starting_the_plugin(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.app.click("edit-layout");
    for (_, widgets) in PLUGINS {
        for widget in widgets {
            assert!(desk.app.exists(&tile(widget)), "{widget}");
        }
    }
    desk.follow();
    assert_eq!(desk.ran.starts(), 0);
}

/// To try a place runs nothing: the widget shows its plugin's view file until Edit ends, and what is
/// done there goes nowhere. The plugin starts as the widget comes into view.
#[gpui::test]
fn a_widget_placed_in_edit_shows_its_view_file_and_starts_nothing(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.places();
    assert!(desk.shows("file"));
    assert_eq!(desk.told(), Placement::Hidden);
    desk.click("send");
    assert_eq!(desk.ran.starts(), 0, "Edit has the widget, and the press");
    desk.app.click("edit-conclude");
    desk.follow();
    assert_eq!((desk.told(), desk.ran.starts()), (Placement::Shown, 1));
    assert!(desk.shows("drawn") && !desk.shows("file"));
}

/// One that was in view goes on in Edit, and takes no act there.
#[gpui::test]
fn a_widget_in_view_goes_on_while_the_layout_is_edited(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    desk.app.click("edit-layout");
    desk.follow();
    assert_eq!(desk.told(), Placement::Kept);
    assert!(desk.shows("drawn"));
    let said = desk.said();
    desk.click("send");
    assert_eq!(desk.said(), said, "nothing went to the plugin");
    desk.app.click("edit-cancel");
    desk.follow();
    let said = desk.said();
    desk.click("send");
    assert_eq!(desk.said(), said + 1);
}

/// What the area itself lets through while it is locked is stopped before the plugins' thread too.
#[gpui::test]
fn nothing_goes_from_a_locked_area_but_the_word_that_was_begun(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    let did = |desk: &mut Desk, what: UiHappened| {
        let key = at(WIDGET);
        let before = desk.said();
        desk.app.update(|wb, _, cx| {
            let areas = wb.plugins.areas.clone().expect("it shows plugins");
            areas.update(cx, |areas, cx| {
                let owner = &areas.owners[&key.0];
                let edition = owner.edition.expect("it is installed");
                let latest = owner.areas[&key.1].latest.as_ref();
                let run = latest.expect("the plugin drew").run.number;
                let seen = geppio_plugin_ui::Seen {
                    kind: geppio_plugin_api::view::kind::Kind::Button,
                    revision: None,
                    run,
                };
                let happened = geppio_plugin_ui::Happened { what, act: 1, seen };
                areas.happened(&key, edition, &happened, cx);
            });
        });
        desk.said() - before
    };
    assert_eq!(did(&mut desk, pressed("send")), 1);
    desk.app.click("edit-layout");
    desk.follow();
    assert_eq!(did(&mut desk, pressed("send")), 0);
    assert_eq!(did(&mut desk, typed("send", "begun")), 1);
}

#[gpui::test]
fn a_plugin_widget_keeps_its_place_after_a_restart(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let place = {
        let mut desk = Desk::new(cx, &profile);
        desk.placed();
        desk.frame()
    };
    let mut desk = Desk::new(cx, &profile);
    assert_eq!(desk.frame(), place);
    assert!(desk.shows("drawn"), "it starts as the window shows it");
    assert_eq!(desk.ran.starts(), 1);
}

/// What the person sees in the place of the widget is one thing, and the file of the layout
/// another: nothing that becomes of a plugin writes it.
#[gpui::test]
fn the_layout_keeps_its_bytes_whatever_becomes_of_its_plugin(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut desk = Desk::new(cx, &profile);
    desk.placed();
    let (saved, place) = (layout(&profile), desk.frame());
    let of = id(owner(WIDGET));
    // What becomes of it, and whether the catalog has its widget then.
    type Step = fn(&mut Desk, InstallationId);
    let steps: [(&str, Step, bool); 10] = [
        (
            "stopped",
            |desk, of| desk.control().stop(of).expect("it is there"),
            true,
        ),
        (
            "paused",
            |desk, of| desk.control().pause(of).expect("it is there"),
            true,
        ),
        (
            "turned off",
            |desk, of| desk.control().disable(of).expect("it is there"),
            false,
        ),
        (
            "turned on",
            |desk, of| desk.control().resume(of).expect("it is there"),
            true,
        ),
        (
            "not allowed",
            |desk, of| {
                let subject = Subject::Capability(Capability::Widget);
                let gone = desk.control().revoke(of, &subject);
                gone.expect("it was given");
            },
            false,
        ),
        (
            "allowed again",
            |desk, of| {
                let given = desk.control().give(of, give());
                given.expect("it declares it");
            },
            true,
        ),
        (
            "updated with other sizes",
            |desk, _| {
                desk.updates(|manifest| {
                    let size = json!({"width": 900, "height": 700});
                    let own = &mut manifest["contributes"]["widgets"][0]["sizes"];
                    *own = json!({"min": size, "default": size});
                });
            },
            true,
        ),
        (
            "updated without the widget",
            |desk, _| {
                desk.updates(|manifest| {
                    let widgets = manifest["contributes"]["widgets"].as_array_mut();
                    widgets.expect("a list").remove(0);
                });
            },
            false,
        ),
        ("updated with it", |desk, _| desk.updates(|_| {}), true),
        (
            "not installed",
            |desk, of| {
                let gone = desk.control().uninstall(of, DataChoice::Keep);
                gone.expect("it was there");
            },
            false,
        ),
    ];
    for (step, does, there) in steps {
        does(&mut desk, of);
        desk.follow();
        assert_eq!(desk.listed(WIDGET), there, "{step}");
        assert_eq!(desk.frame(), place, "{step}");
        assert_eq!(layout(&profile), saved, "{step}");
    }
}

/// The plugins' thread is over: every widget stays in the catalog and in its place, and shows
/// nothing that answers.
#[gpui::test]
fn the_widgets_stay_when_the_plugins_thread_is_over(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut desk = Desk::new(cx, &profile);
    desk.placed();
    let (saved, place) = (layout(&profile), desk.frame());
    desk.ends();
    assert!(!desk.plugins.running());
    assert!(desk.listed(WIDGET));
    assert!(!desk.shows("drawn") && !desk.shows("send"));
    assert_eq!((layout(&profile), desk.frame()), (saved, place));
}

/// By a failure of its plugin a widget neither comes nor goes: it keeps what was drawn last, until
/// so many of them suspend the plugin.
#[gpui::test]
fn a_failed_plugin_keeps_its_widget_and_its_place(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, fails));
    desk.placed();
    let place = desk.frame();
    for failure in 1..=2 {
        desk.click("send");
        assert!(desk.listed(WIDGET) && desk.shows("drawn"), "{failure}");
        assert_eq!(desk.frame(), place, "{failure}");
        desk.pass(60_000);
        assert!(desk.shows("drawn"), "it is there again after {failure}");
    }
    desk.click("send");
    assert!(desk.listed(WIDGET) && !desk.shows("drawn"));
    assert_eq!(desk.frame(), place);
    // It waits for the person to have it go on: nothing answers in its area.
    assert!(!desk.areas(|areas| areas.answers(&at(WIDGET))));
}

/// A plugin that is paused is not turned off: its widget is there still, and takes nothing. Its view
/// file would look as if it answered.
#[gpui::test]
fn a_paused_plugin_takes_no_act(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    let of = id(owner(WIDGET));
    desk.control().pause(of).expect("it is there");
    desk.follow();
    assert!(!desk.shows("drawn") && !desk.shows("file"));
    assert!(!desk.areas(|areas| areas.answers(&at(WIDGET))));
    desk.control().resume(of).expect("it is there");
    desk.follow();
    let said = desk.said();
    desk.click("send");
    assert_eq!(desk.said(), said + 1);
}

/// Neither what a plugin draws nor a value that it sets has the window make its registry again,
/// which would end what the person drags; its name does.
#[gpui::test]
fn a_plugin_that_runs_makes_no_list(cx: &mut TestAppContext) {
    let asks = Asks::default();
    let mut desk = Desk::alone(cx, |runtime| {
        runtime.script(FIRST, looking(&asks));
    });
    desk.placed();
    let lists = Rc::new(Cell::new(0));
    let heard = {
        let lists = Rc::clone(&lists);
        let areas = desk.app.read(|wb, _| wb.plugins.areas.clone());
        let areas = areas.expect("it shows plugins");
        desk.app.update(|_, _, cx| {
            cx.subscribe(&areas, move |_, _, _: &ListChanged, _| {
                lists.set(lists.get() + 1);
            })
        })
    };
    let draws = render(WIDGET, &column(&[text("drawn", "Drawn"), count()]));
    asks.borrow_mut().extend([counts("5"), draws]);
    desk.pass(LOOK_MS);
    assert!(desk.shows("drawn"));
    assert_eq!(lists.get(), 0);
    desk.updates(|_| {});
    assert_eq!(lists.get(), 0, "it has the same widgets");
    desk.updates(|manifest| manifest["name"]["pt-BR"] = json!("Agenda"));
    assert_eq!(lists.get(), 1);
    drop(heard);
}

/// What the person drags stays theirs: a plugin that is turned off meanwhile leaves its area at
/// once, and the catalog as soon as the drag is over.
#[gpui::test]
fn a_change_during_a_drag_waits_for_its_end(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    desk.app.click("edit-layout");
    desk.follow();
    let dragging = |desk: &Desk| desk.app.read(|wb, _| wb.dragging());
    let to = desk.holds(&tile("three")) - point(px(40.0), px(0.0));
    desk.drags_to(to);
    assert!(dragging(&desk));
    let of = id(owner(WIDGET));
    desk.control().disable(of).expect("it is there");
    desk.follow();
    assert!(!desk.shows("drawn"), "its area lets go of it at once");
    assert!(desk.listed(WIDGET) && dragging(&desk));
    desk.gives_up(to);
    assert!(!dragging(&desk) && !desk.listed(WIDGET));
}

/// A drag goes on over the areas, that of the widget which is dragged among them: it stays in its
/// frame meanwhile, and the picture that the pointer carries has none.
#[gpui::test]
fn a_drag_goes_on_over_an_area(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    desk.app.click("edit-layout");
    desk.follow();
    let view = desk.view();
    let from = desk.holds(&format!("grip-{view}"));
    let mut carried = |by: f32| {
        let to = from + point(px(by), px(by));
        desk.drags_to(to);
        let picture = format!("widget-plugin-picture-{view}");
        (desk.app.bounds(&picture).origin.y / px(1.0)).round()
    };
    let before = carried(60.0);
    assert_eq!(carried(100.0), before + 40.0);
    let drawn = desk.node("drawn").expect("it has an area");
    let all = desk.app.elements().into_iter();
    assert_eq!(all.filter(|own| own.id == drawn.as_str()).count(), 1);
    desk.gives_up(from);
}

/// That the layout is edited shows in the areas with the next frame, and so does its end: nothing
/// else needs to have the window drawn.
#[gpui::test]
fn the_lock_is_drawn_as_it_comes_and_as_it_goes(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    let mut draws = |locked: bool| {
        let areas = desk.app.read(|wb, _| wb.plugins.areas.clone());
        let areas = areas.expect("it shows plugins");
        let own = desk.areas(|areas| areas.area(&at(WIDGET)));
        let own = own.expect("it is open");
        let before = desk.app.read(|_, cx| own.drawn(cx).0);
        desk.app
            .update(|_, _, cx| areas.update(cx, |areas, cx| areas.lock(locked, cx)));
        desk.app.read(|_, cx| own.drawn(cx).0) - before
    };
    assert_eq!([true, true, false].map(&mut draws), [1, 0, 1]);
}

/// Its plugin is told of each way in which a widget goes out of view, and may sleep then.
#[gpui::test]
fn a_widget_out_of_view_is_hidden_from_its_plugin(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    assert_eq!(desk.told(), Placement::Shown);
    let switches = |desk: &mut Desk, to: &str| {
        desk.app.click(&format!("app-{to}"));
        desk.app.advance(Duration::from_millis(SWITCH_DEFER_MS));
        desk.follow();
    };
    // The window has it so at once: a minimised one draws no frame.
    let is = |desk: &mut Desk, visibility| {
        desk.app.cx().simulate_visibility_change(visibility);
        let wanted = desk.wanted();
        desk.follow();
        assert_eq!(desk.told(), wanted);
    };
    switches(&mut desk, "geppio-code");
    assert_eq!(desk.told(), Placement::Hidden);
    switches(&mut desk, "workbench");
    assert_eq!(desk.told(), Placement::Shown);
    is(&mut desk, WindowVisibility::Hidden);
    assert_eq!(desk.told(), Placement::Hidden);
    is(&mut desk, WindowVisibility::Visible);
    assert_eq!(desk.told(), Placement::Shown);
    assert_eq!(desk.ran.starts(), 1);
}

/// The keyboard has a place whatever takes away what had it: its frame while the widget is there,
/// and the window once it is not.
#[gpui::test]
fn the_focus_of_an_area_that_goes_has_a_place(cx: &mut TestAppContext) {
    // What takes it away, whether its frame stays, and whether its plugin draws there again.
    type Way = fn(&mut Desk, InstallationId);
    let ways: [(&str, Way, bool, bool); 6] = [
        (
            "stopped",
            |desk, of| desk.control().stop(of).expect("it is there"),
            true,
            false,
        ),
        ("updated", |desk, _| desk.updates(|_| {}), true, true),
        ("over", |desk, _| desk.ends(), true, false),
        (
            "paused",
            |desk, of| desk.control().pause(of).expect("it is there"),
            true,
            false,
        ),
        (
            "stopped working",
            |desk, _| {
                desk.pass(60_000);
                desk.presses(WIDGET);
                desk.pass(60_000);
                desk.presses(WIDGET);
            },
            true,
            false,
        ),
        (
            "turned off",
            |desk, of| desk.control().disable(of).expect("it is there"),
            false,
            false,
        ),
    ];
    for (way, goes, in_its_frame, again) in ways {
        // The first press is a failure of its own there.
        let mut desk = match way {
            "stopped working" => Desk::alone(cx, |runtime| runtime.script(FIRST, fails)),
            _ => Desk::alone(cx, |_| {}),
        };
        desk.placed();
        desk.click("send");
        let focused = |desk: &mut Desk| {
            desk.app.update(|wb, window, cx| {
                let around = wb.plugins.around(&at(WIDGET), cx);
                let somewhere = window.focused(cx).is_some();
                (around.focus.contains_focused(window, cx), somewhere)
            })
        };
        assert_eq!(focused(&mut desk), (true, true), "{way}");
        goes(&mut desk, id(owner(WIDGET)));
        desk.follow();
        assert_eq!(desk.shows("drawn"), again, "{way}");
        assert_eq!(focused(&mut desk), (in_its_frame, true), "{way}");
        // A key of the window works still.
        desk.app.press("f9");
        assert!(desk.app.exists("edit-layout"), "{way}");
    }
}

/// The window has nothing of plugins while it was started with none: neither areas nor tiles, and
/// its frames say nothing to anybody.
#[gpui::test]
fn with_no_plugin_nothing_changes(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let mut app = testkit::open_with_profile(cx, &profile);
    app.click("edit-layout");
    let (areas, owed) = app.read(|wb, _| (wb.plugins.areas.is_some(), wb.plugins.owes_list));
    assert!(!areas && !owed);
    let all = app.read(|wb, _| wb.surfaces.iter().count());
    assert_eq!(all, crate::surfaces::entries().count());
    assert!(!app.ids().iter().any(|id| id.contains("plugin-area")));
}
