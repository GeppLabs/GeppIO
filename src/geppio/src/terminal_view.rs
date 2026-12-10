//! The first-party terminal of this window: one session
//! shared by GeppIO Code's Bottom card and the `host:terminal` widget, drawn where it shows.
//!
//! - [`Terminal`] owns the emulator (`alacritty_terminal`'s grid and parser: `Term`, the vte
//!   `Processor`, 2,000 lines of scrollback and the selection; never its `tty` module), the
//!   phases ([`TerminalState`]) and the native session ([`Process`]). A task wakes on the
//!   session's [`Signal`] and feeds the emulator one page at a time.
//! - [`TerminalGrid`] draws the grid with GPUI: Consolas 13px scaled with the page zoom,
//!   cells measured from the font (a 15px row rounded up to device pixels), the
//!   palette (16 ANSI colours, 256 and truecolor), bold (bright ANSI colours),
//!   italic, underline, strikethrough, dim, inverse, the block cursor (outlined while
//!   unfocused or once the session ended), the selection and the strip left below the
//!   last row (clipped to the card's rounded corners).
//!   It fits the emulator (and a running pseudoconsole) to its size, takes the wheel
//!   (scrollback, or cursor keys on the alternate screen), the pointer selection and the
//!   text input path (IME included). The overlay scrollbar ([`model::scrollbar`])
//!   shows over the right edge while the pointer is over the terminal, while dragged and
//!   shortly after a scroll; its slider drags and its track jumps. A program that enables
//!   mouse reporting receives the pointer instead ([`model::mouse`]; Shift keeps the
//!   selection).
//! - The toolbar, the feedback line and the start (shell, environment and the revalidated
//!   project folder, off the UI thread) belong to the [`Workbench`], which knows the project.
//! - Keystrokes (`geppio_core::terminal::keys`): Ctrl+Shift+C copies, Ctrl+V
//!   pastes (bracketed when the shell asks), OSC 52 has no effect, and the window's menu
//!   accelerators stay the window's.
//!
//! Paths stay in the session (the toolbar's tooltip shows the startup folder); traces see
//! the phase, the shell's name, the size and the exit code only.
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb};

use geppio_core::explorer::{NodeId, RootGrant};
use geppio_core::terminal::{
    self as model, InputBudget, Phase, Shell, TerminalState,
    keys::{self, Key},
    mouse::{self, Action as MouseAction, Button as MouseReportButton, Protocol},
    scrollbar,
};
use geppio_platform::PtySpec;
use geppui::{Accessible, AutomationId, Brightness, Metrics, Theme, button, css_weight, titled};
use gpui::{
    AnyElement, App, BorderStyle, Bounds, ClipboardItem, ContentMask, Context, Corners,
    CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Font, FontFeatures, FontStyle, FontWeight, GlobalElementId,
    Hitbox, HitboxBehavior, Hsla, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, ScrollDelta, ScrollEvent, ShapedLine, SharedString,
    StatefulInteractiveElement, StrikethroughStyle, Style, Styled, Subscription, Task, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, outline, point,
    prelude::FluentBuilder, px, relative, size,
};

use crate::i18n::Msg;
use crate::terminal_ed::TerminalHandler;
use crate::terminal_session::{Process, Queued, Signal};
use crate::workbench::Workbench;

/// The font family (`Consolas, monospace`) and size.
const FONT_FAMILY: &str = "Consolas";
const FONT_SIZE: f32 = 13.0;
/// The row for Consolas 13px, in CSS px; it is rounded up to whole device pixels.
const CELL_HEIGHT: f32 = 15.0;
/// The cell's advance is measured at this multiple of the font size (no hinting) and scaled.
const MEASURE_SCALE: f32 = 64.0;
/// One line of the system wheel setting is 100/3 CSS px.
const WHEEL_LINE: f32 = 100.0 / 3.0;
/// How often the start looks again while the Explorer holds its grant, and for how long.
const GRANT_POLL: Duration = Duration::from_millis(25);
const GRANT_WAIT: Duration = Duration::from_secs(5);
/// The danger colour of a failed status item (`var(--color-danger, #e66b6b)`).
const DANGER: u32 = 0xe66b6b;

// ---- palette -----------------------------------------------------------------------------

/// The default ANSI colours.
const ANSI: [u32; 16] = [
    0x2e3436, 0xcc0000, 0x4e9a06, 0xc4a000, 0x3465a4, 0x75507b, 0x06989a, 0xd3d7cf, 0x555753,
    0xef2929, 0x8ae234, 0xfce94f, 0x729fcf, 0xad7fa8, 0x34e2e2, 0xeeeeec,
];

/// The session's theme, plus the colours of the strip
/// below the last row (the viewport's black and its scrollbar column).
#[derive(Clone, Copy, Debug)]
struct Palette {
    background: u32,
    foreground: u32,
    cursor: u32,
    /// The default cursor accent.
    cursor_accent: u32,
    /// `#709ad866`.
    selection: Hsla,
    strip: u32,
    strip_end: u32,
}

impl Palette {
    fn of(dark: bool) -> Self {
        if dark {
            Self {
                background: 0x141922,
                foreground: 0xe2e8f0,
                cursor: 0xe2e8f0,
                cursor_accent: 0x000000,
                selection: rgba(0x709ad8, 0x66 as f32 / 255.0),
                strip: 0x000000,
                strip_end: 0x2c2c2c,
            }
        } else {
            Self {
                background: 0xffffff,
                foreground: 0x202838,
                cursor: 0x202838,
                cursor_accent: 0x000000,
                selection: rgba(0x709ad8, 0x66 as f32 / 255.0),
                strip: 0x000000,
                strip_end: 0xfcfcfc,
            }
        }
    }
}

fn rgba(hex: u32, alpha: f32) -> Hsla {
    let mut color: Hsla = gpui::rgb(hex).into();
    color.a = alpha;
    color
}

fn hex(rgb: Rgb) -> u32 {
    u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b)
}

fn to_rgb(hex: u32) -> Rgb {
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

/// The 256-colour table: the ANSI colours, the 6×6×6 cube and the grey ramp.
fn indexed(i: u8) -> u32 {
    match i {
        0..=15 => ANSI[usize::from(i)],
        16..=231 => {
            const LEVELS: [u32; 6] = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
            let i = u32::from(i - 16);
            LEVELS[(i / 36) as usize] << 16
                | LEVELS[(i / 6 % 6) as usize] << 8
                | LEVELS[(i % 6) as usize]
        }
        _ => {
            let v = 8 + u32::from(i - 232) * 10;
            v << 16 | v << 8 | v
        }
    }
}

/// A colour of the emulator: the shell's overrides (OSC 4/10/11) first, then the palette.
/// `bold` draws ANSI colours 0–7 in their bright variant.
fn resolve(color: Color, bold: bool, overrides: &Colors, pal: &Palette) -> u32 {
    let index = match color {
        Color::Spec(rgb) => return hex(rgb),
        Color::Indexed(i) => usize::from(if bold && i < 8 { i + 8 } else { i }),
        Color::Named(named) => {
            let n = named as usize;
            if n < 8 && bold { n + 8 } else { n }
        }
    };
    if let Some(rgb) = overrides[index] {
        return hex(rgb);
    }
    match index {
        0..=255 => indexed(index as u8),
        i if i == NamedColor::Background as usize => pal.background,
        i if i == NamedColor::Cursor as usize => pal.cursor,
        i if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) => {
            ANSI[i - NamedColor::DimBlack as usize]
        }
        _ => pal.foreground,
    }
}

// ---- emulator ----------------------------------------------------------------------------

/// The emulator's size.
#[derive(Clone, Copy)]
struct GridSize {
    cols: u16,
    rows: u16,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        usize::from(self.rows)
    }
    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }
    fn columns(&self) -> usize {
        usize::from(self.cols)
    }
}

/// Collects what the emulator asks of the shell (device and colour reports).
#[derive(Clone, Default)]
struct Listener(Rc<RefCell<Vec<TermEvent>>>);

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        if matches!(
            event,
            TermEvent::PtyWrite(_)
                | TermEvent::ColorRequest(..)
                | TermEvent::TextAreaSizeRequest(_)
        ) {
            self.0.borrow_mut().push(event);
        }
    }
}

fn emulator(cols: u16, rows: u16, listener: Listener) -> Term<Listener> {
    let config = Config {
        scrolling_history: model::SCROLLBACK,
        // OSC 52 must neither read nor write the owner's clipboard.
        osc52: Osc52::Disabled,
        ..Config::default()
    };
    Term::new(config, &GridSize { cols, rows }, listener)
}

/// The grid as it was last painted: the pointer and the IME map through it.
#[derive(Clone, Copy, Debug)]
struct Geometry {
    origin: Point<Pixels>,
    cell: gpui::Size<Pixels>,
}

/// A pointer selection in progress.
#[derive(Clone, Copy, Debug)]
struct Drag {
    start: Point<Pixels>,
    moved: bool,
    clicks: usize,
}

/// The overlay scrollbar's track as last painted: window px, and the CSS px the model uses.
#[derive(Clone, Copy, Debug)]
struct Track {
    left: Pixels,
    right: Pixels,
    top: Pixels,
    bottom: Pixels,
    /// Window px per CSS px.
    scale: f32,
    /// The viewport and the content, CSS px.
    visible: f32,
    total: f32,
    /// The slider, CSS px from the track's top.
    slider_top: f32,
    slider_size: f32,
    cell_height: f32,
    history: usize,
}

