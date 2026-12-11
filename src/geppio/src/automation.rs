//! Deterministic hooks for visual comparisons, enabled only by `GEPPIO_TEST_*`:
//! a frozen clock inside a motion (`state@fraction`), scripted input scenarios and a
//! per-frame JSON-lines trace written inside the validated test profile.
use std::{fs::File, future::Future, io::Write as _, path::PathBuf, time::Duration};

use gpui::{App, Context, PathPromptOptions};

use crate::{
    options::{Freeze, Options, Script},
    regions::Frame,
    workbench::Workbench,
};

pub struct Trace {
    file: File,
    last_state: Option<String>,
}

impl Trace {
    /// A frame line while something animates. `motion` adds the painted rectangles of the
    /// drag picture and the drop flight (`[x, y, w, h]` in CSS px) for the motion traces;
    /// `hover` adds the eased hover progress of probed controls (`"hover":{"id":p}`); `pill`
    /// adds the app switcher's pill (`"pill":[x, w]`, CSS px from the track's inner edge).
    pub fn frame(
        &mut self,
        now: f64,
        f: &Frame,
        animating: bool,
        motion: &[(&str, geppui::Rect)],
        hover: &[(&str, f32)],
        pill: Option<(f32, f32)>,
    ) {
        if animating {
            let mut extra: String = motion
                .iter()
                .map(|(key, r)| format!(",\"{key}\":[{:.3},{:.3},{:.3},{:.3}]", r.x, r.y, r.w, r.h))
                .collect();
            if !hover.is_empty() {
                let entries: Vec<String> = hover
                    .iter()
                    .map(|(key, p)| format!("\"{key}\":{p:.4}"))
                    .collect();
                extra.push_str(&format!(",\"hover\":{{{}}}", entries.join(",")));
            }
            if let Some((x, w)) = pill {
                extra.push_str(&format!(",\"pill\":[{x:.3},{w:.3}]"));
            }
            let _ = writeln!(
                self.file,
                "{{\"t\":{now:.3},\"track\":{:.3},\"bottom\":{:.3},\"peekX\":{:.3},\"peekO\":{:.4},\"backdrop\":{:.4}{extra}}}",
                f.track, f.bottom, f.peek_x, f.peek_opacity, f.backdrop
            );
        }
    }
    pub fn event(&mut self, now: f64, event: &str) {
        let _ = writeln!(self.file, "{{\"t\":{now:.3},\"event\":\"{event}\"}}");
    }
    /// A state line, written only when it changed since the last one.
    pub fn state(&mut self, now: f64, state: &serde_json::Value) {
        let text = state.to_string();
        if self.last_state.as_deref() != Some(text.as_str()) {
            let _ = writeln!(self.file, "{{\"t\":{now:.3},\"state\":{text}}}");
            self.last_state = Some(text);
        }
    }
}

/// What a frame shows for the first time since the channel's last input, for the timed runs
/// (`stats` in `docs/development/testing.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// A document's text, opened into a new editor.
    Text,
    /// A Git status result: a new snapshot, or the failure that clears it.
    Git,
    /// The result of an Explorer operation, such as a folder's listing, once it ended.
    Explorer,
}

#[cfg(feature = "automation")]
impl Shown {
    /// Its name in the measuring commands' replies.
    pub fn key(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Git => "git",
            Self::Explorer => "explorer",
        }
    }
}

pub struct Automation {
    pub reduced_override: Option<bool>,
    /// The Workbench's last frame asked for another one: something it draws still moves.
    pub animating: bool,
    /// Frames the Workbench rendered, for the automation channel's report of a frame that
    /// did not come.
    pub renders: u64,
    /// The folder "Abrir pasta" opens without asking (`GEPPIO_TEST_PROJECT`).
    pub project: Option<PathBuf>,
    /// How long each replaced file holds its transaction before its checks (test profiles
    /// only).
    pub replace_hold: Option<std::time::Duration>,
    pub trace: Option<Trace>,
    /// The frames the window painted, for the automation channel's `stats` and its timed
    /// commands (test builds only).
    #[cfg(any(test, feature = "automation"))]
    pub paints: crate::channel::paint::Paints,
    freeze: Option<(Freeze, f64)>,
    script: Option<Script>,
}

