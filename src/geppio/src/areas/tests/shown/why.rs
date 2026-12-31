//! What the place of a plugin's widget says while nothing of its plugin shows there, and the button
//! that starts a plugin again which stopped working.

use geppio_plugin_host::HostError;
use geppio_plugin_host::broker::{Run, Standing};

use super::*;
use crate::i18n::Msg;

/// The button that starts the plugin again whose place is [`NOTICE`].
const START: &str = "plugin-notice-1-start";

/// The sentence `says`, in the window's language.
fn sentence(says: Msg) -> Option<String> {
    Some(i18n::t(says).to_string())
}

impl Desk {
    /// Its plugin may have no widgets from now on.
    fn revokes(&mut self, of: InstallationId) {
        let subject = Subject::Capability(Capability::Widget);
        let gone = self.control().revoke(of, &subject);
        gone.expect("it was given");
    }

    /// And may again.
    fn gives(&mut self, of: InstallationId) {
        let given = self.control().give(of, give());
        given.expect("it declares it");
    }

    fn uninstalls(&mut self, of: InstallationId) {
        let gone = self.control().uninstall(of, DataChoice::Keep);
        gone.expect("it was there");
    }

    /// What a place says, `says`, is so in both languages, as the person changes theirs.
    fn says_it_in_both(&mut self, says: Msg, step: &str) {
        let mut read = |preference| {
            self.app.update(|_, _, cx| speaks(preference, cx));
            let read = (self.reason(), sentence(says));
            assert_eq!(read.0, read.1, "{step}");
            read.0
        };
        let (en, pt_br) = (read(Preference::En), read(Preference::PtBr));
        assert_ne!(en, pt_br, "{step}");
    }
}

/// Each thing that can become of a plugin, one after another in one window. The one sentence that
/// says "not installed" is left for the last of them.
#[gpui::test]
fn an_empty_place_says_why(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    let of = id(owner(WIDGET));
    type Step = fn(&mut Desk, InstallationId);
    let steps: [(&str, Step, Option<Msg>); 16] = [
        ("at work", |_, _| {}, None),
        (
            "paused",
            |desk, of| desk.control().pause(of).expect("it is there"),
            Some(Msg::PluginsPaused),
        ),
        (
            "paused, and not allowed",
            |desk, of| desk.revokes(of),
            Some(Msg::WidgetsPluginNotAllowed),
        ),
        (
            "paused, and allowed again",
            |desk, of| desk.gives(of),
            Some(Msg::PluginsPaused),
        ),
        (
            "turned off",
            |desk, of| desk.control().disable(of).expect("it is there"),
            Some(Msg::WidgetsPluginOff),
        ),
        (
            "turned on",
            |desk, of| desk.control().resume(of).expect("it is there"),
            None,
        ),
        (
            "stopped by the person: it has its view file",
            |desk, of| desk.control().stop(of).expect("it is there"),
            None,
        ),
        (
            "not allowed",
            |desk, of| desk.revokes(of),
            Some(Msg::WidgetsPluginNotAllowed),
        ),
        ("allowed again", |desk, of| desk.gives(of), None),
        (
            "updated without the widget",
            |desk, _| {
                desk.updates(|manifest| {
                    let widgets = manifest["contributes"]["widgets"].as_array_mut();
                    widgets.expect("a list").remove(0);
                });
            },
            Some(Msg::WidgetsPluginWithoutWidget),
        ),
        (
            "and turned off",
            |desk, of| desk.control().disable(of).expect("it is there"),
            Some(Msg::WidgetsPluginOff),
        ),
        (
            "updated without its texts",
            |desk, of| {
                desk.control().resume(of).expect("it is there");
                folder(&desk.views).without_tables = true;
                desk.updates(|_| {});
            },
            Some(Msg::PluginsUnreadable),
        ),
        (
            "updated without its texts, and not allowed",
            |desk, of| desk.revokes(of),
            Some(Msg::PluginsUnreadable),
        ),
        (
            "updated with all of it",
            |desk, of| {
                desk.gives(of);
                folder(&desk.views).without_tables = false;
                desk.updates(|_| {});
            },
            None,
        ),
        (
            "updated without any widget, nor the right to one, nor a text",
            |desk, _| {
                desk.updates(|manifest| {
                    manifest["contributes"] = json!({});
                    manifest["capabilities"] = json!([]);
                    let fields = manifest.as_object_mut().expect("a record");
                    fields.remove("texts").expect("it had some");
                });
            },
            Some(Msg::WidgetsPluginWithoutWidget),
        ),
        (
            "not installed",
            |desk, of| desk.uninstalls(of),
            Some(Msg::WidgetsPluginNotInstalled),
        ),
    ];
    for (step, does, says) in steps {
        does(&mut desk, of);
        desk.follow();
        assert_eq!(desk.reason(), says.and_then(sentence), "{step}");
        assert_eq!(desk.shows("drawn") || desk.shows("file"), says.is_none());
        if let Some(says) = says {
            desk.says_it_in_both(says, step);
        }
    }
}

