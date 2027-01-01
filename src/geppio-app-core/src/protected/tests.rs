//! The question about a folder in a small window: that one shows at a time, what it says in each
//! case, what is chosen as it comes, and which answer reaches whoever asked.
use std::time::Duration;

use geppui::button;
use geppui::testing::ViewTest;
use gpui::{InteractiveElement, Modifiers, MouseButton, TestAppContext, px, size};

use super::*;
use crate::text::{self, I18n, Preference};

/// The wait of the answer that allows something.
const WAIT: Duration = Duration::from_millis(1000);
const PATH: &str = r"C:\projects\my-app";

/// A window that draws the question over a button, and notes the answers and how many keys it hears
/// before anything in it.
struct Page {
    home: FocusHandle,
    answers: Vec<Option<Visibility>>,
    keys: usize,
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .automation_id("page")
            .track_focus(&self.home)
            .capture_key_down(cx.listener(|page, _, _, _| page.keys += 1))
            .size_full()
            .child(button("behind").label("Behind"));
        over(root, window, cx)
    }
}

fn page(cx: &mut TestAppContext, locale: &str) -> ViewTest<Page> {
    let mut view = ViewTest::open(cx, (800.0, 700.0), |window, cx| {
        let home = cx.focus_handle();
        window.focus(&home, cx);
        Page {
            home,
            answers: Vec::new(),
            keys: 0,
        }
    });
    let language = I18n {
        preference: Preference::parse(locale).expect("a language that GeppIO has"),
        ..I18n::default()
    };
    view.cx().update(|_, cx| text::install(cx, language));
    view.activate();
    view
}

fn installed(n: usize) -> PluginInstallation {
    let publisher = match n {
        0 => "local".to_owned(),
        n => format!("key:{n:064x}"),
    };
    PluginInstallation::new(
        &publisher,
        &format!("test.plugin-{n}"),
        &format!("{n:032x}"),
    )
    .expect("the three have their form")
}

/// So many plugins, the first from a folder and the others with the key of who published them.
fn plugins(count: usize) -> Vec<Choosable> {
    let one = |n| Choosable {
        installation: installed(n),
        name: format!("Plugin {n}"),
    };
    (0..count).map(one).collect()
}

/// A folder that nobody trusts, on a drive like most, with two plugins to choose from.
fn new_folder() -> AboutFolder {
    AboutFolder {
        name: "my-app".into(),
        path: PATH.into(),
        trusted: false,
        who: Visibility::Core,
        plugins: plugins(2),
        lasts: Lasts::ForGood,
    }
}

fn chosen(which: &[usize]) -> Visibility {
    let list = which.iter().map(|n| installed(*n)).collect();
    Visibility::Chosen(Chosen::new(list).expect("a few, each once"))
}

/// Whether it is asked. The page notes the answer.
fn asks(view: &mut ViewTest<Page>, about: AboutFolder) -> bool {
    let page = view.view().downgrade();
    let (path, trusted) = (about.path.clone(), about.trusted);
    let notes = move |answer: Option<Allowed>, _: &mut Window, cx: &mut App| {
        let answer = answer.map(|answer| answer.to(&path, trusted).expect("it is of this folder"));
        let _ = page.update(cx, |page, _| page.answers.push(answer));
    };
    let asked = view
        .cx()
        .update(|window, cx| trust(about, notes, window, cx));
    view.settle();
    asked
}

fn answers(view: &mut ViewTest<Page>) -> Vec<Option<Visibility>> {
    view.update(|page, _, _| std::mem::take(&mut page.answers))
}

/// What the element `id` says of itself: its name, or the text that it shows, and its description.
fn says(view: &mut ViewTest<Page>, id: &str) -> [Option<SharedString>; 2] {
    let shown = view.elements();
    let one = shown.iter().find(|shown| shown.id == id);
    let one = one.unwrap_or_else(|| panic!("`{id}` is drawn"));
    [
        one.name.clone().or(one.value.clone()),
        one.description.clone(),
    ]
}

/// The states of the element `id`.
fn states(view: &mut ViewTest<Page>, id: &str) -> Vec<&'static str> {
    let shown = view.elements();
    let one = shown.iter().find(|shown| shown.id == id);
    one.map(|one| one.states.clone()).unwrap_or_default()
}