/// The overlay scrollbar's interaction and visibility.
#[derive(Default)]
struct Scrollbar {
    /// The pointer is over the terminal (`_mouseIsOver`).
    hovered: bool,
    /// The pointer is over the slider.
    over_slider: bool,
    /// A slider drag: the pointer's offset and the slider's top (CSS px) when it began.
    drag: Option<(f32, f32)>,
    /// Shown until then after a scroll.
    reveal_until: Option<Instant>,
    /// The visibility the opacity moves towards, the opacity it left and when.
    shown: bool,
    from: f32,
    changed: Option<Instant>,
    /// The scroll position (lines from the top) and history when last painted.
    position: Option<(usize, usize)>,
    track: Option<Track>,
    hide: Option<Task<()>>,
}

impl Scrollbar {
    fn opacity(&self, now: Instant) -> f32 {
        let elapsed = self
            .changed
            .map_or(f32::INFINITY, |at| now.duration_since(at).as_secs_f32());
        scrollbar::opacity(self.from, self.shown, elapsed)
    }
}

/// What the output task does next.
enum Pump {
    Idle,
    /// More output waits: take it after the next frame.
    More,
    /// A synchronized update waits for its deadline.
    At(Instant),
}

/// The window's terminal: phases, emulator and native session.
pub struct Terminal {
    pub state: TerminalState,
    /// The view's feedback (`TerminalViewState.feedback`).
    pub feedback: Option<Msg>,
    term: Term<Listener>,
    parser: Processor,
    listener: Listener,
    process: Option<Process>,
    signal: Arc<Signal>,
    budget: InputBudget,
    clock: Instant,
    generations: u64,
    pub focus: FocusHandle,
    size: (u16, u16),
    geometry: Option<Geometry>,
    drag: Option<Drag>,
    /// The IME's composition.
    marked: Option<String>,
    /// Wheel movement below one row, in rows.
    wheel: f32,
    /// The theme it was last painted in (its colour reports follow it).
    dark: bool,
    /// Whether it had the focus when last painted (focus reports follow changes).
    focused: bool,
    /// The mouse protocol the shell selected (the emulator
    /// ignores X10 and keeps normal tracking after `?9l`).
    mouse_modes: mouse::MouseModes,
    /// The last reported pointer event.
    last_mouse: Option<mouse::Event>,
    /// The button of a reported press, until its release.
    reporting: Option<MouseReportButton>,
    scrollbar: Scrollbar,
    /// The toolbar's sideways scroll (`.terminal-toolbar { overflow-x: auto }`) and a drag of
    /// its scrollbar's thumb (the pointer's x and the offset when it began, window px).
    pub toolbar_scroll: gpui::ScrollHandle,
    toolbar_drag: Option<(Pixels, Pixels)>,
    _pump: Task<()>,
    /// Ends the shell when the app quits, even if this entity outlives the window.
    _quit: Subscription,
}

