//! Deterministic hooks for visual comparisons, enabled only by `GEPPIO_TEST_*`:
//! a frozen clock inside a motion (`state@fraction`), scripted input scenarios and a
//! per-frame JSON-lines trace written inside the validated test profile.
use std::{fs::File, io::Write as _, time::Duration};

use geppui::{Appearance, motion::duration};
use gpui::Context;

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

pub struct Automation {
    pub reduced_override: Option<bool>,
    /// How long each replaced file holds its transaction before its checks (test profiles
    /// only).
    pub replace_hold: Option<std::time::Duration>,
    pub trace: Option<Trace>,
    freeze: Option<(Freeze, f64)>,
    script: Option<Script>,
}

impl Automation {
    pub fn new(options: &Options) -> Self {
        Self {
            reduced_override: options.reduced_motion,
            replace_hold: options.replace_hold.map(std::time::Duration::from_millis),
            trace: options
                .trace
                .as_ref()
                .and_then(|p| File::options().write(true).create_new(true).open(p).ok())
                .map(|file| Trace {
                    file,
                    last_state: None,
                }),
            freeze: options.freeze,
            script: options.script,
        }
    }

    pub fn start(&mut self, regions: &mut crate::regions::Regions, cx: &mut Context<Workbench>) {
        if let Some((state, fraction)) = self.freeze.take() {
            cx.global_mut::<Appearance>().clock.freeze(Some(0.0));
            regions.sample(0.0);
            let span = match state {
                Freeze::Collapse => {
                    let _ = regions.toggle_sidebar();
                    duration::REGION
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
                    duration::REGION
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
                    duration::REGION
                }
                Freeze::Bottom => {
                    let _ = regions.toggle_bottom();
                    duration::REGION
                }
            };
            regions.sample(0.0);
            cx.global_mut::<Appearance>()
                .clock
                .freeze(Some(span * fraction));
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
            // Bancada → Code, then back, through the switcher's own path.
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