/// The lines that are chosen, of who sees the project and of the plugins.
fn marked(view: &mut ViewTest<Page>) -> Vec<String> {
    let shown = view.elements().into_iter();
    let lines = shown
        .filter(|shown| shown.id.starts_with("asks-sees-") || shown.id.starts_with("asks-plugin-"));
    let on = lines.filter(|line| line.states.contains(&"on"));
    on.map(|line| line.id.to_string()).collect()
}

/// What is given, whether the folder is trusted already or not.
const FACTS: &str = "With your trust, programs that plugins start here, such as agents, can use \
                     this folder's settings and tools and change its files.\nThat includes the \
                     projects inside this folder.\nA plugin that can see this project knows its \
                     name and whether you trust it.\nGeppIO remembers your answer. You can change \
                     it at any time in “Manage projects…”, in the project menu.";

#[gpui::test]
fn a_new_folder_is_shown_to_nobody_unless_the_person_chooses(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    assert!(asks(&mut view, new_folder()));
    assert_eq!(marked(&mut view), ["asks-sees-nobody"]);
    assert!(!view.exists("asks-plugin-0"), "nobody chooses one yet");
    let title = says(&mut view, "asks-trust-1");
    let said = ["GeppIO asks", "my-app", PATH, FACTS].join("\n");
    assert_eq!(title[0].as_deref(), Some("Trust this folder?"));
    assert_eq!(title[1].as_deref(), Some(said.as_str()));
    // The answer that allows waits for its second.
    view.click("asks-trust-1-accept");
    assert_eq!(answers(&mut view), []);
    view.advance(WAIT);
    view.click("asks-trust-1-accept");
    assert_eq!(answers(&mut view), [Some(Visibility::Core)]);
    assert!(!view.exists("asks-trust-1"));
}

#[gpui::test]
fn the_answer_says_who_was_chosen(cx: &mut TestAppContext) {
    // Each question of the run has a number of its own.
    let mut number = 0;
    for (clicks, who) in [
        (vec!["asks-sees-all"], Visibility::All),
        (vec!["asks-sees-chosen", "asks-plugin-1"], chosen(&[1])),
        (
            vec!["asks-sees-chosen", "asks-plugin-1", "asks-plugin-0"],
            chosen(&[0, 1]),
        ),
        // Whoever chooses no plugin shows it to none.
        (vec!["asks-sees-chosen"], Visibility::Core),
        (
            vec!["asks-sees-chosen", "asks-plugin-1", "asks-plugin-1"],
            Visibility::Core,
        ),
        // The plugins count only while their line is the chosen one.
        (
            vec!["asks-sees-chosen", "asks-plugin-1", "asks-sees-nobody"],
            Visibility::Core,
        ),
    ] {
        let mut view = page(cx, "en");
        asks(&mut view, new_folder());
        number += 1;
        for id in &clicks {
            view.click(id);
        }
        view.advance(WAIT);
        view.click(&format!("asks-trust-{number}-accept"));
        assert_eq!(answers(&mut view), [Some(who)], "{clicks:?}");
    }
}

/// Who saw the project while it was trusted is no choice of whoever trusts it anew.
#[gpui::test]
fn a_new_trust_begins_with_nobody_also_when_an_old_sharing_is_kept(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    for (number, who) in [(1, Visibility::All), (2, chosen(&[0, 1]))] {
        asks(
            &mut view,
            AboutFolder {
                who,
                ..new_folder()
            },
        );
        assert_eq!(marked(&mut view), ["asks-sees-nobody"]);
        view.click("asks-sees-chosen");
        assert_eq!(
            marked(&mut view),
            ["asks-sees-chosen"],
            "none of the plugins"
        );
        view.click("asks-sees-nobody");
        view.advance(WAIT);
        view.click(&format!("asks-trust-{number}-accept"));
        assert_eq!(answers(&mut view), [Some(Visibility::Core)]);
    }
}

#[test]
fn an_answer_is_about_the_folder_of_its_question() {
    let about = new_folder();
    let answer = || Allowed::in_a_test(&about, Visibility::All);
    assert_eq!(answer().to(PATH, false), Some(Visibility::All));
    assert_eq!(answer().to(r"C:\projects\other", false), None);
    assert_eq!(answer().to(PATH, true), None);
    assert!(!format!("{:?}", answer()).contains("my-app"));
}