/// From one thing to the next, as [`an_empty_place_says_why`] does not go. Each is in the frame that
/// it leads to: nothing here has the window drawn.
#[gpui::test]
fn a_place_says_the_next_thing_as_it_comes(cx: &mut TestAppContext) {
    type Step = fn(&mut Desk, InstallationId);
    /// A step, and what the place says then.
    type Said = (Step, Msg);
    let stops: Said = (
        |desk, _| desk.stops_working(WIDGET),
        Msg::PluginsStoppedWorking,
    );
    let pauses: Said = (
        |desk, of| desk.control().pause(of).expect("it is there"),
        Msg::PluginsPaused,
    );
    let uninstalls: Said = (
        |desk, of| desk.uninstalls(of),
        Msg::WidgetsPluginNotInstalled,
    );
    let cases: [(&str, Said, Step, Option<Msg>); 9] = [
        (
            "stopped working, then on again",
            stops,
            |desk, of| desk.control().resume(of).expect("it is there"),
            None,
        ),
        (
            "stopped working, then turned off",
            stops,
            |desk, of| desk.control().disable(of).expect("it is there"),
            Some(Msg::WidgetsPluginOff),
        ),
        (
            "stopped working, then updated: that it failed is known still",
            stops,
            |desk, _| desk.updates(|_| {}),
            Some(Msg::PluginsStoppedWorking),
        ),
        (
            "stopped working, then not installed",
            stops,
            uninstalls.0,
            Some(uninstalls.1),
        ),
        (
            "stopped working, then no thread",
            stops,
            |desk, _| desk.ends(),
            Some(Msg::PluginsNotRunning),
        ),
        (
            "paused, then no thread",
            pauses,
            |desk, _| desk.ends(),
            Some(Msg::PluginsNotRunning),
        ),
        (
            "not allowed, then no thread: no list has it",
            (|desk, of| desk.revokes(of), Msg::WidgetsPluginNotAllowed),
            |desk, _| desk.ends(),
            Some(Msg::PluginsNotRunning),
        ),
        (
            "paused, then turned off",
            pauses,
            |desk, of| desk.control().disable(of).expect("it is there"),
            Some(Msg::WidgetsPluginOff),
        ),
        (
            "not installed, then installed",
            uninstalls,
            |desk, of| {
                let Installed {
                    installation,
                    manifest,
                    code,
                    ..
                } = installed(owner(WIDGET), "1.0.0");
                let again = desk.control().install(installation, manifest, code);
                assert!(again.is_ok(), "{again:?}");
                desk.gives(of);
            },
            None,
        ),
    ];
    let of = id(owner(WIDGET));
    for (case, (first, says), then, next) in cases {
        let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, fails));
        desk.placed();
        first(&mut desk, of);
        desk.follow();
        assert_eq!(desk.reason(), sentence(says), "{case}");
        then(&mut desk, of);
        desk.follow();
        assert_eq!(desk.seen(), next.and_then(sentence), "{case}");
        // It is there in the same frame, without another.
        let drawn = desk
            .node("drawn")
            .is_some_and(|node| desk.app.exists(&node));
        assert_eq!(drawn, next.is_none(), "{case}");
    }
}

