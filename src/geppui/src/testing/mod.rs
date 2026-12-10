//! View tests: real views in a window of the UI framework's test platform, with no OS window
//! and no GPU. A test opens a root view, finds elements by automation id
//! ([`crate::automation`]), sends keys and pointer input, drives time and asserts on state.
//!
//! ```text
//! #[gpui::test]
//! fn saving_marks_the_form_clean(cx: &mut gpui::TestAppContext) {
//!     let mut view = ViewTest::open(cx, (320.0, 200.0), |_, cx| Form::new(cx));
//!     view.click("form-save");
//!     assert!(view.read(|form, _| form.clean()));
//! }
//! ```
//!
//! Rules:
//! - Address elements by automation id, never by coordinates: [`ViewTest::bounds`] exists for
//!   the kit's own pointer input and for assertions about presence, not for layout numbers.
//! - Drive time with [`ViewTest::advance`], never sleep. Timers fire only when the clock
//!   advances; motion moves only when GeppUI's clock does.
//! - Never minimize or maximize the window: the test platform implements neither.
//!
//! The window has scale 1.0 and GeppUI is installed with the light theme, zoom 1, reduced
//! motion on and its motion clock driven by the test, starting at 0 ms ([`appearance`],
//! [`crate::Clock::drive`]), and with the default keymap unless the test gives its own
//! ([`ViewTest::open_with_keymap`]). The window opens not active: a test of what a view does
//! only in the active window (a caret that blinks) makes it so with [`ViewTest::activate`].
//! The test platform's text system gives fixed glyph metrics, so assert on ids and state, not
//! on text widths. Its application context takes no asset source, so icons and images are
//! laid out but not drawn.
//!
//! Counted work: a test of what a view costs counts it and never times it. A view at rest
//! passes [`ViewTest::assert_quiet`] (no task queued, no timer armed, no frame asked for);
//! [`ViewTest::frames_requested`] counts the frames a view asks for,
//! [`ViewTest::fire_timers`] the timers it armed, [`ViewTest::shaped_lines`] the lines the
//! text system really shaped (in an application made by [`counted`]) and a [`RenderProbe`]
//! what a view bumps it for: renders, rows built. A view that keeps a timer the test names
//! is held to [`ViewTest::assert_quiet_except_timers`], and [`ViewTest::elapse`] moves time
//! without a redraw, to see what a view draws by itself. A counted budget is an exact
//! number with no margin, and reads no clock.
//!
//! Built for this crate's tests and, with the `test-support` feature, for other crates'
//! tests; never part of a shipped build. Elements are found through the bounds the framework
//! records in debug builds, so view tests run in the default (debug) test profile.
mod ids;
mod probe;
mod shaping;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_work;
mod work;

use std::time::Duration;

pub(crate) use ids::note_id;
pub use probe::RenderProbe;
pub use shaping::counted;
pub use work::FiredTimers;

use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, InputEvent, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, MouseButton, Pixels, Render, SharedString, TestAppContext, VisualTestContext,
    Window, px, size,
};

use crate::{Appearance, Keymap, ThemeName};

/// Rounds of animation-frame callbacks one [`ViewTest::settle`] delivers at most. A motion
/// waits for the test to move the clock and asks for frames until then; a few rounds let a
/// view finish the work it defers by a frame (a popover measuring itself, then placing
/// itself).
const FRAME_ROUNDS: usize = 4;

/// GeppUI's appearance in view tests: light theme, zoom 1, reduced motion on and the motion
/// clock driven by the test from 0 ms.
pub fn appearance() -> Appearance {
    let mut appearance = Appearance::new(ThemeName::Light);
    appearance.reduced_motion = true;
    appearance.clock.drive(0.0);
    appearance
}

/// A root view open in a test window, driven by automation id.
pub struct ViewTest<V: 'static> {
    cx: VisualTestContext,
    view: Entity<V>,
    window: AnyWindowHandle,
    /// The frame callbacks [`ViewTest::settle`] delivered so far.
    frames: usize,
}