#[gpui::test]
fn any_other_end_allows_nothing(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    let mut number = 0;
    let mut ends = |view: &mut ViewTest<Page>, end: &dyn Fn(&mut ViewTest<Page>, u64)| {
        number += 1;
        assert!(asks(view, new_folder()), "{number}");
        view.click("asks-sees-all");
        view.advance(WAIT);
        end(view, number);
        assert_eq!(answers(view), [None], "{number}");
        assert!(!view.exists(&format!("asks-trust-{number}")), "{number}");
        // It is said once, and nothing is left of it.
        view.cx().update(withdraw);
        assert_eq!(answers(view), [], "{number}");
    };
    ends(&mut view, &|view, n| {
        view.click(&format!("asks-trust-{n}-refuse"))
    });
    ends(&mut view, &|view, _| view.press("escape"));
    ends(&mut view, &|view, _| {
        view.cx().update(withdraw);
        view.settle();
    });
    // The keyboard begins at the answer that allows nothing.
    assert!(asks(&mut view, new_folder()));
    view.advance(WAIT);
    view.press("enter");
    assert_eq!(answers(&mut view), [None]);
}

#[gpui::test]
fn one_question_shows_at_a_time(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    let asking = |view: &mut ViewTest<Page>| view.cx().update(|_, cx| is_asking(cx));
    assert!(!asking(&mut view));
    assert!(asks(&mut view, new_folder()));
    assert!(asking(&mut view));
    let other = || AboutFolder {
        path: r"C:\projects\other".into(),
        ..new_folder()
    };
    assert!(!asks(&mut view, other()), "one shows");
    assert_eq!(
        says(&mut view, "asks-trust-1-place")[0].as_deref(),
        Some(PATH)
    );
    view.press("escape");
    assert!(!asking(&mut view));
    assert_eq!(answers(&mut view), [None], "the second one was never asked");
    // The next one is another question: its second is its own.
    assert!(asks(&mut view, other()));
    let shows = says(&mut view, "asks-trust-2-place");
    assert_eq!(shows[0].as_deref(), Some(r"C:\projects\other"));
    view.click("asks-trust-2-accept");
    assert_eq!(answers(&mut view), []);
}

#[gpui::test]
fn it_shows_in_the_window_that_asked(cx: &mut TestAppContext) {
    let mut first = page(cx, "en");
    asks(&mut first, new_folder());
    let mut second = page(cx, "en");
    assert!(!second.exists("asks-trust-1"));
    assert!(!asks(&mut second, new_folder()), "one in the application");
    // A question goes with its window, whatever was chosen in it, and that allows nothing.
    first.click("asks-sees-all");
    first.advance(WAIT);
    first.cx().update(|window, _| window.remove_window());
    assert!(first.read(|page, _| page.answers.is_empty()));
    assert!(asks(&mut second, new_folder()));
}

#[gpui::test]
fn the_keyboard_goes_back_to_where_it_was(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    view.cx().update(|window, cx| {
        let behind = geppui::focus::handle("behind", window, cx);
        window.focus(&behind, cx);
    });
    let before = view.focused_control();
    assert_eq!(before.as_deref(), Some("behind"));
    asks(&mut view, new_folder());
    assert_eq!(
        view.focused_control().as_deref(),
        Some("asks-trust-1-refuse")
    );
    view.press("escape");
    assert_eq!(view.focused_control(), before);
}

/// Who sees a trusted project already is chosen as it comes; a plugin that is gone is not there.
#[gpui::test]
fn a_trusted_project_is_shared_from_what_it_is_now(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    let trusted = |who| AboutFolder {
        trusted: true,
        who,
        ..new_folder()
    };
    for (who, on) in [
        (Visibility::Core, vec!["asks-sees-nobody"]),
        (Visibility::All, vec!["asks-sees-all"]),
        (chosen(&[1]), vec!["asks-sees-chosen", "asks-plugin-1"]),
        (chosen(&[1, 7]), vec!["asks-sees-chosen", "asks-plugin-1"]),
        (chosen(&[7]), vec!["asks-sees-nobody"]),
    ] {
        asks(&mut view, trusted(who.clone()));
        let on: Vec<String> = on.into_iter().map(String::from).collect();
        assert_eq!(marked(&mut view), on, "{who:?}");
        view.press("escape");
    }
    asks(&mut view, trusted(Visibility::Core));
    let [title, said] = says(&mut view, "asks-who-6");
    assert_eq!(title.as_deref(), Some("Who can see this project?"));
    let said = said.expect("it says what it is about");
    let facts = said.strip_prefix(&format!("GeppIO asks\nmy-app\n{PATH}\n"));
    assert_eq!(facts, Some(FACTS), "what is given is the same");
    assert_eq!(
        says(&mut view, "asks-who-6-accept")[0].as_deref(),
        Some("Save")
    );
}