impl Terminal {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let listener = Listener::default();
        let (cols, rows) = model::INITIAL_SIZE;
        let signal = Arc::new(Signal::default());
        let wake = signal.clone();
        let pump = cx.spawn(async move |this, cx| {
            loop {
                wake.wait().await;
                loop {
                    let Ok(next) = this.update(cx, |this, cx| this.pump(cx)) else {
                        return;
                    };
                    match next {
                        Pump::Idle => break,
                        Pump::More => {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await
                        }
                        Pump::At(deadline) => {
                            let wait = deadline.saturating_duration_since(Instant::now());
                            cx.background_executor().timer(wait).await
                        }
                    }
                }
            }
        });
        let quit = cx.on_app_quit(|this, _| {
            this.dispose();
            async {}
        });
        Self {
            state: TerminalState::default(),
            feedback: None,
            term: emulator(cols, rows, listener.clone()),
            parser: Processor::new(),
            listener,
            process: None,
            signal,
            budget: InputBudget::default(),
            clock: Instant::now(),
            generations: 0,
            focus: cx.focus_handle().tab_stop(true),
            size: (cols, rows),
            geometry: None,
            drag: None,
            marked: None,
            wheel: 0.0,
            dark: false,
            focused: false,
            mouse_modes: mouse::MouseModes::default(),
            last_mouse: None,
            reporting: None,
            scrollbar: Scrollbar::default(),
            toolbar_scroll: gpui::ScrollHandle::new(),
            toolbar_drag: None,
            _pump: pump,
            _quit: quit,
        }
    }

    fn reset_emulator(&mut self) {
        let (cols, rows) = self.size;
        self.mouse_modes = mouse::MouseModes::default();
        self.last_mouse = None;
        self.reporting = None;
        self.term = emulator(cols, rows, self.listener.clone());
        self.parser = Processor::new();
        self.listener.0.borrow_mut().clear();
        self.drag = None;
        self.marked = None;
    }

    /// `start()` up to the asynchronous part: a live session makes it a no-op; otherwise a
    /// new generation starts (the emulator, the feedback and the input budget start over).
    fn begin_start(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        if self.state.phase.live() {
            return None;
        }
        self.generations += 1;
        self.state = TerminalState::starting(self.generations);
        self.feedback = None;
        self.budget = InputBudget::default();
        self.process = None;
        self.reset_emulator();
        cx.notify();
        Some(self.generations)
    }

    /// Whether `generation` still waits for its shell.
    fn starting(&self, generation: u64) -> bool {
        self.state.generation == generation && self.state.phase == Phase::Starting
    }

    /// Starts the shell of `generation` at the emulator's size; a start that was canceled
    /// meanwhile does nothing.
    fn spawn(&mut self, generation: u64, launch: Launch, cx: &mut Context<Self>) {
        if !self.starting(generation) {
            return;
        }
        let (cols, rows) = self.size;
        let spec = PtySpec {
            application: &launch.shell_path,
            arguments: &model::SHELL_ARGUMENTS,
            environment: &launch.environment,
            directory: &launch.directory,
            cols,
            rows,
            // Programs started from the terminal keep the lifetime the pseudoconsole gives
            // them: closing the session ends the shell and what is attached to its console.
            // Whether everything the shell starts should end with the session is an open
            // decision (Issue B-07); `true` would tie them all to the session.
            ends_with_owner: false,
        };
        match Process::start(&spec, self.signal.clone()) {
            Ok(process) => {
                self.process = Some(process);
                self.state.phase = Phase::Running;
                self.state.shell = Some(launch.shell);
                self.state.cwd = launch.directory;
                self.state.startup_note = launch.note;
                self.state.cols = cols;
                self.state.rows = rows;
                // Output may have arrived before the session was in place.
                self.signal.notify();
            }
            Err(_) => self.fail(generation),
        }
        cx.notify();
    }

    fn fail(&mut self, generation: u64) {
        if self.starting(generation) {
            self.process = None;
            self.state.phase = Phase::Failed;
            self.state.error = Some(model::START_FAILED);
        }
    }

    /// "Encerrar": cancels a start, or closes the running shell (`closing` until it exits).
    pub fn close(&mut self, cx: &mut Context<Self>) {
        match self.state.phase {
            Phase::Starting => self.state.phase = Phase::Closed,
            Phase::Running => {
                if let Some(process) = &self.process {
                    self.state.phase = Phase::Closing;
                    process.kill();
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// User input for a running shell: at most [`model::INPUT_LIMIT`] characters at once and
    /// [`model::INPUT_BUDGET`] per second; excess is refused with feedback, never queued.
    pub fn input(&mut self, data: &str, cx: &mut Context<Self>) {
        if self.state.phase != Phase::Running || data.is_empty() {
            return;
        }
        let chars = model::char_len(data);
        if chars > model::INPUT_LIMIT {
            self.feedback = Some(model::INPUT_TOO_LONG);
        } else if !self
            .budget
            .admit(self.clock.elapsed().as_secs_f64() * 1000.0, chars)
        {
            self.feedback = Some(model::INPUT_TOO_FAST);
        } else if let Some(process) = &self.process {
            match process.write(data.as_bytes().to_vec()) {
                Queued::Yes => {}
                // The pipe's queue is full: refused, never queued (as the budget refuses).
                Queued::Full => self.feedback = Some(model::INPUT_TOO_FAST),
                Queued::Closed => self.feedback = Some(model::INPUT_FAILED),
            }
            self.term.scroll_display(Scroll::Bottom);
        }
        cx.notify();
    }

    /// What the terminal itself sends (device, colour and focus reports): within the same
    /// per-second budget as typing and at most [`model::INPUT_LIMIT`] characters each, as
    /// these replies travel through `input`; excess is dropped without feedback.
    fn reply(&mut self, data: &str) {
        if self.state.phase != Phase::Running || data.is_empty() {
            return;
        }
        let chars = model::char_len(data);
        if chars > model::INPUT_LIMIT
            || !self
                .budget
                .admit(self.clock.elapsed().as_secs_f64() * 1000.0, chars)
        {
            return;
        }
        if let Some(process) = &self.process {
            let _ = process.write(data.as_bytes().to_vec());
        }
    }

    /// Copies the selection (`copy`), if any.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.term.selection_to_string().filter(|t| !t.is_empty()) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.feedback = None;
        cx.notify();
    }

    /// Pastes the clipboard's text.
    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let bracketed = self.term.mode().contains(TermMode::BRACKETED_PASTE);
        self.input(&model::paste(&text, bracketed), cx);
    }

    /// Takes one page of output into the emulator and applies what the session reported.
    fn pump(&mut self, cx: &mut Context<Self>) -> Pump {
        let Some(shared) = self.process.as_ref().map(|p| p.shared.clone()) else {
            return Pump::Idle;
        };
        if let Some(page) = shared.take_page() {
            if page.dropped {
                self.reset_emulator();
                self.feedback = Some(model::OUTPUT_DROPPED);
            }
            self.mouse_modes.feed(page.data.as_bytes());
            self.parser
                .advance(&mut TerminalHandler(&mut self.term), page.data.as_bytes());
            cx.notify();
        }
        let deadline = self.parser.sync_timeout().sync_timeout();
        if deadline.is_some_and(|d| d <= Instant::now()) {
            self.parser.stop_sync(&mut TerminalHandler(&mut self.term));
            cx.notify();
        }
        self.answer();
        if shared.take_write_failure() {
            self.feedback = Some(model::INPUT_FAILED);
            cx.notify();
        }
        if let Some(code) = shared.take_exit() {
            self.state.phase = if self.state.phase == Phase::Closing {
                Phase::Closed
            } else {
                Phase::Exited
            };
            self.state.exit_code = code;
            self.marked = None;
            cx.notify();
        }
        if shared.pending() {
            Pump::More
        } else {
            match self.parser.sync_timeout().sync_timeout() {
                Some(deadline) => Pump::At(deadline),
                None => Pump::Idle,
            }
        }
    }

    /// Answers the emulator's reports to a running shell.
    fn answer(&mut self) {
        let events: Vec<TermEvent> = self.listener.0.borrow_mut().drain(..).collect();
        if events.is_empty() || self.state.phase != Phase::Running {
            return;
        }
        let pal = Palette::of(self.dark);
        for event in events {
            let reply = match event {
                TermEvent::PtyWrite(text) => text,
                TermEvent::ColorRequest(index, format) => {
                    let color = match index {
                        0..=255 => indexed(index as u8),
                        257 => pal.background,
                        258 => pal.cursor,
                        _ => pal.foreground,
                    };
                    format(to_rgb(self.term.colors()[index].map_or(color, hex)))
                }
                TermEvent::TextAreaSizeRequest(format) => {
                    let (cell_width, cell_height) = self
                        .geometry
                        .map(|g| (f32::from(g.cell.width), f32::from(g.cell.height)))
                        .unwrap_or((7.0, CELL_HEIGHT));
                    format(WindowSize {
                        num_lines: self.size.1,
                        num_cols: self.size.0,
                        cell_width: cell_width.round() as u16,
                        cell_height: cell_height.round() as u16,
                    })
                }
                _ => continue,
            };
            self.reply(&reply);
        }
    }

    /// Focus reports (`ESC [ I` / `ESC [ O`) while the shell asks for them (mode
    /// 1004, which the pseudoconsole sets).
    fn report_focus(&mut self, focused: bool) {
        if focused == self.focused {
            return;
        }
        self.focused = focused;
        if self.term.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.reply(if focused { "\u{1b}[I" } else { "\u{1b}[O" });
        }
    }

    /// Fits the emulator, and a running pseudoconsole, to `cols` × `rows`.
    fn resize_to(&mut self, cols: u16, rows: u16) {
        if (cols, rows) == self.size {
            return;
        }
        self.size = (cols, rows);
        self.term.resize(GridSize { cols, rows });
        if self.state.phase == Phase::Running
            && (cols, rows) != (self.state.cols, self.state.rows)
            && let Some(process) = &self.process
        {
            if process.resize(cols, rows) {
                self.state.cols = cols;
                self.state.rows = rows;
            } else {
                self.feedback = Some(model::RESIZE_FAILED);
            }
        }
    }

    /// A keystroke in the focused terminal; whether it was the terminal's.
    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        // While the IME composes, its keys are its own.
        if self.marked.is_some() {
            return true;
        }
        let k = &event.keystroke;
        let mods = keys::Mods {
            shift: k.modifiers.shift,
            ctrl: k.modifiers.control,
            alt: k.modifiers.alt,
            meta: k.modifiers.platform,
        };
        let app_cursor = self.term.mode().contains(TermMode::APP_CURSOR);
        match keys::encode(&k.key, k.key_char.as_deref(), mods, app_cursor) {
            Key::App => false,
            Key::Text | Key::Ignore => true,
            Key::Send(bytes) => {
                self.input(&bytes, cx);
                true
            }
            Key::Copy => {
                self.copy(cx);
                true
            }
            Key::Paste => {
                self.paste(cx);
                true
            }
            Key::PageUp => {
                self.term.scroll_display(Scroll::PageUp);
                cx.notify();
                true
            }
            Key::PageDown => {
                self.term.scroll_display(Scroll::PageDown);
                cx.notify();
                true
            }
        }
    }

    /// The cell under `position` and the side of it.
    fn cell_at(&self, g: &Geometry, position: Point<Pixels>) -> (GridPoint, Side) {
        let (cols, rows) = (usize::from(self.size.0), usize::from(self.size.1));
        let x = f32::from(position.x - g.origin.x) / f32::from(g.cell.width);
        let y = f32::from(position.y - g.origin.y) / f32::from(g.cell.height);
        let (column, side) = if x < 0.0 {
            (0, Side::Left)
        } else if x >= cols as f32 {
            (cols - 1, Side::Right)
        } else {
            let side = if x.fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            };
            (x as usize, side)
        };
        let row = (y.max(0.0) as usize).min(rows - 1);
        let line = row as i32 - self.term.grid().display_offset() as i32;
        (GridPoint::new(Line(line), Column(column)), side)
    }

    /// The mouse protocol a program enabled (`CoreMouseService.activeProtocol`).
    fn mouse_protocol(&self) -> Protocol {
        self.mouse_modes.protocol
    }

    /// Reports one pointer event to the program, through the input
    /// path.
    fn report_mouse(
        &mut self,
        button: MouseReportButton,
        action: MouseAction,
        position: Point<Pixels>,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(g) = self.geometry else {
            return;
        };
        let (col, row) = mouse::cell(
            f32::from(position.x - g.origin.x),
            f32::from(position.y - g.origin.y),
            (f32::from(g.cell.width), f32::from(g.cell.height)),
            self.size,
        );
        let event = mouse::Event {
            col,
            row,
            button,
            action,
            ctrl: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
        };
        let sgr = self.term.mode().contains(TermMode::SGR_MOUSE);
        let protocol = self.mouse_protocol();
        if let Some(report) = mouse::report(protocol, sgr, event, &mut self.last_mouse)
            && !report.is_empty()
        {
            self.input(&report, cx);
        }
    }

    /// Scrolls so the slider's top sits at `top` CSS px of the track.
    fn scroll_to_slider(&mut self, track: &Track, top: f32) {
        let position = scrollbar::position(track.visible, track.total, top);
        let line = (position / track.cell_height).round() as usize;
        let target = track.history.saturating_sub(line.min(track.history));
        let current = self.term.grid().display_offset();
        let delta = target as i64 - current as i64;
        if delta != 0 {
            self.term.scroll_display(Scroll::Delta(delta as i32));
        }
    }

    /// A press over the scrollbar's column while content scrolls: the slider drags, the
    /// track jumps the slider's middle under the pointer and drags on.
    /// Whether the scrollbar took it.
    fn scrollbar_down(&mut self, position: Point<Pixels>) -> bool {
        let Some(track) = self.scrollbar.track else {
            return false;
        };
        if position.x < track.left
            || position.x > track.right
            || position.y < track.top
            || position.y > track.bottom
        {
            return false;
        }
        let y = f32::from(position.y - track.top) / track.scale;
        let top = if (track.slider_top..=track.slider_top + track.slider_size).contains(&y) {
            track.slider_top
        } else {
            let top = y - track.slider_size / 2.0;
            self.scroll_to_slider(&track, top);
            top.clamp(0.0, track.visible - track.slider_size)
        };
        self.scrollbar.drag = Some((y, top));
        true
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let Some(g) = self.geometry else {
            return;
        };
        if event.button == MouseButton::Left && self.scrollbar_down(event.position) {
            cx.notify();
            return;
        }
        // A program that asked for the mouse gets it; Shift keeps the selection
        // (`shouldForceSelection`).
        if self.mouse_protocol() != Protocol::None && !event.modifiers.shift {
            let button = match event.button {
                MouseButton::Left => MouseReportButton::Left,
                MouseButton::Middle => MouseReportButton::Middle,
                MouseButton::Right => MouseReportButton::Right,
                _ => return,
            };
            self.reporting = Some(button);
            self.report_mouse(
                button,
                MouseAction::Down,
                event.position,
                event.modifiers,
                cx,
            );
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        let (at, side) = self.cell_at(&g, event.position);
        let kind = match event.click_count {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        let extend = event.modifiers.shift && kind == SelectionType::Simple;
        match self.term.selection.as_mut() {
            Some(selection) if extend => selection.update(at, side),
            _ => self.term.selection = Some(Selection::new(kind, at, side)),
        }
        self.drag = Some(Drag {
            start: event.position,
            moved: false,
            clicks: event.click_count,
        });
        cx.notify();
    }

    /// Every pointer move in the window (`hovered`: over the terminal): the scrollbar's
    /// hover and drag, a reported move, or the selection's drag.
    fn mouse_move(&mut self, event: &MouseMoveEvent, hovered: bool, cx: &mut Context<Self>) {
        let over_slider = hovered
            && self.scrollbar.track.is_some_and(|track| {
                let y = f32::from(event.position.y - track.top) / track.scale;
                event.position.x >= track.left
                    && event.position.x <= track.right
                    && (track.slider_top..=track.slider_top + track.slider_size).contains(&y)
            });
        let changed =
            hovered != self.scrollbar.hovered || over_slider != self.scrollbar.over_slider;
        self.scrollbar.hovered = hovered;
        self.scrollbar.over_slider = over_slider;
        if let (Some((start, top)), Some(track)) = (self.scrollbar.drag, self.scrollbar.track) {
            if event.pressed_button != Some(MouseButton::Left) {
                self.scrollbar.drag = None;
            } else {
                let y = f32::from(event.position.y - track.top) / track.scale;
                self.scroll_to_slider(&track, top + y - start);
            }
            cx.notify();
            return;
        }
        if self.mouse_protocol() != Protocol::None {
            match (self.reporting, event.pressed_button) {
                (Some(button), Some(_)) => self.report_mouse(
                    button,
                    MouseAction::Move,
                    event.position,
                    event.modifiers,
                    cx,
                ),
                (None, None) if hovered => self.report_mouse(
                    MouseReportButton::None,
                    MouseAction::Move,
                    event.position,
                    event.modifiers,
                    cx,
                ),
                _ => {}
            }
            if changed {
                cx.notify();
            }
            return;
        }
        let (Some(drag), Some(g)) = (self.drag.as_mut(), self.geometry) else {
            if changed {
                cx.notify();
            }
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        drag.moved |= event.position != drag.start;
        // Past the top or bottom edge, the selection scrolls the history.
        let rows = f32::from(self.size.1);
        let y = f32::from(event.position.y - g.origin.y) / f32::from(g.cell.height);
        if y < 0.0 {
            self.term.scroll_display(Scroll::Delta(1));
        } else if y >= rows {
            self.term.scroll_display(Scroll::Delta(-1));
        }
        let (at, side) = self.cell_at(&g, event.position);
        if let Some(selection) = self.term.selection.as_mut() {
            selection.update(at, side);
        }
        cx.notify();
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.scrollbar.drag.take().is_some() {
            cx.notify();
            return;
        }
        if self.reporting.take().is_some() {
            let button = match event.button {
                MouseButton::Left => MouseReportButton::Left,
                MouseButton::Middle => MouseReportButton::Middle,
                MouseButton::Right => MouseReportButton::Right,
                _ => return,
            };
            self.report_mouse(button, MouseAction::Up, event.position, event.modifiers, cx);
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        if let Some(drag) = self.drag.take() {
            // A click without movement clears the selection.
            if !drag.moved && drag.clicks <= 1 {
                self.term.selection = None;
            }
            cx.notify();
        }
    }

    /// The scrollbar shows for [`scrollbar::HIDE_AFTER`] after a scroll.
    fn reveal_scrollbar(&mut self, cx: &mut Context<Self>) {
        self.scrollbar.reveal_until = Some(Instant::now() + scrollbar::HIDE_AFTER);
        self.scrollbar.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(scrollbar::HIDE_AFTER + Duration::from_millis(20))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(g) = self.geometry else {
            return;
        };
        let css = |p: Pixels| f32::from(p);
        let pixels = match event.delta {
            ScrollDelta::Pixels(delta) => css(delta.y),
            ScrollDelta::Lines(delta) => delta.y * WHEEL_LINE * css(g.cell.height) / CELL_HEIGHT,
        };
        let rows = wheel_rows(&mut self.wheel, pixels / css(g.cell.height), self.size.1);
        if rows == 0 {
            return;
        }
        let protocol = self.mouse_protocol();
        if protocol.wheel() {
            // The program takes the wheel: one report per movement.
            let action = if rows > 0 {
                MouseAction::Up
            } else {
                MouseAction::Down
            };
            self.report_mouse(
                MouseReportButton::Wheel,
                action,
                event.position,
                event.modifiers,
                cx,
            );
            return;
        }
        let mode = *self.term.mode();
        if mode.contains(TermMode::ALT_SCREEN) && protocol == Protocol::None {
            // The alternate screen has no history: the wheel moves the cursor.
            let key = if rows > 0 { "up" } else { "down" };
            if let Key::Send(bytes) = keys::encode(
                key,
                None,
                keys::Mods::default(),
                mode.contains(TermMode::APP_CURSOR),
            ) {
                self.input(&wheel_keys(&bytes, rows), cx);
            }
        } else {
            self.term.scroll_display(Scroll::Delta(rows));
        }
        cx.notify();
    }

    /// The cursor cell's bounds (the IME places its window there).
    fn cursor_bounds(&self) -> Option<Bounds<Pixels>> {
        let g = self.geometry?;
        let cursor = self.term.grid().cursor.point;
        let row = cursor.line.0 + self.term.grid().display_offset() as i32;
        let origin = point(
            g.origin.x + g.cell.width * cursor.column.0 as f32,
            g.origin.y + g.cell.height * row as f32,
        );
        Some(Bounds::new(origin, g.cell))
    }

    /// Ends the native session now (the window closes or the app quits): the shell is
    /// terminated at once and its pseudoconsole closes off the calling thread.
    pub fn dispose(&mut self) {
        if let Some(process) = self.process.take() {
            process.dispose();
        }
    }
}

/// The whole rows of a wheel movement (`delta`, in rows) added to the fraction kept in
/// `accum`, clamped to one screen (`screen` rows) either way. A movement that is not finite
/// (Windows' "one screen at a time" reports `u32::MAX` lines) or that the clamp cuts leaves
/// no fraction behind, so the accumulator never turns infinite or NaN.
fn wheel_rows(accum: &mut f32, delta: f32, screen: u16) -> i32 {
    let limit = f32::from(screen.max(1));
    let next = *accum + delta;
    if next.is_nan() {
        *accum = 0.0;
        return 0;
    }
    let whole = next.trunc();
    let rows = whole.clamp(-limit, limit);
    *accum = if next.is_finite() && rows == whole {
        next - whole
    } else {
        0.0
    };
    rows as i32
}

/// The cursor key `key` repeated for `rows` wheel rows on the alternate screen, never past
/// [`model::INPUT_LIMIT`] characters.
fn wheel_keys(key: &str, rows: i32) -> String {
    let fits = model::INPUT_LIMIT / model::char_len(key).max(1);
    key.repeat((rows.unsigned_abs() as usize).min(fits))
}

impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.marked.as_deref().map_or(0, model::utf16_len);
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_deref().map(|m| 0..model::utf16_len(m))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        self.input(text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_owned());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds()
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.state.phase == Phase::Running
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.dispose();
    }
}

// ---- the grid element --------------------------------------------------------------------

/// The emulator's grid, drawn and fitted at the element's bounds. `inert` is the widget's
/// content while editing: drawn, without fitting, focus or input. `corner` is the inner
/// radius of the card's bottom corners when the grid ends the card (CSS px, 0 otherwise):
/// the card clips its content to them (`overflow: hidden`).
pub struct TerminalGrid {
    view: Entity<Terminal>,
    inert: bool,
    corner: f32,
}

/// What a frame paints, in window pixels.
pub struct Painted {
    hitbox: Hitbox,
    /// The scrollbar's column while it shows (the arrow cursor).
    track_hitbox: Option<Hitbox>,
    /// The scrollbar's slider and its colour.
    slider: Option<(Bounds<Pixels>, Hsla)>,
    background: Hsla,
    quads: Vec<(Bounds<Pixels>, Hsla)>,
    /// The strip below the last row: (rectangle, colour, rounded bottom-left,
    /// rounded bottom-right).
    edges: Vec<(Bounds<Pixels>, Hsla, bool, bool)>,
    corner: Pixels,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    selection: Vec<Bounds<Pixels>>,
    selection_color: Hsla,
    /// An outlined cursor, or a bar or underline painted over the text.
    cursor_over: Option<(Bounds<Pixels>, Hsla, bool)>,
    line_height: Pixels,
    border: Pixels,
}

/// One run of cells shaped together.
struct Cells {
    col: usize,
    /// The cells it covers.
    width: usize,
    text: String,
    runs: Vec<TextRun>,
}

impl Element for TerminalGrid {
    type RequestLayoutState = ();
    type PrepaintState = Painted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Painted {
        let m = geppui::metrics(window, cx);
        let dark = geppui::theme(cx).brightness == Brightness::Dark;
        let pal = Palette::of(dark);
        let base = Font {
            family: FONT_FAMILY.into(),
            features: FontFeatures::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let font_size = m.px(FONT_SIZE);
        let text_system = window.text_system().clone();
        let font_id = text_system.resolve_font(&base);
        // The cell is the font's 'W' advance at 13 CSS px (`measureText`, unhinted and the
        // same at every zoom and scale: 7.1475 for Consolas), measured large and scaled down
        // so no size-dependent rounding enters; the zoom then scales it like the page's px.
        let cell_width = text_system
            .advance(font_id, px(FONT_SIZE * MEASURE_SCALE), 'W')
            .map(|s| m.px(f32::from(s.width) / MEASURE_SCALE))
            .unwrap_or(font_size * 0.55);
        let cell_height = m.ceil(CELL_HEIGHT);
        let cell = size(cell_width, cell_height);
        let fitted = (!self.inert)
            .then(|| {
                model::fit(
                    m.css(bounds.size.width),
                    m.css(bounds.size.height),
                    m.css(cell_width),
                    m.css(cell_height),
                )
            })
            .flatten();
        let origin = bounds.origin;
        let focused = !self.inert && self.view.read(cx).focus.is_focused(window);
        let inert = self.inert;
        let scale = f32::from(m.px(1.0));
        let now = Instant::now();
        let (slider, animating) = self.view.update(cx, |t, cx| {
            if let Some((cols, rows)) = fitted {
                t.resize_to(cols, rows);
            }
            t.geometry = Some(Geometry { origin, cell });
            t.dark = dark;
            t.report_focus(focused);
            if inert {
                return (None, false);
            }
            // The overlay scrollbar over the viewport's right edge.
            let grid = t.term.grid();
            let rows = grid.screen_lines();
            let history = grid.total_lines().saturating_sub(rows);
            let line = history - grid.display_offset().min(history);
            let cell_css = f32::from(cell_height) / scale;
            let visible = rows as f32 * cell_css;
            let total = (history + rows) as f32 * cell_css;
            if t.scrollbar.position.is_some_and(|p| p != (line, history)) {
                t.reveal_scrollbar(cx);
            }
            t.scrollbar.position = Some((line, history));
            let placed = scrollbar::slider(visible, total, line as f32 * cell_css);
            t.scrollbar.track = placed.map(|(slider_top, slider_size)| Track {
                left: bounds.right() - px(scrollbar::WIDTH * scale),
                right: bounds.right(),
                top: origin.y,
                bottom: origin.y + px(visible * scale),
                scale,
                visible,
                total,
                slider_top,
                slider_size,
                cell_height: cell_css,
                history,
            });
            let want = placed.is_some()
                && (t.scrollbar.hovered
                    || t.scrollbar.drag.is_some()
                    || t.scrollbar.reveal_until.is_some_and(|until| until > now));
            if want != t.scrollbar.shown {
                t.scrollbar.from = t.scrollbar.opacity(now);
                t.scrollbar.shown = want;
                t.scrollbar.changed = Some(now);
            }
            let opacity = t.scrollbar.opacity(now);
            let animating = opacity != if want { 1.0 } else { 0.0 };
            let alpha = if t.scrollbar.drag.is_some() {
                scrollbar::ALPHA_ACTIVE
            } else if t.scrollbar.over_slider {
                scrollbar::ALPHA_HOVER
            } else {
                scrollbar::ALPHA
            };
            let slider = t.scrollbar.track.filter(|_| opacity > 0.0).map(|track| {
                (
                    Bounds::new(
                        point(track.left, track.top + px(track.slider_top * scale)),
                        size(px(scrollbar::WIDTH * scale), px(track.slider_size * scale)),
                    ),
                    alpha * opacity,
                )
            });
            (slider, animating)
        });
        if animating {
            window.request_animation_frame();
        }
        let t = self.view.read(cx);
        let (cols, rows) = (usize::from(t.size.0), usize::from(t.size.1));
        // A focused cursor is solid; unfocused, or once the session ended, it
        // is outlined.
        let active =
            focused && !matches!(t.state.phase, Phase::Closed | Phase::Exited | Phase::Failed);
        let content = t.term.renderable_content();
        let offset = content.display_offset as i32;
        let overrides = content.colors;
        let cursor_point = content.cursor.point;
        let cursor_row = cursor_point.line.0 + offset;
        let cursor_shape = content.cursor.shape;
        // Before any session an unfocused terminal is empty; a
        // focused one shows its cursor ("Mostrar Terminal").
        let show_cursor = cursor_shape != CursorShape::Hidden
            && (0..rows as i32).contains(&cursor_row)
            && cursor_point.column.0 < cols
            && (focused || t.state.phase != Phase::None);
        let solid_cursor = show_cursor && active && cursor_shape == CursorShape::Block;
        let selection_range = content.selection;
        let color = |hex: u32, dim: bool| rgba(hex, if dim { 0.5 } else { 1.0 });
        let x_of = |col: usize| origin.x + cell_width * col as f32;
        let y_of = |row: usize| origin.y + cell_height * row as f32;

        let mut quads: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
        let mut edges: Vec<(Bounds<Pixels>, Hsla, bool, bool)> = Vec::new();
        let mut selection: Vec<Bounds<Pixels>> = Vec::new();
        let mut lines: Vec<(Point<Pixels>, ShapedLine)> = Vec::new();
        // The strip below the last row: black under the columns, the scrollbar's colour
        // beside them.
        let grid_h = cell_height * rows as f32;
        let grid_w = cell_width * cols as f32;
        if grid_h < bounds.size.height {
            let strip_h = bounds.size.height - grid_h;
            edges.push((
                Bounds::new(point(origin.x, origin.y + grid_h), size(grid_w, strip_h)),
                color(pal.strip, false),
                true,
                false,
            ));
            if grid_w < bounds.size.width {
                edges.push((
                    Bounds::new(
                        point(origin.x + grid_w, origin.y + grid_h),
                        size(bounds.size.width - grid_w, strip_h),
                    ),
                    color(pal.strip_end, false),
                    false,
                    true,
                ));
            }
        }
        let mut current_row = -1i32;
        let mut batch: Option<Cells> = None;
        let mut bg_run: Option<(usize, usize, u32)> = None;
        let mut sel_run: Option<(usize, usize)> = None;
        let flush_bg = |run: &mut Option<(usize, usize, u32)>,
                        row: usize,
                        quads: &mut Vec<(Bounds<Pixels>, Hsla)>| {
            if let Some((start, end, hex)) = run.take() {
                quads.push((
                    Bounds::new(
                        point(x_of(start), y_of(row)),
                        size(cell_width * (end - start) as f32, cell_height),
                    ),
                    color(hex, false),
                ));
            }
        };
        let flush_sel =
            |run: &mut Option<(usize, usize)>, row: usize, out: &mut Vec<Bounds<Pixels>>| {
                if let Some((start, end)) = run.take() {
                    out.push(Bounds::new(
                        point(x_of(start), y_of(row)),
                        size(cell_width * (end - start) as f32, cell_height),
                    ));
                }
            };
        let shape = |cells: Cells, row: usize, lines: &mut Vec<(Point<Pixels>, ShapedLine)>| {
            // Trailing blanks draw nothing unless they are decorated.
            let decorated = cells
                .runs
                .iter()
                .any(|r| r.underline.is_some() || r.strikethrough.is_some());
            let text = if decorated {
                cells.text.as_str()
            } else {
                cells.text.trim_end_matches(' ')
            };
            if text.is_empty() {
                return;
            }
            let mut runs = cells.runs;
            // Trim the runs to the kept text.
            let mut left = text.len();
            runs.retain_mut(|run| {
                if left == 0 {
                    return false;
                }
                run.len = run.len.min(left);
                left -= run.len;
                true
            });
            let shaped = text_system.shape_line(
                SharedString::from(text.to_owned()),
                font_size,
                &runs,
                Some(cell_width),
            );
            lines.push((point(x_of(cells.col), y_of(row)), shaped));
        };
        for indexed in content.display_iter {
            let row = indexed.point.line.0 + offset;
            if row < 0 || row as usize >= rows {
                continue;
            }
            let row = row as usize;
            if row as i32 != current_row {
                if current_row >= 0 {
                    let prev = current_row as usize;
                    flush_bg(&mut bg_run, prev, &mut quads);
                    flush_sel(&mut sel_run, prev, &mut selection);
                    if let Some(cells) = batch.take() {
                        shape(cells, prev, &mut lines);
                    }
                }
                current_row = row as i32;
            }
            let cell = indexed.cell;
            let col = indexed.point.column.0;
            if col >= cols || cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let flags = cell.flags;
            let bold = flags.contains(Flags::BOLD);
            let mut fg = resolve(cell.fg, bold, overrides, &pal);
            let mut bg = match cell.bg {
                Color::Named(NamedColor::Background)
                    if overrides[NamedColor::Background as usize].is_none() =>
                {
                    None
                }
                other => Some(resolve(other, false, overrides, &pal)),
            };
            if flags.contains(Flags::INVERSE) {
                let old_fg = fg;
                fg = bg.unwrap_or(pal.background);
                bg = Some(old_fg);
            }
            let wide = flags.contains(Flags::WIDE_CHAR);
            let span = if wide { 2 } else { 1 };
            let at_cursor = show_cursor && row as i32 == cursor_row && col == cursor_point.column.0;
            if at_cursor && solid_cursor {
                bg = Some(pal.cursor);
                fg = pal.cursor_accent;
            }
            // Cell background.
            match (bg, bg_run.as_mut()) {
                (Some(hex), Some((_, end, run_hex))) if *end == col && *run_hex == hex => {
                    *end = col + span
                }
                (Some(hex), _) => {
                    flush_bg(&mut bg_run, row, &mut quads);
                    bg_run = Some((col, col + span, hex));
                }
                (None, _) => flush_bg(&mut bg_run, row, &mut quads),
            }
            // Selection.
            let selected = selection_range
                .is_some_and(|range| range.contains_cell(&indexed, cursor_point, cursor_shape));
            match (selected, sel_run.as_mut()) {
                (true, Some((_, end))) if *end == col => *end = col + span,
                (true, _) => {
                    flush_sel(&mut sel_run, row, &mut selection);
                    sel_run = Some((col, col + span));
                }
                (false, _) => flush_sel(&mut sel_run, row, &mut selection),
            }
            // Text.
            let hidden = flags.contains(Flags::HIDDEN);
            let mut ch = if hidden { ' ' } else { cell.c };
            if ch == '\t' || ch.is_control() {
                ch = ' ';
            }
            let mut text = ch.to_string();
            if let Some(extra) = cell.zerowidth().filter(|_| !hidden) {
                text.extend(extra.iter());
            }
            let font = Font {
                weight: if bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                },
                style: if flags.contains(Flags::ITALIC) {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
                ..base.clone()
            };
            let ink = color(fg, flags.contains(Flags::DIM));
            let underline = flags
                .intersects(Flags::ALL_UNDERLINES)
                .then(|| UnderlineStyle {
                    thickness: m.border(1.0),
                    color: Some(ink),
                    wavy: flags.contains(Flags::UNDERCURL),
                });
            let strikethrough = flags
                .contains(Flags::STRIKEOUT)
                .then(|| StrikethroughStyle {
                    thickness: m.border(1.0),
                    color: Some(ink),
                });
            let run = TextRun {
                len: text.len(),
                font,
                color: ink,
                background_color: None,
                underline,
                strikethrough,
            };
            // A wide character is a batch of its own, so the next cells keep their columns.
            let continues = !wide && batch.as_ref().is_some_and(|b| b.col + b.width == col);
            if !continues {
                if let Some(cells) = batch.take() {
                    shape(cells, row, &mut lines);
                }
                batch = Some(Cells {
                    col,
                    width: 0,
                    text: String::new(),
                    runs: Vec::new(),
                });
            }
            let b = batch.as_mut().expect("batch");
            b.width += span;
            b.text.push_str(&text);
            match b.runs.last_mut() {
                Some(last) if same_style(last, &run) => last.len += run.len,
                _ => b.runs.push(run),
            }
            if wide {
                shape(batch.take().expect("batch"), row, &mut lines);
            }
        }
        if current_row >= 0 {
            let row = current_row as usize;
            flush_bg(&mut bg_run, row, &mut quads);
            flush_sel(&mut sel_run, row, &mut selection);
            if let Some(cells) = batch.take() {
                shape(cells, row, &mut lines);
            }
        }
        // The outlined, bar or underline cursor, and the IME's composition.
        let border = m.border(1.0);
        let cursor_over = (show_cursor && !solid_cursor).then(|| {
            let cell_bounds = Bounds::new(
                point(x_of(cursor_point.column.0), y_of(cursor_row as usize)),
                cell,
            );
            let ink = color(pal.cursor, false);
            match cursor_shape {
                CursorShape::Beam if active => (
                    Bounds::new(cell_bounds.origin, size(border, cell_height)),
                    ink,
                    false,
                ),
                CursorShape::Underline if active => (
                    Bounds::new(
                        point(cell_bounds.origin.x, cell_bounds.bottom() - border),
                        size(cell_width, border),
                    ),
                    ink,
                    false,
                ),
                _ => (cell_bounds, ink, true),
            }
        });
        if let Some(marked) = t.marked.as_deref().filter(|_| show_cursor) {
            let origin = point(x_of(cursor_point.column.0), y_of(cursor_row as usize));
            let width = cell_width * marked.chars().count() as f32;
            quads.push((
                Bounds::new(origin, size(width, cell_height)),
                color(pal.background, false),
            ));
            let ink = color(pal.foreground, false);
            let run = TextRun {
                len: marked.len(),
                font: base.clone(),
                color: ink,
                background_color: None,
                underline: Some(UnderlineStyle {
                    thickness: border,
                    color: Some(ink),
                    wavy: false,
                }),
                strikethrough: None,
            };
            let shaped = text_system.shape_line(
                SharedString::from(marked.to_owned()),
                font_size,
                &[run],
                Some(cell_width),
            );
            lines.push((origin, shaped));
        }
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let track_hitbox = slider.map(|(rect, _)| {
            window.insert_hitbox(
                Bounds::new(
                    point(rect.origin.x, origin.y),
                    size(rect.size.width, cell_height * rows as f32),
                ),
                HitboxBehavior::Normal,
            )
        });
        let slider = slider.map(|(rect, alpha)| (rect, rgba(pal.foreground, alpha)));
        Painted {
            hitbox,
            track_hitbox,
            slider,
            background: color(pal.background, false),
            quads,
            edges,
            corner: m.px(self.corner),
            lines,
            selection,
            selection_color: pal.selection,
            cursor_over,
            line_height: cell_height,
            border,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        p: &mut Painted,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.inert {
            let focus = self.view.read(cx).focus.clone();
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
        }
        // A shape whose bottom corners follow the card's: painted taller (so the radius fits)
        // and clipped back to its rectangle.
        let corner = p.corner;
        let rounded = |window: &mut Window, rect: Bounds<Pixels>, color: Hsla, l: bool, r: bool| {
            if corner <= px(0.0) || !(l || r) {
                window.paint_quad(fill(rect, color));
                return;
            }
            let tall = rect.size.height.max(corner * 2.0);
            let shape = Bounds::new(
                point(rect.origin.x, rect.bottom() - tall),
                size(rect.size.width, tall),
            );
            let mut quad = fill(shape, color);
            quad.corner_radii = Corners {
                top_left: px(0.0),
                top_right: px(0.0),
                bottom_right: if r { corner } else { px(0.0) },
                bottom_left: if l { corner } else { px(0.0) },
            };
            window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
                window.paint_quad(quad)
            });
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            rounded(window, bounds, p.background, true, true);
            for (rect, color, l, r) in &p.edges {
                rounded(window, *rect, *color, *l, *r);
            }
            for (quad, color) in &p.quads {
                window.paint_quad(fill(*quad, *color));
            }
            for (origin, line) in &p.lines {
                let _ = line.paint(*origin, p.line_height, TextAlign::Left, None, window, cx);
            }
            for quad in &p.selection {
                window.paint_quad(fill(*quad, p.selection_color));
            }
            if let Some((quad, color, outlined)) = p.cursor_over {
                if outlined {
                    let mut frame = outline(quad, color, BorderStyle::Solid);
                    frame.border_widths = p.border.into();
                    window.paint_quad(frame);
                } else {
                    window.paint_quad(fill(quad, color));
                }
            }
            // The slider, clipped by the card's rounded bottom-right corner like the page's.
            if let Some((rect, color)) = p.slider {
                let tall = (bounds.bottom() - rect.origin.y).max(corner * 2.0);
                let mut quad = fill(
                    Bounds::new(
                        point(rect.origin.x, bounds.bottom() - tall),
                        size(rect.size.width, tall),
                    ),
                    color,
                );
                quad.corner_radii.bottom_right = corner;
                window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
                    window.paint_quad(quad)
                });
            }
        });
        if self.inert {
            return;
        }
        window.set_cursor_style(CursorStyle::IBeam, &p.hitbox);
        if let Some(track) = &p.track_hitbox {
            window.set_cursor_style(CursorStyle::Arrow, track);
        }
        let view = self.view.clone();
        let hitbox = p.hitbox.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                view.update(cx, |t, cx| t.mouse_down(e, window, cx));
            }
        });
        let view = self.view.clone();
        let hitbox = p.hitbox.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                let hovered = hitbox.is_hovered(window);
                view.update(cx, |t, cx| t.mouse_move(e, hovered, cx));
            }
        });
        let view = self.view.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                view.update(cx, |t, cx| t.mouse_up(e, cx));
            }
        });
        let view = self.view.clone();
        let hitbox = p.hitbox.clone();
        window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                view.update(cx, |t, cx| t.wheel(e, cx));
                cx.stop_propagation();
            }
        });
    }
}