impl Automation {
    pub fn new(options: &Options) -> Self {
        Self {
            reduced_override: options.reduced_motion,
            animating: false,
            renders: 0,
            project: options.project.clone(),
            replace_hold: options.replace_hold.map(std::time::Duration::from_millis),
            trace: options
                .trace
                .as_ref()
                .and_then(|p| File::options().write(true).create_new(true).open(p).ok())
                .map(|file| Trace {
                    file,
                    last_state: None,
                }),
            #[cfg(any(test, feature = "automation"))]
            paints: crate::channel::paint::Paints::default(),
            freeze: options.freeze,
            script: options.script,
        }
    }

    /// Keeps the hover of the rail's Settings gear (its 140ms icon scale) and the app
    /// switcher's pill readable while a trace is written, so its frame lines hold them
    /// (test builds: GeppUI keeps no probes elsewhere).
    pub fn watch(&self, cx: &mut App) {
        #[cfg(any(test, feature = "automation"))]
        if self.trace.is_some() {
            geppui::button::probe_hover("rail-settings", cx);
            geppui::segmented::probe_indicator(crate::app_host::SWITCHER, cx);
        }
        #[cfg(not(any(test, feature = "automation")))]
        let _ = cx;
    }

    /// A frame of the Workbench begins: the motion clock's time, and in test builds the
    /// start of the frame the paint marker times (`channel::paint`).
    pub fn frame(&self, cx: &App) -> f64 {
        #[cfg(any(test, feature = "automation"))]
        self.paints.began();
        geppui::now(cx)
    }

    /// The application now shows `what`: in test builds the next frame painted records it
    /// for the measuring command `stats` (`channel::paint`); any other build does nothing.
    pub fn shown(&self, what: Shown) {
        #[cfg(any(test, feature = "automation"))]
        self.paints.note(what);
        #[cfg(not(any(test, feature = "automation")))]
        let _ = what;
    }

    /// Records a frame the Workbench rendered, and whether it asked for another one.
    pub fn rendered(&mut self, animating: bool) {
        self.animating = animating;
        self.renders = self.renders.wrapping_add(1);
    }

    /// The Workbench's children for one frame: `layers` as they are, followed in test builds
    /// by the paint marker, which draws nothing and takes no space (`channel::paint`). Any
    /// other build holds no marker.
    pub fn marked(&self, layers: Vec<gpui::AnyElement>) -> Vec<gpui::AnyElement> {
        #[cfg(any(test, feature = "automation"))]
        let layers = {
            let mut layers = layers;
            layers.push(self.paints.marker());
            layers
        };
        layers
    }