/// Two plugins with a widget each: every place says what is so of its own, and its button starts
/// that one alone.
#[gpui::test]
fn each_place_speaks_of_its_own_plugin(cx: &mut TestAppContext) {
    const ANOTHER: &str = "three";
    let mut desk = Desk::alone(cx, |runtime| {
        runtime.script(FIRST, fails);
        runtime.script(SECOND, fails);
    });
    desk.app.click("edit-layout");
    for widget in [WIDGET, ANOTHER] {
        desk.puts(widget, "main");
    }
    desk.app.click("edit-conclude");
    desk.follow();
    let [first, second] = [WIDGET, ANOTHER].map(|widget| id(owner(widget)));
    let another = format!("missing-plugin-{}", desk.view_of(ANOTHER));
    desk.control().pause(first).expect("it is there");
    desk.control().disable(second).expect("it is there");
    desk.follow();
    assert_eq!(desk.says(NOTICE), sentence(Msg::PluginsPaused));
    assert_eq!(desk.says(&another), sentence(Msg::WidgetsPluginOff));
    for of in [first, second] {
        desk.control().resume(of).expect("it is there");
    }
    desk.follow();
    for widget in [WIDGET, ANOTHER] {
        desk.stops_working(widget);
    }
    // The one that went and came back has the number that it had.
    let places = [NOTICE, "plugin-notice-2"];
    for place in places {
        assert_eq!(desk.says(place), sentence(Msg::PluginsStoppedWorking));
    }
    desk.app.click(&format!("{}-start", places[1]));
    desk.follow();
    assert_eq!(desk.says(places[1]), None);
    assert_eq!(desk.says(NOTICE), sentence(Msg::PluginsStoppedWorking));
}

/// The same before any host said how a plugin stands: what is known of each is its own.
#[gpui::test]
fn each_place_speaks_of_its_own_plugin_as_geppio_opens(cx: &mut TestAppContext) {
    const ANOTHER: &str = "three";
    let profile = Profile::create();
    let views = {
        let mut desk = Desk::new(cx, &profile);
        desk.app.click("edit-layout");
        for widget in [WIDGET, ANOTHER] {
            desk.puts(widget, "main");
        }
        desk.app.click("edit-conclude");
        desk.follow();
        [WIDGET, ANOTHER].map(|widget| format!("missing-plugin-{}", desk.view_of(widget)))
    };
    for off in [WIDGET, ANOTHER] {
        let mut app = testkit::open_with_profile(cx, &profile);
        let mut had = had(true);
        had.installed[owner(off)].enabled = false;
        app.update(|wb, window, cx| {
            wb.profile = None;
            wb.start_plugins(&had, window, cx);
            wb.show_plugins(reads(&Views::default()), window, cx);
            cx.notify();
        });
        let all = app.elements();
        let says = [WIDGET, ANOTHER].map(|widget| match widget == off {
            true => sentence(Msg::WidgetsPluginOff),
            false => sentence(Msg::PluginsLoading),
        });
        let there = views.each_ref().map(|view| {
            let own = all.iter().find(|own| own.id == view.as_str());
            let own = own.expect("each has its place");
            own.name.as_ref().map(|name| name.to_string())
        });
        assert_eq!(there, says, "{off} is off");
    }
}

/// No plugin runs any more: the widget is listed still, and says so.
#[gpui::test]
fn it_says_that_plugins_do_not_run_once_their_thread_is_over(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    desk.ends();
    assert!(desk.listed(WIDGET));
    assert_eq!(desk.reason(), sentence(Msg::PluginsNotRunning));
    desk.says_it_in_both(Msg::PluginsNotRunning, "over");
}

