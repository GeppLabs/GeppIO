//! The questions by which a person allows something, which only GeppIO asks. The list is closed: a
//! question is a function of this module, and nothing else in the workspace draws one
//! (`cargo run -p xtask -- check policy`), so what stands in the window like this is GeppIO's own.
//!
//! - **The words are GeppIO's messages.** What comes from outside stands apart from them, in an
//!   element of its own, whole and with its unseen characters as marks: the folder's name and path,
//!   and the name, the id and the origin of each plugin.
//! - **One at a time, in the whole application** ([`trust`]). While one shows nothing else is asked:
//!   there is no queue, so no question comes that the person did not just ask for.
//! - **It is GeppUI's question** ([`geppui::question`](fn@geppui::question)): it hangs from the title
//!   bar and darkens the whole window, nothing covers it, and the answer that allows something waits a second
//!   and has to be meant. Any other end, such as Escape or [`withdraw`], allows nothing.
//! - **The answer is one of the person's, not yet a decision.** Only a question makes one
//!   ([`Allowed`]), and it is about the folder of that question alone. Whoever asked looks at the
//!   folder again before anything is allowed.
//!
//! The root of a window has it over all the rest ([`over`]).
use std::collections::BTreeSet;

use geppio_core::projects::{CHOSEN, Chosen, PluginInstallation, Visibility};
use geppio_core::shell;
use geppui::{
    Accessible, AutomationId, Metrics, answer, any_of, choices, css_weight, layers, one_of,
    own_order, question,
};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Context, Entity, FocusHandle, Global,
    IntoElement, ParentElement, Render, Role, SharedString, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::text::{Msg, Tr, joined, tr};

/// How long an answer about a folder lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lasts {
    ForGood,
    /// Until the application closes, because of the folder's drive.
    OnThisDrive,
    /// Until the application closes, because "Remember project and saved tabs" is off.
    NotRemembered,
}

/// A plugin that can be chosen to see a project.
#[derive(Clone, PartialEq, Eq)]
pub struct Choosable {
    pub installation: PluginInstallation,
    /// What the plugin calls itself.
    pub name: String,
}

/// The folder that the person is asked about, as it was found. The name and the path are personal
/// data, as written.
#[derive(Clone, PartialEq, Eq)]
pub struct AboutFolder {
    pub name: String,
    pub path: String,
    /// Whether they trust it already, and are asked who may see its project.
    pub trusted: bool,
    /// Who may see the project now.
    pub who: Visibility,
    /// The plugins there are.
    pub plugins: Vec<Choosable>,
    pub lasts: Lasts,
}

/// What the person allowed by a question about a folder: nothing else makes one.
#[derive(PartialEq, Eq)]
pub struct Allowed {
    path: String,
    trusted: bool,
    who: Visibility,
}

/// Without the path.
impl std::fmt::Debug for Allowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Allowed")
            .field("trusted", &self.trusted)
            .field("who", &self.who)
            .finish_non_exhaustive()
    }
}

impl Allowed {
    fn new(about: &AboutFolder, who: Visibility) -> Self {
        Self {
            path: about.path.clone(),
            trusted: about.trusted,
            who,
        }
    }

    /// The answer `who` to a question about `about`, for the tests of what comes of one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn in_a_test(about: &AboutFolder, who: Visibility) -> Self {
        Self::new(about, who)
    }

    /// Who may see the project from here on, when the question was about the folder at `path`, as one
    /// that the person had `trusted` already or not.
    pub fn to(self, path: &str, trusted: bool) -> Option<Visibility> {
        (self.path == path && self.trusted == trusted).then_some(self.who)
    }
}

/// Called once with the answer, or with `None` when the person allows nothing. The question is gone
/// by then.
type Answered = Box<dyn FnOnce(Option<Allowed>, &mut Window, &mut App)>;

/// Which of the three lines is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sees {
    Nobody,
    Some,
    All,
}

/// The question that shows.
struct Asked {
    about: AboutFolder,
    /// Which one it is of those of this run. Another question has another id, so that the answer
    /// to one is never taken for another's.
    number: u64,
    sees: Sees,
    some: BTreeSet<usize>,
    /// How often the person chose something else: what they allow is seen for a second first.
    chosen: u64,
    answered: Option<Answered>,
    /// What had the keyboard.
    before: Option<FocusHandle>,
}

#[derive(Default)]
struct Showing {
    asked: u64,
    now: Option<(AnyWindowHandle, Entity<Asked>)>,
}

impl Global for Showing {}