fn same_style(a: &TextRun, b: &TextRun) -> bool {
    a.font == b.font
        && a.color == b.color
        && a.underline == b.underline
        && a.strikethrough == b.strikethrough
}

// ---- start -------------------------------------------------------------------------------

/// The resolved launch: the shell, its environment and the startup folder.
pub struct Launch {
    shell: Shell,
    shell_path: String,
    environment: Vec<(String, String)>,
    directory: String,
    note: Option<Msg>,
}

/// The project folder the start revalidates: none, or the root (its id and a copy of the
/// grant that carries the root only, with the grant's generation).
type Witness = Option<(NodeId, RootGrant)>;

/// Resolves the launch off the UI thread (`startupDirectory().resolve()` and the shell
/// lookup): the first shell that exists, the environment without the test hooks (a variable
/// whose name or value is not Unicode cannot be passed on), and the project folder
/// revalidated through the grant, else the user's folder (with a note when the
/// project folder could not be revalidated, or when Win32 would open another folder for its
/// path: a trailing dot or space, a DOS device name, `MAX_PATH`).
fn resolve_launch(witness: Option<RootGrant>, root: Option<NodeId>) -> Option<Launch> {
    let program_files = std::env::var("ProgramFiles").ok();
    let system_root = std::env::var("SystemRoot").ok();
    let (shell, shell_path) =
        model::shell_candidates(program_files.as_deref(), system_root.as_deref())
            .into_iter()
            .find(|(_, path)| std::path::Path::new(path).is_file())?;
    let vars = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
    let environment = model::environment(vars);
    let home = || {
        std::env::home_dir()
            .and_then(|p| p.to_str().map(str::to_owned))
            .filter(|p| model::win32_directory(p))
    };
    let (directory, note) = match (witness, root) {
        (Some(store), Some(root)) => match store.folder(root, &mut crate::host_fs::HostFs) {
            Ok(folder) if model::win32_directory(&folder) => (folder, None),
            _ => (home()?, Some(model::PROJECT_UNAVAILABLE)),
        },
        _ => (home()?, None),
    };
    Some(Launch {
        shell,
        shell_path,
        environment,
        directory,
        note,
    })
}