    pub fn start(&mut self, regions: &mut crate::regions::Regions, cx: &mut Context<Workbench>) {
        if let Some((state, fraction)) = self.freeze.take() {
            // A frozen clock exists in test builds only.
            #[cfg(any(test, feature = "automation"))]
            freeze(state, fraction, regions, cx);
            #[cfg(not(any(test, feature = "automation")))]
            let _ = (state, fraction, &regions);
        }
        let Some(script) = self.script.take() else {
            return;
        };
        let steps: Vec<(u64, &'static str)> = match script {
            Script::CollapseInterrupt => vec![(1000, "toggle"), (170, "toggle"), (900, "quit")],
            Script::CollapseFull => vec![(1000, "toggle"), (700, "toggle"), (700, "quit")],
            Script::Peek => vec![
                (1000, "collapse"),
                (600, "open"),
                (700, "close"),
                (600, "quit"),
            ],
            Script::PeekInterrupt => vec![
                (1000, "collapse"),
                (600, "open"),
                (100, "close"),
                (700, "quit"),
            ],
            Script::Bottom => vec![(1000, "bottom"), (700, "bottom"), (700, "quit")],
            Script::Theme => vec![(1000, "theme"), (500, "quit")],
            // Workbench → Code, then back, through the switcher's own path.
            Script::AppSwitch => vec![
                (1000, "app:geppio-code"),
                (1000, "app:workbench"),
                (1000, "quit"),
            ],
        };
        cx.spawn(async move |this, cx| {
            for (wait, action) in steps {
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                if action == "quit" {
                    cx.update(|cx| cx.quit());
                    return;
                }
                let _ = this.update(cx, |this, cx| {
                    let now = geppui::now(cx);
                    if let Some(trace) = this.automation.trace.as_mut() {
                        trace.event(now, action);
                    }
                    match action {
                        "toggle" => this.toggle_sidebar(cx),
                        "collapse" => {
                            this.toggle_sidebar(cx);
                            this.regions.block_peek = false;
                        }
                        "open" => this.regions.open_peek(),
                        "close" => this.regions.close_peek(),
                        "bottom" => {
                            if let Some(p) = this.regions.toggle_bottom() {
                                this.publish(p, cx);
                            }
                        }
                        "theme" => this.toggle_theme(cx),
                        _ => {
                            if let Some(id) = action.strip_prefix("app:") {
                                this.switcher_select(id, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

/// The folder "Abrir pasta" opens: the test project (`GEPPIO_TEST_PROJECT`) when there is
/// one, else the one picked in the system's folder dialog, which keeps its own title; its
/// confirm button reads "Abrir pasta" in the current language.
pub fn pick_folder(
    test: Option<PathBuf>,
    cx: &mut App,
) -> impl Future<Output = Option<PathBuf>> + 'static {
    let dialog = test.is_none().then(|| {
        let prompt = crate::i18n::tr(cx).t(crate::i18n::Msg::ExplorerOpenFolder);
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        })
    });
    async move {
        match dialog {
            None => test,
            Some(dialog) => match dialog.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => paths.into_iter().next(),
                _ => None,
            },
        }
    }
}

impl Workbench {
    /// The trace's frame line (`GEPPIO_TEST_TRACE` only): the regions, the dragged picture
    /// and the drop flight, the rail gear's hover and the app switcher's pill.
    pub(crate) fn trace_frame(&mut self, now: f64, frame: &Frame, animating: bool, cx: &App) {
        if self.automation.trace.is_none() {
            return;
        }
        let reduced = geppui::appearance(cx).reduced_motion;
        let mut motion = Vec::new();
        if let Some(g) = self
            .edit
            .board
            .drag
            .as_ref()
            .filter(|g| g.lifted && !g.resizing())
        {
            motion.push(("picture", g.picture(now, reduced)));
        }
        if let Some(f) = self.edit.board.flight.as_ref() {
            motion.push(("flight", f.tween.at(now)));
        }
        // The theme toggle's icon hover (GeppUI's own animation frames): its progress
        // joins the frame lines, and it alone also writes them.
        // The app switcher's pill (x and width from the track's inner edge, CSS px). GeppUI
        // keeps both probes in test builds only.
        #[cfg(any(test, feature = "automation"))]
        let (hover, pill) = (
            geppui::button::probed_hover("rail-settings", now, cx),
            geppui::segmented::probed_indicator(crate::app_host::SWITCHER, now, cx)
                .map(|p| (p.x, p.width, p.animating)),
        );
        #[cfg(not(any(test, feature = "automation")))]
        let (hover, pill) = (None::<(f32, bool)>, None::<(f32, f32, bool)>);
        let hover_animating = hover.is_some_and(|(_, a)| a);
        let hover: Vec<(&str, f32)> = hover
            .map(|(p, _)| ("rail-settings", p))
            .into_iter()
            .collect();
        let pill_animating = pill.is_some_and(|p| p.2);
        if let Some(trace) = self.automation.trace.as_mut() {
            trace.frame(
                now,
                frame,
                animating || hover_animating || pill_animating,
                &motion,
                &hover,
                pill.map(|p| (p.0, p.1)),
            );
        }
    }
}

/// Freezes the motion clock inside the motion `state` at `fraction` of its duration
/// (`GEPPIO_TEST_FREEZE`, test builds only).
#[cfg(any(test, feature = "automation"))]
fn freeze(
    state: Freeze,
    fraction: f64,
    regions: &mut crate::regions::Regions,
    cx: &mut Context<Workbench>,
) {
    geppui::appearance_mut(cx).clock.freeze(Some(0.0));
    regions.sample(0.0);
    let span = match state {
        Freeze::Collapse => {
            let _ = regions.toggle_sidebar();
            geppui::motion::duration::REGION
        }
        Freeze::Expand => {
            *regions = crate::regions::Regions::new(
                regions.sidebar_width,
                regions.bottom_height,
                true,
                regions.bottom_collapsed,
            );
            regions.sample(0.0);
            let _ = regions.toggle_sidebar();
            geppui::motion::duration::REGION
        }
        Freeze::Peek => {
            *regions = crate::regions::Regions::new(
                regions.sidebar_width,
                regions.bottom_height,
                true,
                regions.bottom_collapsed,
            );
            regions.sample(0.0);
            regions.open_peek();
            geppui::motion::duration::REGION
        }
        Freeze::Bottom => {
            let _ = regions.toggle_bottom();
            geppui::motion::duration::REGION
        }
    };
    regions.sample(0.0);
    geppui::appearance_mut(cx)
        .clock
        .freeze(Some(span * fraction));
}