impl<V: Render + 'static> ViewTest<V> {
    /// Installs GeppUI ([`appearance`] and the default keymap, [`Keymap::defaults`]), then
    /// opens a `width × height` (logical pixels) window at scale 1.0 whose root view `build`
    /// makes, and settles it.
    pub fn open(
        cx: &mut TestAppContext,
        size: (f32, f32),
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> Self {
        Self::open_with_keymap(cx, &Keymap::defaults(), size, build)
    }

    /// [`ViewTest::open`] with `keymap` instead of the default one.
    pub fn open_with_keymap(
        cx: &mut TestAppContext,
        keymap: &Keymap,
        (width, height): (f32, f32),
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> Self {
        cx.update(|cx| {
            crate::init(cx, appearance());
            keymap
                .install(cx)
                .expect("a test keymap is valid: its keystrokes and contexts parse");
        });
        let window = cx.open_window(size(px(width), px(height)), build);
        let view = window
            .root(cx)
            .expect("a window opened by the test has its root view");
        let window = AnyWindowHandle::from(window);
        let cx = VisualTestContext::from_window(window, cx);
        // The test platform opens windows at scale 2.
        cx.simulate_scale_factor_change(1.0);
        let mut test = Self {
            cx,
            view,
            window,
            frames: 0,
        };
        test.settle();
        test
    }
}

impl<V: 'static> ViewTest<V> {
    /// The root view.
    pub fn view(&self) -> &Entity<V> {
        &self.view
    }

    /// The window's context, for what the kit does not cover.
    pub fn cx(&mut self) -> &mut VisualTestContext {
        &mut self.cx
    }

    /// Reads the root view.
    pub fn read<R>(&self, f: impl FnOnce(&V, &App) -> R) -> R {
        self.cx.read(|cx| f(self.view.read(cx), cx))
    }

    /// Updates the root view, then settles.
    pub fn update<R>(&mut self, f: impl FnOnce(&mut V, &mut Window, &mut Context<V>) -> R) -> R {
        let view = self.view.clone();
        let result = self
            .cx
            .update(|window, cx| view.update(cx, |view, cx| f(view, window, cx)));
        self.settle();
        result
    }

    /// Changes GeppUI's appearance (for example reduced motion off), redraws and settles.
    pub fn update_appearance(&mut self, f: impl FnOnce(&mut Appearance)) {
        self.cx.update(|window, cx| {
            f(cx.global_mut::<Appearance>());
            window.refresh();
        });
        self.settle();
    }

    /// Makes the window the active one, as when a person turns to it, then settles. A test
    /// window opens not active and stays so until a test activates it; one window of a test
    /// is active at a time, so activating this one makes the one that was stop being so.
    /// The framework draws a window again when its activation changes: a probe that counts
    /// renders is read after this call, not across it.
    pub fn activate(&mut self) {
        self.cx.update(|window, _| window.activate_window());
        self.settle();
    }

    /// Makes the window stop being the active one, as when a person turns to another
    /// program, then settles. The window is drawn again, as for [`ViewTest::activate`].
    pub fn deactivate(&mut self) {
        self.cx.deactivate_window();
        self.settle();
    }

    /// The bounds of the element `id` in the last frame. Panics, listing the ids on screen,
    /// when no element has it.
    pub fn bounds(&mut self, id: &str) -> Bounds<Pixels> {
        match self.find(id) {
            Some(bounds) => bounds,
            None => self.missing(id),
        }
    }

    /// Whether an element with the automation id `id` was drawn in the last frame.
    pub fn exists(&mut self, id: &str) -> bool {
        self.find(id).is_some()
    }

    /// The automation ids drawn in the last frame, in order.
    pub fn ids(&mut self) -> Vec<&'static str> {
        ids::known()
            .into_iter()
            .filter(|id| self.cx.debug_bounds(id).is_some())
            .collect()
    }

    /// Every element with an automation id that the last frame drew, with its bounds, role,
    /// name and states, in paint order; a duplicate id appears twice
    /// ([`crate::automation::elements`]).
    #[cfg(any(test, feature = "automation"))]
    pub fn elements(&mut self) -> Vec<crate::automation::Shown> {
        self.cx
            .update(|window, _| crate::automation::elements(window))
    }

    /// The registered GeppUI control that holds focus ([`crate::focus::focused`]).
    pub fn focused_control(&mut self) -> Option<SharedString> {
        self.cx
            .update(|window, cx| crate::focus::focused(window, cx))
    }

    /// Moves the pointer over the centre of `id`, then settles.
    pub fn hover(&mut self, id: &str) {
        let at = self.bounds(id).center();
        self.cx
            .simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
        self.settle();
    }

    /// Clicks the centre of `id` with the primary button, then settles. The press is aimed
    /// as [`ViewTest::drag`]'s is: the pointer moves to the centre and the window settles,
    /// and when `id` then moved, went or takes no room the click panics instead of pressing
    /// whatever is there. Only `id`'s bounds are compared: an element drawn over it is not
    /// detected.
    pub fn click(&mut self, id: &str) {
        let at = self.aim(id);
        self.cx.simulate_click(at, Modifiers::none());
        self.settle();
    }

    /// Drags `id` with the primary button: presses at its centre, moves through each offset
    /// of `path` (logical pixels from that centre) with the button held, settling after
    /// each move, and releases at the last one; then settles. Before the press the pointer
    /// moves to the centre and the window settles, and when `id` then moved, went or takes
    /// no room the drag panics instead of pressing whatever is there; only `id`'s bounds are
    /// compared.
    pub fn drag(&mut self, id: &str, path: &[(f32, f32)]) {
        let start = self.aim(id);
        let at = |(dx, dy): (f32, f32)| gpui::point(start.x + px(dx), start.y + px(dy));
        self.cx
            .simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        self.settle();
        for step in path {
            self.cx
                .simulate_mouse_move(at(*step), MouseButton::Left, Modifiers::none());
            self.settle();
        }
        let end = path.last().map_or(start, |step| at(*step));
        self.cx
            .simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        self.settle();
    }

    /// Presses and releases space-separated keystrokes, for example `"ctrl-z"` or
    /// `"down down enter"`, then settles. The release matters to an element that acts when
    /// a key comes back up.
    pub fn press(&mut self, keystrokes: &str) {
        let os = self.cx.read(|cx| cx.platform_info().os);
        for source in keystrokes.split_whitespace() {
            let keystroke = Keystroke::parse_with_os(source, os)
                .expect("keystrokes are written like `ctrl-z`, `shift-tab` or `enter`");
            let down = keystroke.clone();
            self.cx
                .update(|window, cx| window.dispatch_keystroke(down, cx));
            self.cx.run_until_parked();
            self.cx.update(|window, cx| {
                window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx)
            });
            self.cx.run_until_parked();
        }
        self.settle();
    }

    /// Presses `keystroke` and keeps it held: the press, then `repeats` auto-repeated
    /// key-downs (the key event's held flag set), then the release; then settles.
    pub fn press_held(&mut self, keystroke: &str, repeats: usize) {
        let os = self.cx.read(|cx| cx.platform_info().os);
        let keystroke = Keystroke::parse_with_os(keystroke, os)
            .expect("keystrokes are written like `ctrl-z`, `shift-tab` or `enter`");
        for is_held in std::iter::once(false).chain(std::iter::repeat_n(true, repeats)) {
            let down = KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            };
            self.cx
                .update(|window, cx| window.dispatch_event(down.to_platform_input(), cx));
            self.cx.run_until_parked();
        }
        self.cx.update(|window, cx| {
            window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx)
        });
        self.settle();
    }

    /// Types `text` into the focused element, one keystroke per character, then settles.
    pub fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.settle();
    }

    /// Moves time forward by `by`: GeppUI's motion clock first, then the executor's clock,
    /// which fires the timers due by then. Redraws and settles.
    pub fn advance(&mut self, by: Duration) {
        self.cx.update(|window, cx| {
            let clock = &mut cx.global_mut::<Appearance>().clock;
            let at = clock.now() + by.as_nanos() as f64 / 1_000_000.0;
            clock.drive(at);
            window.refresh();
        });
        self.cx.executor().advance_clock(by);
        self.settle();
    }

    /// Runs the pending tasks and delivers the animation frames views asked for, so the
    /// window shows the current state. Never moves time.
    pub fn settle(&mut self) {
        self.cx.run_until_parked();
        for _ in 0..FRAME_ROUNDS {
            let delivered = self.cx.update(|window, cx| window.simulate_next_frame(cx));
            if delivered == 0 {
                break;
            }
            self.frames += delivered;
            self.cx.run_until_parked();
        }
    }

    fn find(&mut self, id: &str) -> Option<Bounds<Pixels>> {
        let id = ids::interned(id)?;
        self.cx.debug_bounds(id)
    }

    #[expect(
        clippy::panic,
        reason = "test support: a missing element fails the test with the ids on screen"
    )]
    fn missing(&mut self, id: &str) -> ! {
        let shown = self.ids();
        let list = if shown.is_empty() {
            "none".to_owned()
        } else {
            shown.join(", ")
        };
        panic!("no element with automation id `{id}` on screen; ids on screen: {list}")
    }

    /// Moves the pointer over the centre of `id` and settles, and returns that point when
    /// `id`'s bounds in the frame drawn then still hold it.
    fn aim(&mut self, id: &str) -> gpui::Point<Pixels> {
        let aimed = self.bounds(id);
        let at = aimed.center();
        self.cx
            .simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
        self.settle();
        let now = self.find(id);
        if !now.is_some_and(|bounds| bounds.contains(&at)) {
            self.missed(id, aimed, now);
        }
        at
    }

    #[expect(
        clippy::panic,
        reason = "test support: a press that would miss its target fails the test instead of \
                  pressing another element"
    )]
    fn missed(&mut self, id: &str, aimed: Bounds<Pixels>, now: Option<Bounds<Pixels>>) -> ! {
        let now = now.map_or_else(
            || "it is no longer on screen".to_owned(),
            |bounds| format!("it is at {bounds:?}"),
        );
        panic!(
            "`{id}` is not under the pointer for the press: the press aimed at {:?}, the \
             centre of {aimed:?} in the last frame, and after the pointer moved there {now}",
            aimed.center()
        )
    }
}