/// The words over the three lines are drawn only where the title is about something else.
#[gpui::test]
fn who_can_see_it_is_asked_once(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    for (trusted, title) in [
        (false, "Trust this folder?"),
        (true, "Who can see this project?"),
    ] {
        asks(
            &mut view,
            AboutFolder {
                trusted,
                ..new_folder()
            },
        );
        let id = ["asks-trust-1", "asks-who-2"][usize::from(trusted)];
        assert_eq!(says(&mut view, id)[0].as_deref(), Some(title));
        let group = says(&mut view, "asks-sees");
        assert_eq!(group[0].as_deref(), Some("Who can see this project"));
        let [group, first] = ["asks-sees", "asks-sees-nobody"].map(|id| view.bounds(id).top());
        assert_eq!(group == first, trusted, "{group:?} {first:?}");
        view.press("escape");
    }
}

/// By as much at any size of the text: no plugin can draw there.
#[gpui::test]
fn it_reaches_over_the_title_bar(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    for (number, zoom) in [(1, 1.0), (2, 1.25), (3, 2.0)] {
        view.update_appearance(|own| own.zoom = zoom);
        asks(&mut view, new_folder());
        let top = view.bounds(&format!("asks-trust-{number}")).top();
        assert_eq!(top, px((shell::HEADER as f32 - 6.0) * zoom), "{zoom}");
        view.press("escape");
    }
}

/// However it was made: by a press that lasted longer than the wait, and by one that did not.
#[gpui::test]
fn another_choice_is_allowed_only_after_a_second_of_its_own(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    for (number, trusted) in [(1, false), (2, true)] {
        asks(
            &mut view,
            AboutFolder {
                trusted,
                ..new_folder()
            },
        );
        let accept = format!(
            "asks-{}-{number}-accept",
            if trusted { "who" } else { "trust" }
        );
        view.advance(WAIT);
        let all = view.bounds("asks-sees-all").center();
        let (left, none) = (MouseButton::Left, Modifiers::none());
        view.cx().simulate_mouse_down(all, left, none);
        view.advance(WAIT * 2);
        view.cx().simulate_mouse_up(all, left, none);
        view.settle();
        assert_eq!(marked(&mut view), ["asks-sees-all"]);
        view.click(&accept);
        assert_eq!(answers(&mut view), []);
        view.advance(WAIT);
        view.click("asks-sees-chosen");
        view.click("asks-plugin-1");
        view.click(&accept);
        assert_eq!(answers(&mut view), []);
        view.advance(WAIT);
        view.click(&accept);
        assert_eq!(answers(&mut view), [Some(chosen(&[1]))]);
    }
}

/// The question has a number for what is chosen, so the second does not rest on how it was chosen.
#[gpui::test]
fn a_choice_that_no_press_made_waits_too(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    asks(&mut view, new_folder());
    let clicks = [
        "asks-sees-all",
        "asks-sees-chosen",
        "asks-plugin-1",
        "asks-sees-nobody",
    ];
    for (number, id) in (1..).zip(clicks) {
        view.click(id);
        let now = view.cx().update(|window, cx| {
            let asked = super::shown(window, cx).expect("it shows");
            asked.read(cx).chosen
        });
        assert_eq!(now, number, "{id}");
    }
    view.advance(WAIT);
    view.cx().update(|window, cx| {
        let asked = super::shown(window, cx).expect("it shows");
        asked.update(cx, |asked, cx| {
            asked.sees = Sees::All;
            asked.chosen += 1;
            cx.notify();
        });
    });
    view.settle();
    view.click("asks-trust-1-accept");
    assert_eq!(answers(&mut view), []);
    view.advance(WAIT);
    view.click("asks-trust-1-accept");
    assert_eq!(answers(&mut view), [Some(Visibility::All)]);
}