impl Workbench {
    /// The window's terminal.
    pub(crate) fn terminal_state(&self, cx: &App) -> TerminalState {
        self.terminal.read(cx).state.clone()
    }

    /// The explorer's grant once no operation holds it, waiting a bounded time.
    async fn terminal_witness(
        this: &gpui::WeakEntity<Self>,
        cx: &mut gpui::AsyncApp,
    ) -> Option<Witness> {
        let deadline = Instant::now() + GRANT_WAIT;
        loop {
            match this.update(cx, |this, _| this.explorer.terminal_grant()) {
                Ok(Some(witness)) => return Some(witness),
                Ok(None) if Instant::now() < deadline => {
                    cx.background_executor().timer(GRANT_POLL).await
                }
                _ => return None,
            }
        }
    }

    /// "Iniciar terminal" / "Reiniciar terminal" (`start`): a new generation starts; the
    /// shell, the environment and the project folder are resolved off the UI thread; the
    /// project must be the same one (root and grant) right before the native spawn, else the
    /// start fails with a message. The terminal takes the focus.
    pub(crate) fn terminal_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(generation) = self.terminal.update(cx, |t, cx| t.begin_start(cx)) else {
            return;
        };
        let focus = self.terminal.read(cx).focus.clone();
        window.focus(&focus, cx);
        let root = self.explorer.session().root().map(|r| r.id);
        let terminal = self.terminal.downgrade();
        cx.spawn(async move |this, cx| {
            let fail = |cx: &mut gpui::AsyncApp| {
                let _ = terminal.update(cx, |t, cx| {
                    t.fail(generation);
                    cx.notify();
                });
            };
            // The project the click saw, revalidated through its grant.
            let witness = match Self::terminal_witness(&this, cx).await {
                Some(witness) if witness.as_ref().map(|w| w.0) == root => witness,
                _ => return fail(cx),
            };
            let captured = witness
                .as_ref()
                .map(|(id, grant)| (*id, grant.generation()));
            let store = witness.map(|(_, store)| store);
            let launch = cx
                .background_executor()
                .spawn(async move { resolve_launch(store, root) })
                .await;
            let Some(launch) = launch else {
                return fail(cx);
            };
            // `directory.current()` right before the native spawn.
            let current = match Self::terminal_witness(&this, cx).await {
                Some(witness) => witness.map(|(id, grant)| (id, grant.generation())) == captured,
                None => false,
            };
            if !current {
                return fail(cx);
            }
            let _ = terminal.update(cx, |t, cx| t.spawn(generation, launch, cx));
        })
        .detach();
        cx.notify();
    }

    /// Focuses the terminal (`TerminalSession.focus`): "Mostrar Terminal" and the status
    /// bar's item.
    pub(crate) fn terminal_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.terminal.read(cx).focus.clone();
        window.focus(&focus, cx);
    }

    /// The terminal for the trace: phase, shell name, size and exit code (never a path or
    /// output).
    pub(crate) fn trace_terminal(&self, cx: &App) -> serde_json::Value {
        let state = self.terminal_state(cx);
        let t = self.terminal.read(cx);
        let grid = t.term.grid();
        let history = grid.total_lines().saturating_sub(grid.screen_lines());
        let now = Instant::now();
        serde_json::json!({
            "phase": state.phase.as_str(),
            "shell": state.shell.map(Shell::name),
            "cols": state.cols,
            "rows": state.rows,
            "exitCode": state.exit_code,
            // The mouse protocol a program asked for (never what it received).
            "mouse": match t.mouse_protocol() {
                Protocol::None => "none",
                Protocol::X10 => "x10",
                Protocol::Normal => "normal",
                Protocol::Button => "button",
                Protocol::Any => "any",
            },
            // The scrollback position and the overlay scrollbar (slider in window px).
            "history": history,
            "offset": grid.display_offset(),
            "scrollbar": {
                "shown": t.scrollbar.shown,
                "opacity": (t.scrollbar.opacity(now) * 100.0).round() / 100.0,
                "slider": t.scrollbar.track.map(|track| [
                    f32::from(track.left).round(),
                    (f32::from(track.top) + track.slider_top * track.scale).round(),
                    (scrollbar::WIDTH * track.scale).round(),
                    (track.slider_size * track.scale).round(),
                ]),
            },
            "toolbarOverflow": f32::from(t.toolbar_scroll.max_offset().x).round(),
        })
    }

    /// The status bar's terminal item: its label, its title and whether it shows a failure,
    /// in the current language.
    pub(crate) fn terminal_status(&self, cx: &App) -> (SharedString, SharedString, bool) {
        let (state, tr) = (self.terminal_state(cx), crate::i18n::tr(cx));
        let (label, title) = (model::label(&state), model::status_title(&state));
        (tr.text(&label), tr.text(&title), model::failed(&state))
    }

    /// The status item's colour when the terminal failed.
    pub(crate) fn terminal_danger() -> Hsla {
        gpui::rgb(DANGER).into()
    }

    /// `TerminalView`: the toolbar (shell, phase, start, copy, interrupt, close), the grid
    /// and the feedback line. `inert` is the widget's content while editing: drawn, without
    /// interaction.
    pub(crate) fn terminal_panel(
        &mut self,
        inert: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (tr, terminal) = (crate::i18n::tr(cx), self.terminal.read(cx));
        let state = terminal.state.clone();
        let feedback = state.feedback(terminal.feedback).map(|msg| tr.t(msg));
        let focus = terminal.focus.clone();
        let label = tr.text(&model::label(&state));
        // `.terminal-toolbar .ui-button`: 5px side padding and 11px text on the 36px button.
        let tool = |id: &'static str, text: Msg, enabled: bool| {
            button(id)
                .label(tr.t(text))
                .padding_x(5.0)
                .text(11.0, 400.0)
                .disabled(!enabled)
        };
        let start = tool("terminal-start", state.start_label(), state.can_start())
            .when(!inert, |b| {
                b.on_click(cx.listener(|this, _, window, cx| this.terminal_start(window, cx)))
            });
        let view = self.terminal.clone();
        let copy = tool("terminal-copy", Msg::TerminalCopy, true)
            .tooltip(tr.t(model::COPY_TITLE))
            .when(!inert, |b| {
                b.on_click(move |_, _, cx| view.update(cx, |t, cx| t.copy(cx)))
            });
        let view = self.terminal.clone();
        let running = state.can_interrupt();
        let interrupt = tool("terminal-interrupt", Msg::TerminalInterrupt, running)
            .tooltip(tr.t(model::INTERRUPT_TITLE))
            .when(!inert, |b| {
                b.on_click(move |_, window, cx| {
                    view.update(cx, |t, cx| {
                        t.input("\u{3}", cx);
                        window.focus(&t.focus, cx);
                    })
                })
            });
        let view = self.terminal.clone();
        let close = tool("terminal-close", Msg::TerminalEnd, state.can_close()).when(!inert, |b| {
            b.on_click(move |_, _, cx| view.update(cx, |t, cx| t.close(cx)))
        });
        // `.terminal-toolbar { overflow-x: auto }`: the phase label gives way first (it may
        // shrink to nothing), then the toolbar scrolls sideways with a classic
        // scrollbar below it.
        let toolbar_scroll = terminal.toolbar_scroll.clone();
        let toolbar = div()
            .id("terminal-toolbar")
            .flex()
            .flex_none()
            .items_center()
            .gap(m.px(6.0))
            .min_h(m.px(28.0))
            .overflow_x_scroll()
            .track_scroll(&toolbar_scroll)
            .text_size(m.px(11.0))
            .line_height(m.px((11.0f32 * 1.33).round()))
            .child(titled(
                div()
                    .id("terminal-shell")
                    .flex_none()
                    .font_weight(css_weight(700.0))
                    .child(tr.arg(&state.shell_name())),
                "terminal-shell",
                state.cwd_title().map(|title| tr.text(&title)),
            ))
            .child(titled(
                div()
                    .id("terminal-phase")
                    .min_w_0()
                    .flex_shrink(1.0)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label.clone()),
                "terminal-phase",
                Some(label),
            ))
            .child(start)
            .child(copy)
            .child(interrupt)
            .child(close);
        let toolbar_bar = classic_hbar(&self.terminal, &toolbar_scroll, inert, m, t);
        let view = self.terminal.clone();
        let host = div()
            .automation_id("terminal-host")
            .accessible_role(gpui::Role::Terminal)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(!inert, |el| {
                el.track_focus(&focus).key_context("Terminal").on_key_down(
                    move |e: &KeyDownEvent, _, cx| {
                        if view.update(cx, |t, cx| t.key_down(e, cx)) {
                            cx.stop_propagation();
                        }
                    },
                )
            })
            .child(TerminalGrid {
                view: self.terminal.clone(),
                inert,
                // The card's 12px radius inside its 1px border, unless the feedback line
                // ends the card.
                corner: if feedback.is_some() { 0.0 } else { 11.0 },
            });
        div()
            .id("terminal-view")
            .accessible(gpui::Role::Region, tr.t(model::VIEW_LABEL))
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .text_color(t.text)
            .child(toolbar)
            .children(toolbar_bar)
            .child(host)
            .when_some(feedback, |el, text| {
                // `.terminal-feedback` (`role="status"`): 11px, 1px margins, at most 36px.
                el.child(
                    div()
                        .id("terminal-feedback")
                        .accessible_role(gpui::Role::Status)
                        .flex_none()
                        .my(m.px(1.0))
                        .max_h(m.px(36.0))
                        .overflow_hidden()
                        .text_size(m.px(11.0))
                        .line_height(m.px((11.0f32 * 1.33).round()))
                        .child(text),
                )
            })
            .into_any_element()
    }
}