/// GeppIO opens with a layout that has the widget, before any host told anything, and where none is
/// to come. Only of a plugin that it does not have does it say that it is not installed.
#[gpui::test]
fn a_plugin_that_is_installed_is_never_called_not_installed_as_geppio_opens(
    cx: &mut TestAppContext,
) {
    let profile = Profile::create();
    Desk::new(cx, &profile).placed();
    let unread = Had {
        installed: Vec::new(),
        ..had(true)
    };
    let cases = [
        // What GeppIO has, whether it has areas for it, what the host refuses, and what it says.
        ("on its way", had(true), true, false, Msg::PluginsLoading),
        ("refused", had(true), true, true, Msg::PluginsUnreadable),
        ("off", had(false), true, false, Msg::WidgetsPluginOff),
        ("all off", had(false), false, false, Msg::WidgetsPluginOff),
        // It says the same of it as once a host is there.
        (
            "off, refused",
            had(false),
            true,
            true,
            Msg::WidgetsPluginOff,
        ),
        (
            "unread",
            unread.clone(),
            true,
            false,
            Msg::PluginsUnreadable,
        ),
        ("all unread", unread, false, false, Msg::PluginsUnreadable),
        (
            "no host can be",
            had(true),
            false,
            false,
            Msg::PluginsNotRunning,
        ),
        (
            "not there",
            Had::default(),
            false,
            false,
            Msg::WidgetsPluginNotInstalled,
        ),
    ];
    for (case, had, areas, refused, says) in cases {
        let mut app = testkit::open_with_profile(cx, &profile);
        app.update(|wb, window, cx| {
            // Nothing can be written, so no plugin starts.
            wb.profile = None;
            wb.start_plugins(&had, window, cx);
            assert!(wb.plugins.areas.is_none(), "{case}");
            if areas {
                wb.show_plugins(reads(&Views::default()), window, cx);
            }
            cx.notify();
        });
        if refused {
            tells(&mut app, refuses());
        }
        assert_eq!(missing(&mut app), [sentence(says)], "{case}");
    }
}

/// What the window is told.
fn tells(app: &mut ViewTest<Workbench>, report: Report) {
    app.update(|wb, window, cx| {
        let areas = wb.plugins.areas.clone().expect("it shows plugins");
        areas.update(cx, |areas, cx| areas.follow(report, window, cx));
    });
}

/// That the host refused the plugin of [`WIDGET`] as it started.
fn refuses() -> Report {
    Report {
        refused: vec![(id(owner(WIDGET)), HostError::Unknown)],
        ..Report::default()
    }
}

/// What the places say, in the last frame, of the widgets that nobody lists.
fn missing(app: &mut ViewTest<Workbench>) -> Vec<Option<String>> {
    let all = app.elements().into_iter();
    all.filter(|own| own.id.starts_with("missing-plugin-"))
        .filter(|own| !own.id.ends_with("-scroll"))
        .map(|own| own.name.map(|name| name.to_string()))
        .collect()
}

/// Between GeppIO opening and the first that a host says of a plugin: what is told then counts at
/// once, and in the place of what was known before.
#[gpui::test]
fn what_is_told_first_counts_at_once(cx: &mut TestAppContext) {
    let profile = Profile::create();
    let of = id(owner(WIDGET));
    // Any edition does: its files are never read here.
    let edition = {
        let mut desk = Desk::new(cx, &profile);
        desk.placed();
        desk.areas(|areas| areas.owners[&of].edition)
    };
    let edition = edition.expect("it is installed");
    let stands = |run| {
        let standing = Standing {
            edition,
            run,
            widgets: true,
        };
        Report {
            standing: BTreeMap::from([(of, Some(standing))]),
            ..Report::default()
        }
    };
    let over = || Report {
        over: Some(Over::Ended),
        ..Report::default()
    };
    let cases: [(&str, Vec<(Report, Msg)>); 4] = [
        ("over", vec![(over(), Msg::PluginsNotRunning)]),
        (
            "refused, then over",
            vec![
                (refuses(), Msg::PluginsUnreadable),
                (over(), Msg::PluginsUnreadable),
            ],
        ),
        (
            "refused, then there, its files still to be read",
            vec![
                (refuses(), Msg::PluginsUnreadable),
                (stands(Run::Enabled), Msg::PluginsLoading),
            ],
        ),
        (
            "refused, then turned off",
            vec![
                (refuses(), Msg::PluginsUnreadable),
                (stands(Run::Disabled), Msg::WidgetsPluginOff),
            ],
        ),
    ];
    for (case, steps) in cases {
        let mut app = testkit::open_with_profile(cx, &profile);
        app.update(|wb, window, cx| {
            wb.profile = None;
            wb.start_plugins(&had(true), window, cx);
            wb.show_plugins(reads(&Views::default()), window, cx);
            cx.notify();
        });
        assert_eq!(missing(&mut app), [sentence(Msg::PluginsLoading)], "{case}");
        for (report, says) in steps {
            tells(&mut app, report);
            assert_eq!(missing(&mut app), [sentence(says)], "{case}");
        }
    }
}