/// While it shows, what is behind it is there for no screen reader, and no listener there hears a key.
#[gpui::test]
fn what_is_behind_it_is_not_found_and_hears_no_key(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    view.cx().simulate_accessibility_activation();
    let behind = |view: &mut ViewTest<Page>| {
        view.update(|_, _, cx| cx.notify());
        view.press("a");
        let tree = view.update(|_, window, _| window.debug_a11y_tree_json());
        let tree = tree.expect("the window was drawn for assistive technology");
        let is_hidden = tree.contains("layers-ground");
        (is_hidden, view.read(|page, _| page.keys))
    };
    assert_eq!(behind(&mut view), (false, 1));
    asks(&mut view, new_folder());
    assert_eq!(behind(&mut view), (true, 1));
    view.press("escape");
    assert_eq!(answers(&mut view), [None]);
    assert_eq!(behind(&mut view), (false, 2));
}

/// In GeppIO's smallest window, with everything twice as large, not all that is allowed is in view:
/// least of all who sees the project, whoever that is.
#[gpui::test]
fn what_is_allowed_is_seen_before_it_is_allowed(cx: &mut TestAppContext) {
    let first_en = "Scroll to see the whole question first.";
    let first_pt = "Primeiro, role para ver a pergunta inteira.";
    for (number, locale, first, who, line) in [
        (1, "en", first_en, None, "asks-sees-nobody"),
        (2, "pt-BR", first_pt, None, "asks-sees-nobody"),
        (3, "en", first_en, Some(Visibility::All), "asks-sees-all"),
        (4, "pt-BR", first_pt, Some(chosen(&[1])), "asks-plugin-1"),
    ] {
        let mut view = page(cx, locale);
        view.update_appearance(|own| own.zoom = 2.0);
        view.cx().simulate_resize(size(px(1000.0), px(720.0)));
        view.settle();
        let trusted = who.is_some();
        let id = format!("asks-{}-{number}", if trusted { "who" } else { "trust" });
        let who = who.unwrap_or(Visibility::Core);
        asks(
            &mut view,
            AboutFolder {
                trusted,
                who: who.clone(),
                ..new_folder()
            },
        );
        assert!(marked(&mut view).contains(&line.to_owned()));
        let answers_from = view.bounds(&format!("{id}-refuse")).top();
        let out_of_view = view.bounds(line).top() > answers_from;
        assert!(out_of_view || !trusted, "{line}");
        let (line, accept) = (format!("{id}-see-first"), format!("{id}-accept"));
        assert_eq!(says(&mut view, &line)[0].as_deref(), Some(first));
        assert_eq!(says(&mut view, &accept)[1].as_deref(), Some(first));
        view.advance(WAIT * 3);
        view.click(&accept);
        assert_eq!(answers(&mut view), []);
        // The keyboard is on "Not now", and goes through it from there.
        for _ in 0..20 {
            view.press("pagedown");
        }
        assert!(!view.exists(&line));
        assert_eq!(says(&mut view, &accept)[1], None);
        view.click(&accept);
        assert_eq!(answers(&mut view), [], "its second begins there");
        view.advance(WAIT);
        view.click(&accept);
        assert_eq!(answers(&mut view), [Some(who)]);
    }
}

#[gpui::test]
fn how_long_the_answer_lasts_is_said(cx: &mut TestAppContext) {
    let mut number = 0;
    for (locale, lasts, says_so) in [
        (
            "en",
            Lasts::ForGood,
            "GeppIO remembers your answer. You can change it at any time in “Manage projects…”, in \
             the project menu.",
        ),
        (
            "pt-BR",
            Lasts::ForGood,
            "O GeppIO guarda sua resposta. Você pode mudá-la quando quiser em “Gerenciar projetos…”, \
             no menu do projeto.",
        ),
        (
            "en",
            Lasts::OnThisDrive,
            "On this drive, the answer lasts until GeppIO closes. Until then, or until you choose \
             “Stop trusting”, Windows cannot eject the drive.",
        ),
        (
            "pt-BR",
            Lasts::OnThisDrive,
            "Nesta unidade, a resposta vale até o GeppIO fechar. Até lá, ou até você escolher \
             “Deixar de confiar”, o Windows não consegue ejetar a unidade.",
        ),
        (
            "en",
            Lasts::NotRemembered,
            "GeppIO is not remembering projects (“Remember project and saved tabs”), so what you \
             allow lasts until GeppIO closes. If the drive is removable, Windows cannot eject it \
             until then, or until you choose “Stop trusting”.",
        ),
        (
            "pt-BR",
            Lasts::NotRemembered,
            "O GeppIO não está lembrando projetos (“Lembrar projeto e abas salvas”); por isso, o que \
             você permitir vale até o GeppIO fechar. Se a unidade for removível, o Windows não \
             consegue ejetá-la até lá, ou até você escolher “Deixar de confiar”.",
        ),
    ] {
        let mut view = page(cx, locale);
        asks(
            &mut view,
            AboutFolder {
                lasts,
                ..new_folder()
            },
        );
        number += 1;
        let fact = says(&mut view, &format!("asks-trust-{number}-fact-3"));
        assert_eq!(fact[0].as_deref(), Some(says_so), "{locale} {lasts:?}");
        view.press("escape");
    }
}