/// A classic horizontal scrollbar under a sideways-scrolling toolbar, while it
/// overflows: a 15px track with 15px arrow buttons (40px per click) and a 9px thumb that
/// drags (`color-scheme` dark: track #2c2c2c, thumb and arrows #9f9f9f; light: #f1f1f1,
/// #c1c1c1 and #a3a3a3). `None` while nothing overflows.
fn classic_hbar(
    view: &Entity<Terminal>,
    scroll: &gpui::ScrollHandle,
    inert: bool,
    m: Metrics,
    t: Theme,
) -> Option<AnyElement> {
    let max = scroll.max_offset().x;
    let width = scroll.bounds().size.width;
    if max <= px(0.5) || width <= px(0.0) {
        return None;
    }
    let dark = t.brightness == Brightness::Dark;
    let (track, thumb, arrow) = if dark {
        (0x2c2c2c, 0x9f9f9f, 0x9f9f9f)
    } else {
        (0xf1f1f1, 0xc1c1c1, 0xa3a3a3)
    };
    let button = m.px(15.0);
    let inner = (width - button * 2.0).max(px(0.0));
    let content = width + max;
    let length = (inner * (width / content)).max(m.px(17.0)).min(inner);
    let offset = -scroll.offset().x;
    let at = button + (inner - length) * (offset / max).clamp(0.0, 1.0);
    let step = move |scroll: &gpui::ScrollHandle, delta: Pixels| {
        let max = scroll.max_offset().x;
        let next = (-scroll.offset().x + delta).clamp(px(0.0), max);
        scroll.set_offset(point(-next, scroll.offset().y));
    };
    // A triangle pointing out of the track, filling `bounds` (4px wide, 7px tall).
    let triangle = |left: bool, bounds: Bounds<Pixels>| {
        let (w, h) = (bounds.size.width, bounds.size.height);
        let (x0, x1) = if left { (w, px(0.0)) } else { (px(0.0), w) };
        let o = bounds.origin;
        let mut path = gpui::PathBuilder::fill();
        path.move_to(point(o.x + x0, o.y));
        path.line_to(point(o.x + x1, o.y + h / 2.0));
        path.line_to(point(o.x + x0, o.y + h));
        path.close();
        path
    };
    let arrow_button = |id: &'static str, left: bool| {
        let scroll = scroll.clone();
        div()
            .automation_id(id)
            .absolute()
            .top_0()
            .when(left, |el| el.left_0())
            .when(!left, |el| el.right_0())
            .w(button)
            .h(button)
            .flex()
            .items_center()
            .justify_center()
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        if let Ok(shape) = triangle(left, bounds).build() {
                            window.paint_path(shape, gpui::rgb(arrow));
                        }
                    },
                )
                .w(m.px(4.0))
                .h(m.px(7.0)),
            )
            .when(!inert, |el| {
                el.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    step(&scroll, px(if left { -40.0 } else { 40.0 }));
                    cx.stop_propagation();
                })
            })
    };
    let drag_view = view.clone();
    let drag_scroll = scroll.clone();
    let probe = gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let view = drag_view.clone();
            let scroll = drag_scroll.clone();
            let thumb_bounds = Bounds::new(
                point(bounds.origin.x + at, bounds.origin.y),
                size(length, bounds.size.height),
            );
            window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && e.button == MouseButton::Left
                    && thumb_bounds.contains(&e.position)
                {
                    view.update(cx, |t, _| {
                        t.toolbar_drag = Some((e.position.x, -scroll.offset().x));
                    });
                    cx.stop_propagation();
                }
            });
            let view = drag_view.clone();
            let scroll = drag_scroll.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let Some((start, origin)) = view.read(cx).toolbar_drag else {
                    return;
                };
                if e.pressed_button != Some(MouseButton::Left) {
                    view.update(cx, |t, _| t.toolbar_drag = None);
                    return;
                }
                let travel = (inner - length).max(px(1.0));
                let next = (origin + (e.position.x - start) * (max / travel)).clamp(px(0.0), max);
                scroll.set_offset(point(-next, scroll.offset().y));
                view.update(cx, |_, cx| cx.notify());
            });
            let view = drag_view.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                    view.update(cx, |t, _| t.toolbar_drag = None);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    Some(
        div()
            .id("terminal-toolbar-scrollbar")
            .relative()
            .flex_none()
            .w_full()
            .h(button)
            .bg(gpui::rgb(track))
            .child(arrow_button("terminal-toolbar-scroll-left", true))
            .child(arrow_button("terminal-toolbar-scroll-right", false))
            .child(
                div()
                    .absolute()
                    .left(at)
                    .top(m.px(3.0))
                    .w(length)
                    .h(m.px(9.0))
                    .rounded(m.px(4.5))
                    .bg(gpui::rgb(thumb)),
            )
            .when(!inert, |el| el.child(probe))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_follows_the_ansi_table() {
        assert_eq!(indexed(0), 0x2e3436);
        assert_eq!(indexed(11), 0xfce94f);
        assert_eq!(indexed(16), 0x000000);
        assert_eq!(indexed(21), 0x0000ff);
        assert_eq!(indexed(196), 0xff0000);
        assert_eq!(indexed(231), 0xffffff);
        assert_eq!(indexed(232), 0x080808);
        assert_eq!(indexed(255), 0xeeeeee);
        let pal = Palette::of(true);
        let none = Colors::default();
        assert_eq!(
            resolve(Color::Named(NamedColor::Foreground), false, &none, &pal),
            0xe2e8f0
        );
        assert_eq!(
            resolve(Color::Named(NamedColor::Background), false, &none, &pal),
            0x141922
        );
        // Bold draws ANSI 0–7 bright.
        assert_eq!(
            resolve(Color::Named(NamedColor::Yellow), true, &none, &pal),
            0xfce94f
        );
        assert_eq!(resolve(Color::Indexed(3), true, &none, &pal), 0xfce94f);
        assert_eq!(resolve(Color::Indexed(3), false, &none, &pal), 0xc4a000);
        assert_eq!(
            resolve(Color::Spec(Rgb { r: 1, g: 2, b: 3 }), true, &none, &pal),
            0x010203
        );
        let mut overridden = Colors::default();
        overridden[1] = Some(Rgb { r: 9, g: 9, b: 9 });
        assert_eq!(
            resolve(Color::Indexed(1), false, &overridden, &pal),
            0x090909
        );
        assert_eq!(Palette::of(false).background, 0xffffff);
    }

    #[test]
    fn wheel_rows_are_finite_and_clamped_to_one_screen() {
        let mut accum = 0.0;
        // Fractions accumulate into whole rows.
        assert_eq!(wheel_rows(&mut accum, 0.6, 7), 0);
        assert_eq!(wheel_rows(&mut accum, 0.6, 7), 1);
        assert!((accum - 0.2).abs() < 1e-5);
        assert_eq!(wheel_rows(&mut accum, -2.5, 7), -2);
        // "One screen at a time" (u32::MAX lines) and other huge movements: one screen, no
        // remainder kept.
        for (delta, rows) in [(u32::MAX as f32 * 6.67, 7), (1e30, 7), (-1e30, -7)] {
            let mut accum = 0.4;
            assert_eq!(wheel_rows(&mut accum, delta, 7), rows, "{delta}");
            assert_eq!(accum, 0.0);
        }
        // Infinite movements clamp; NaN moves nothing; the accumulator stays finite.
        let mut accum = 0.3;
        assert_eq!(wheel_rows(&mut accum, f32::INFINITY, 12), 12);
        assert_eq!(accum, 0.0);
        assert_eq!(wheel_rows(&mut accum, f32::NEG_INFINITY, 12), -12);
        assert_eq!(accum, 0.0);
        assert_eq!(wheel_rows(&mut accum, f32::NAN, 12), 0);
        assert_eq!(accum, 0.0);
        let mut poisoned = f32::NAN;
        assert_eq!(wheel_rows(&mut poisoned, 3.0, 12), 0);
        assert_eq!(poisoned, 0.0);
        assert_eq!(wheel_rows(&mut poisoned, 3.0, 12), 3);
        // A zero-row screen still moves at most one row.
        assert_eq!(wheel_rows(&mut 0.0, 50.0, 0), 1);
        // The alternate screen's keys never pass the input limit.
        assert_eq!(wheel_keys("\u{1b}[A", -3), "\u{1b}[A".repeat(3));
        let many = wheel_keys("\u{1b}OA", i32::MIN);
        assert!(model::char_len(&many) <= model::INPUT_LIMIT);
        assert_eq!(model::char_len(&many), model::INPUT_LIMIT / 3 * 3);
    }

    #[test]
    fn the_emulator_parses_and_selects() {
        let listener = Listener::default();
        let mut term = emulator(20, 3, listener.clone());
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"PS C:\\> echo geppio\r\ngeppio\r\n\x1b[6n");
        let first: String = (0..19).map(|c| term.grid()[Line(0)][Column(c)].c).collect();
        assert_eq!(first.trim_end(), "PS C:\\> echo geppio");
        // The cursor report reaches the listener.
        assert!(matches!(
            listener.0.borrow().first(),
            Some(TermEvent::PtyWrite(reply)) if reply == "\x1b[3;1R"
        ));
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            GridPoint::new(Line(1), Column(0)),
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(GridPoint::new(Line(1), Column(5)), Side::Right);
        }
        assert_eq!(term.selection_to_string().as_deref(), Some("geppio"));
        // OSC 52 never reaches the clipboard.
        parser.advance(&mut term, b"\x1b]52;c;Z2VwcGlv\x07");
        assert_eq!(listener.0.borrow().len(), 1);
        // The scrollback keeps 2,000 lines.
        for _ in 0..2500 {
            parser.advance(&mut term, b"x\r\n");
        }
        assert_eq!(term.grid().history_size(), model::SCROLLBACK);
    }

    #[test]
    fn erase_in_display_keeps_the_history() {
        let mut term = emulator(20, 3, Listener::default());
        let mut parser: Processor = Processor::new();
        // ConPTY clears the empty screen when a shell starts: nothing reaches the history
        // (alacritty alone pushes one blank line, which showed a scrollbar).
        parser.advance(&mut TerminalHandler(&mut term), b"\x1b[2J\x1b[H");
        assert_eq!(term.grid().history_size(), 0);
        // A full screen is erased in place; the cursor stays where it was.
        parser.advance(&mut TerminalHandler(&mut term), b"a\r\nb\r\nc\x1b[2J");
        assert_eq!(term.grid().history_size(), 0);
        assert_eq!(term.grid().cursor.point, GridPoint::new(Line(2), Column(1)));
        let text: String = (0..3).map(|l| term.grid()[Line(l)][Column(0)].c).collect();
        assert_eq!(text, "   ");
        // Scrolled lines still reach the history, and `ESC [ 3 J` clears it.
        parser.advance(&mut TerminalHandler(&mut term), b"\r\nd\r\ne");
        assert_eq!(term.grid().history_size(), 2);
        parser.advance(&mut TerminalHandler(&mut term), b"\x1b[3J");
        assert_eq!(term.grid().history_size(), 0);
    }
}