/// Asks the person whether they trust the folder and who may see its project, or only the second
/// when they trust it. Returns whether it is asked: not while another question shows. Only what the
/// person just did may ask.
pub fn trust(
    about: AboutFolder,
    answered: impl FnOnce(Option<Allowed>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if is_asking(cx) {
        return false;
    }
    let number = {
        let showing = cx.default_global::<Showing>();
        showing.asked += 1;
        showing.asked
    };
    let before = window.focused(cx);
    let asked = cx.new(|_| Asked::new(about, number, Box::new(answered), before));
    cx.default_global::<Showing>().now = Some((window.window_handle(), asked));
    window.refresh();
    true
}

/// Whether a question shows, in any window that is still open.
pub fn is_asking(cx: &App) -> bool {
    let now = cx
        .try_global::<Showing>()
        .and_then(|showing| showing.now.as_ref());
    now.is_some_and(|(window, _)| cx.windows().contains(window))
}

/// `root`, all that a window shows, with the window's question over it. While one shows, a screen
/// reader finds nothing else, and no listener of `root` hears a key first ([`layers::ground`]).
pub fn over<R: ParentElement + IntoElement>(
    root: R,
    window: &Window,
    cx: &App,
) -> impl IntoElement + use<R> {
    layers::ground(root.children(shown(window, cx)))
}

/// The question of this window.
fn shown(window: &Window, cx: &App) -> Option<Entity<Asked>> {
    let (of, asked) = cx.try_global::<Showing>()?.now.as_ref()?;
    (*of == window.window_handle()).then(|| asked.clone())
}

/// Takes the question of this window away, if there is one: nothing is allowed. It is for what the
/// question was asked for being gone.
pub fn withdraw(window: &mut Window, cx: &mut App) {
    if let Some(asked) = shown(window, cx) {
        Asked::ends(&asked, false, window, cx);
    }
}

impl Asked {
    fn new(
        about: AboutFolder,
        number: u64,
        answered: Answered,
        before: Option<FocusHandle>,
    ) -> Self {
        // Whoever trusts a folder now chooses anew: what was shared of it before is not the start.
        let start = if about.trusted {
            &about.who
        } else {
            &Visibility::Core
        };
        let named = |one: &Choosable| match start {
            Visibility::Chosen(chosen) => chosen.installations().contains(&one.installation),
            _ => false,
        };
        let plugins = about.plugins.iter().enumerate();
        let some: BTreeSet<_> = plugins
            .filter(|(_, one)| named(one))
            .map(|(n, _)| n)
            .collect();
        let sees = match start {
            Visibility::All => Sees::All,
            Visibility::Chosen(_) if !some.is_empty() => Sees::Some,
            _ => Sees::Nobody,
        };
        Self {
            about,
            number,
            sees,
            some,
            chosen: 0,
            answered: Some(answered),
            before,
        }
    }

    /// Who may see the project, by what is chosen now.
    fn who(&self) -> Visibility {
        let one = |n: &usize| {
            self.about
                .plugins
                .get(*n)
                .map(|one| one.installation.clone())
        };
        match self.sees {
            Sees::Nobody => Visibility::Core,
            Sees::All => Visibility::All,
            // None of them, or a choice that no list may hold: nobody.
            Sees::Some => Chosen::new(self.some.iter().filter_map(one).collect())
                .map_or(Visibility::Core, Visibility::Chosen),
        }
    }

    /// The question goes, once, with the person's answer: whether they allow what it says.
    fn ends(asked: &Entity<Self>, allows: bool, window: &mut Window, cx: &mut App) {
        let (answered, answer, before) = asked.update(cx, |asked, _| {
            let answer = Allowed::new(&asked.about, asked.who());
            (asked.answered.take(), answer, asked.before.take())
        });
        let Some(answered) = answered else {
            return;
        };
        let showing = cx.default_global::<Showing>();
        showing.now.take_if(|(_, now)| now == asked);
        if let Some(before) = before {
            window.focus(&before, cx);
        }
        window.refresh();
        answered(allows.then_some(answer), window, cx);
    }

    /// The three lines of who may see the project, and the plugins below the second.
    fn who_sees(&self, tr: Tr, m: Metrics, cx: &Context<Self>) -> AnyElement {
        let line = |sees: Sees, id: &'static str, label: Msg| {
            let view = cx.weak_entity();
            one_of(id, tr.t(label), self.sees == sees).on_choose(move |_, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.sees = sees;
                    this.chosen += 1;
                    cx.notify();
                });
            })
        };
        let none = self.about.plugins.is_empty();
        let some = line(Sees::Some, "asks-sees-chosen", Msg::AsksSeesChosen)
            .disabled(none)
            .when(none, |line| line.detail(tr.t(Msg::AsksNoPlugin)));
        let plugins = self.about.plugins.iter().enumerate();
        let plugins = plugins.filter(|_| self.sees == Sees::Some);
        let plugins = plugins.map(|(n, one)| self.plugin(n, one, tr, cx));
        let nobody = line(Sees::Nobody, "asks-sees-nobody", Msg::AsksSeesNobody);
        let all = line(Sees::All, "asks-sees-all", Msg::AsksSeesAll);
        let plugins = (!none).then(|| div().pl(m.px(23.0)).children(plugins));
        let lines = [nobody, some].map(IntoElement::into_any_element);
        let lines = lines
            .into_iter()
            .chain(plugins.map(IntoElement::into_any_element))
            .chain([all.into_any_element()]);
        let about = tr.t(Msg::AsksWhoSees);
        if !self.about.trusted {
            return choices("asks-sees", about)
                .children(lines)
                .into_any_element();
        }
        // The title asks it already: here only assistive technology hears it.
        div()
            .automation_id("asks-sees")
            .accessible(Role::Group, about)
            .flex()
            .flex_col()
            .gap(m.px(2.0))
            .children(lines)
            .into_any_element()
    }

    /// The line of a plugin: the name that it gives itself, and below it what it cannot choose.
    fn plugin(
        &self,
        n: usize,
        one: &Choosable,
        tr: Tr,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let chosen = self.some.contains(&n);
        let view = cx.weak_entity();
        let origin = origin(&one.installation, tr);
        any_of(
            format!("asks-plugin-{n}"),
            own_order(one.name.clone()),
            chosen,
        )
        .detail(joined(&[one.installation.plugin(), &origin], " · "))
        // A list has no more of them for one project.
        .disabled(!chosen && self.some.len() >= CHOSEN)
        .on_choose(move |on, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if on {
                    this.some.insert(n);
                } else {
                    this.some.remove(&n);
                }
                this.chosen += 1;
                cx.notify();
            });
        })
    }
}