#[gpui::test]
fn a_plugin_is_shown_with_what_it_cannot_choose(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    asks(&mut view, new_folder());
    view.click("asks-sees-chosen");
    let [name, about] = says(&mut view, "asks-plugin-0");
    assert_eq!(name.as_deref(), Some("Plugin 0"));
    assert_eq!(about.as_deref(), Some("test.plugin-0 · Local folder"));
    let [_, about] = says(&mut view, "asks-plugin-1");
    let key = format!("test.plugin-1 · Publisher's key: {:064x}", 1);
    assert_eq!(about.as_deref(), Some(key.as_str()));
}

/// What is not seen in a name or in a path is a mark, and nothing turns what stands beside it.
#[gpui::test]
fn what_hides_in_a_name_is_a_mark(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    let mut about = new_folder();
    about.path = "C:\\my\u{202e}app".into();
    about.name = "my\u{200b}app\nTrusted".into();
    about.plugins[0].name = "Plugin\u{202e}".into();
    asks(&mut view, about);
    let first = |view: &mut _, id: &str| says(view, id)[0].clone();
    let name = first(&mut view, "asks-trust-1-subject");
    assert_eq!(name.as_deref(), Some("my\u{fffd}app\u{fffd}Trusted"));
    let path = first(&mut view, "asks-trust-1-place");
    assert_eq!(path.as_deref(), Some("C:\\my\u{fffd}app"));
    view.click("asks-sees-chosen");
    let plugin = first(&mut view, "asks-plugin-0");
    assert_eq!(plugin.as_deref(), Some("Plugin\u{fffd}"));
}

#[gpui::test]
fn without_a_plugin_there_is_none_to_choose(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    let plugins = Vec::new();
    asks(
        &mut view,
        AboutFolder {
            plugins,
            ..new_folder()
        },
    );
    let [_, why] = says(&mut view, "asks-sees-chosen");
    assert_eq!(why.as_deref(), Some("No plugin is installed."));
    view.click("asks-sees-chosen");
    assert_eq!(marked(&mut view), ["asks-sees-nobody"]);
}

/// A list holds no more than so many of them for one project, so no more can be chosen.
#[gpui::test]
fn no_more_plugins_are_chosen_than_a_project_may_have(cx: &mut TestAppContext) {
    let mut view = page(cx, "en");
    let all: Vec<usize> = (0..CHOSEN).collect();
    let about = AboutFolder {
        trusted: true,
        who: chosen(&all),
        plugins: plugins(CHOSEN + 1),
        ..new_folder()
    };
    asks(&mut view, about);
    let last = format!("asks-plugin-{CHOSEN}");
    assert_eq!(states(&mut view, &last), ["off", "disabled"]);
    assert_eq!(states(&mut view, "asks-plugin-0"), ["on"]);
    // One that goes leaves its place to another.
    view.click("asks-plugin-0");
    assert_eq!(states(&mut view, &last), ["off"]);
}

/// The smallest window that GeppIO opens, at twice the size: the two answers stay in view.
#[gpui::test]
fn it_fits_the_smallest_window(cx: &mut TestAppContext) {
    let mut view = page(cx, "pt-BR");
    view.update_appearance(|own| own.zoom = 2.0);
    let about = AboutFolder {
        path: format!(r"C:\{}\my-app", "a-very-long-name".repeat(15)),
        lasts: Lasts::OnThisDrive,
        plugins: plugins(CHOSEN),
        ..new_folder()
    };
    asks(&mut view, about);
    view.click("asks-sees-all");
    let page = view.bounds("page");
    for id in ["asks-trust-1", "asks-trust-1-refuse", "asks-trust-1-accept"] {
        let own = view.bounds(id);
        assert!(own.is_contained_within(&page), "{id}: {own:?} in {page:?}");
    }
}