/// Three failures and it says that it stopped; the button beside that is the way back.
#[gpui::test]
fn a_plugin_that_stopped_working_starts_again_by_its_button(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, fails));
    desk.placed();
    desk.stops_working(WIDGET);
    desk.says_it_in_both(Msg::PluginsStoppedWorking, "stopped working");
    assert_eq!(desk.reason(), sentence(Msg::PluginsStoppedWorking));
    assert!(!desk.shows("drawn") && !desk.shows("file"));
    let runs = desk.ran.starts();
    desk.pass(600_000);
    assert_eq!(desk.ran.starts(), runs, "nothing starts it by itself");
    // Edit has the widget, and the press.
    desk.app.click("edit-layout");
    desk.follow();
    assert!(desk.app.exists(START));
    let said = desk.said();
    desk.app.click(START);
    desk.follow();
    assert_eq!((desk.said(), desk.ran.starts()), (said, runs));
    desk.app.click("edit-cancel");
    desk.follow();
    desk.app.click(START);
    desk.follow();
    assert_eq!(desk.reason(), None);
    assert!(desk.shows("drawn") && !desk.app.exists(START));
    assert_eq!(desk.ran.starts(), runs + 1);
    // Its failures are forgotten too: one more does not suspend it.
    desk.click("send");
    desk.pass(60_000);
    assert!(desk.shows("drawn"));
    // Two more do, and the button is there again, and works.
    desk.presses(WIDGET);
    desk.pass(60_000);
    desk.presses(WIDGET);
    assert_eq!(desk.reason(), sentence(Msg::PluginsStoppedWorking));
    desk.app.click(START);
    desk.follow();
    assert_eq!(desk.reason(), None);
}

/// By the keyboard too, which stays in the place of the widget.
#[gpui::test]
fn the_keyboard_starts_it_again_and_stays_there(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, fails));
    desk.placed();
    desk.stops_working(WIDGET);
    assert!(desk.is_in(WIDGET), "it was in what the plugin drew");
    desk.app.press("tab");
    assert_eq!(desk.app.focused_control().as_deref(), Some(START));
    desk.app.press("enter");
    desk.follow();
    assert_eq!(desk.reason(), None);
    assert!(desk.is_in(WIDGET));
}

/// Pressed twice before the plugins' thread reads the first press, it starts the plugin once; when
/// there is no room for a press, the button is there for the next.
#[gpui::test]
fn the_button_waits_for_the_plugins_thread(cx: &mut TestAppContext) {
    for full in [false, true] {
        let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, fails));
        desk.placed();
        desk.stops_working(WIDGET);
        let runs = desk.ran.starts();
        if full {
            let message = || Message::Locale(Locale::En);
            let said = (0..10_000).find_map(|_| desk.plugins.send(message()).err());
            assert!(said.is_some(), "it takes no more");
            desk.app.click(START);
            desk.follow();
            assert_eq!(desk.reason(), sentence(Msg::PluginsStoppedWorking));
            assert_eq!(desk.ran.starts(), runs);
        }
        desk.app.click(START);
        desk.app.click(START);
        desk.follow();
        assert_eq!(desk.reason(), None, "{full}");
        assert_eq!(desk.ran.starts(), runs + 1, "{full}");
    }
}

/// What is pressed belongs to a frame, and that may be older than what the person decided: the
/// button starts no plugin but one that is still suspended.
#[gpui::test]
fn the_button_starts_only_what_stopped_working(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |runtime| runtime.script(FIRST, fails));
    desk.placed();
    let of = id(owner(WIDGET));
    desk.stops_working(WIDGET);
    desk.control().pause(of).expect("it is there");
    desk.follow();
    let said = desk.said();
    desk.app.update(|wb, _, cx| {
        let areas = wb.plugins.areas.clone().expect("it shows plugins");
        areas.update(cx, |areas, _| areas.starts_again(of));
    });
    desk.follow();
    assert_eq!(desk.said(), said);
    assert_eq!(desk.reason(), sentence(Msg::PluginsPaused));
}

/// Only what the person can do something about there has a button.
#[gpui::test]
fn no_other_reason_has_a_button(cx: &mut TestAppContext) {
    let mut desk = Desk::alone(cx, |_| {});
    desk.placed();
    let of = id(owner(WIDGET));
    desk.control().pause(of).expect("it is there");
    desk.follow();
    assert_eq!(desk.reason(), sentence(Msg::PluginsPaused));
    assert!(!desk.app.exists(START));
}