/// Where a plugin comes from: this computer, or the whole key of who published it.
fn origin(of: &PluginInstallation, tr: Tr) -> SharedString {
    match of.publisher().split_once(':') {
        Some((_, key)) => tr.f(Msg::PluginsProvenanceKey, &[key]),
        None => tr.t(Msg::PluginsProvenanceFolder),
    }
}

/// GeppIO's mark: its letter.
fn mark(m: Metrics, cx: &App) -> impl IntoElement + use<> {
    let t = geppui::theme(cx);
    div()
        .flex_none()
        .size(m.px(18.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(m.px(5.0))
        .bg(t.accent)
        .text_color(t.primary_foreground)
        .text_size(m.px(11.0))
        .line_height(m.px(18.0))
        .font_weight(css_weight(700.0))
        .child("G")
}

impl Render for Asked {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (m, tr) = (geppui::metrics(window, cx), tr(cx));
        let ends = |allows: bool| {
            let asked = cx.weak_entity();
            move |window: &mut Window, cx: &mut App| {
                if let Some(asked) = asked.upgrade() {
                    Self::ends(&asked, allows, window, cx);
                }
            }
        };
        let (id, title, allow) = if self.about.trusted {
            ("asks-who", Msg::AsksWhoSeesTitle, Msg::CommonSave)
        } else {
            ("asks-trust", Msg::AsksTrustTitle, Msg::AsksTrust)
        };
        let (refuse, accept) = (
            answer(tr.t(Msg::AsksNotNow), ends(false)),
            answer(tr.t(allow), ends(true)),
        );
        let mut asks = question(format!("{id}-{}", self.number), tr.t(title), refuse, accept)
            // 6 px over the title bar, where no plugin can draw: a sign that it is GeppIO's.
            .hangs_from(shell::HEADER as f32)
            .asks(mark(m, cx), tr.t(Msg::AsksWho))
            .subject(self.about.name.clone(), self.about.path.clone())
            .ready(tr.t(Msg::AsksReady))
            .see_first(tr.t(Msg::AsksSeeFirst))
            .revision(self.chosen);
        let lasts = match self.about.lasts {
            Lasts::ForGood => Msg::AsksRemembered,
            Lasts::OnThisDrive => Msg::AsksOnThisDrive,
            Lasts::NotRemembered => Msg::AsksNotRemembered,
        };
        for fact in [Msg::AsksPrograms, Msg::AsksInner, Msg::AsksSees, lasts] {
            asks = asks.fact(tr.t(fact));
        }
        asks.child(self.who_sees(tr, m, cx))
    }
}

#[cfg(test)]
mod tests;
