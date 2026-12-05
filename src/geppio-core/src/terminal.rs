//! The first-party terminal's pure model: the session contract, the
//! launch configuration and budgets, and the input rules (the keyboard and paste mapping).
//!
//! - [`TerminalState`], [`label`] and [`status_title`]: the phases and the messages (ids with
//!   their arguments, rendered by the view) the toolbar and the status bar show.
//! - [`InputBudget`] and [`TerminalOutput`]: input admitted per second and the bounded output
//!   that waits between the reader and the emulator.
//! - [`shell_candidates`], [`SHELL_ARGUMENTS`], [`environment`] and [`command_line`]: the fixed
//!   launch configuration (absolute PowerShell paths, the PSReadLine `SaveNothing` script, the
//!   filtered environment and the quoted command line). Nothing here reads the process
//!   environment or the disk; the host passes both in.
//! - [`fit`] and [`keys`]: the emulator's size for a viewport, and keystrokes as the bytes
//!   the terminal sends.
//!
//! Lengths are UTF-16 code units, as in ECMAScript strings.

use geppio_i18n::{Msg, Text, TextArg};

/// One input (a paste) in UTF-16 units.
pub const INPUT_LIMIT: usize = 8192;
/// Output waiting for the emulator, in UTF-16 units.
pub const OUTPUT_LIMIT: usize = 262_144;
/// Output the emulator takes at once, in UTF-16 units.
pub const PAGE_LIMIT: usize = 32_768;
/// Input admitted per second, in UTF-16 units.
pub const INPUT_BUDGET: usize = 65_536;
/// Lines of scrollback.
pub const SCROLLBACK: usize = 2000;
/// Valid sizes: 2–500 columns and 1–200 rows.
pub const MIN_COLUMNS: u16 = 2;
pub const MAX_COLUMNS: u16 = 500;
pub const MIN_ROWS: u16 = 1;
pub const MAX_ROWS: u16 = 200;
/// The initial size.
pub const INITIAL_SIZE: (u16, u16) = (80, 24);

/// The failure of a start (`TerminalService.start`).
pub const START_FAILED: Msg = Msg::TerminalStartFailed;
/// The startup note when the project folder could not be revalidated.
pub const PROJECT_UNAVAILABLE: Msg = Msg::TerminalProjectUnavailable;
/// Input beyond [`INPUT_BUDGET`] in one second.
pub const INPUT_TOO_FAST: Msg = Msg::TerminalInputTooFast;
/// Input beyond [`INPUT_LIMIT`] at once (the message names the limit).
pub const INPUT_TOO_LONG: Msg = Msg::TerminalInputTooLong;
/// The input pipe refused a write.
pub const INPUT_FAILED: Msg = Msg::TerminalInputFailed;
/// The pseudoconsole refused a resize.
pub const RESIZE_FAILED: Msg = Msg::TerminalResizeFailed;
/// Output was dropped before the emulator could take it.
pub const OUTPUT_DROPPED: Msg = Msg::TerminalOutputDropped;
/// The Copy button's tooltip.
pub const COPY_TITLE: Msg = Msg::TerminalCopyTitle;
/// The Interrupt button's tooltip.
pub const INTERRUPT_TITLE: Msg = Msg::TerminalInterruptTitle;
/// The section's accessible name.
pub const VIEW_LABEL: Msg = Msg::TerminalViewLabel;

/// The terminal's phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    None,
    Starting,
    Running,
    Closing,
    Closed,
    Exited,
    Failed,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Closing => "closing",
            Self::Closed => "closed",
            Self::Exited => "exited",
            Self::Failed => "failed",
        }
    }
    /// A process is (or is about to be) attached: a start is idempotent.
    pub fn live(self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Closing)
    }
}

/// The shells the terminal starts, never resolved through `PATH`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// `%ProgramFiles%\PowerShell\7\pwsh.exe`.
    PowerShell7,
    /// `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`.
    WindowsPowerShell,
}

impl Shell {
    /// The toolbar's shell name.
    pub fn name(self) -> &'static str {
        match self {
            Self::PowerShell7 => "PowerShell 7",
            Self::WindowsPowerShell => "Windows PowerShell",
        }
    }
}

/// The terminal's state. `generation` identifies the session: 0 means none,
/// and every start takes a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalState {
    pub generation: u64,
    pub phase: Phase,
    pub shell: Option<Shell>,
    /// The startup directory (the toolbar's tooltip; never traced or logged).
    pub cwd: String,
    pub exit_code: Option<i32>,
    pub error: Option<Msg>,
    pub cols: u16,
    pub rows: u16,
    pub startup_note: Option<Msg>,
}

impl Default for TerminalState {
    fn default() -> Self {
        Self {
            generation: 0,
            phase: Phase::None,
            shell: None,
            cwd: String::new(),
            exit_code: None,
            error: None,
            cols: INITIAL_SIZE.0,
            rows: INITIAL_SIZE.1,
            startup_note: None,
        }
    }
}

impl TerminalState {
    /// A new generation in the starting phase (`{ ...emptyTerminal(), id, phase: 'starting' }`).
    pub fn starting(generation: u64) -> Self {
        Self {
            generation,
            phase: Phase::Starting,
            ..Self::default()
        }
    }
    /// The toolbar's shell name (a product name, shown as written), or "Terminal" before a
    /// shell started.
    pub fn shell_name(&self) -> TextArg {
        match self.shell {
            Some(shell) => shell.name().into(),
            None => Msg::CommonTerminal.into(),
        }
    }
    /// The shell name's tooltip: the startup folder.
    pub fn cwd_title(&self) -> Option<Text> {
        (!self.cwd.is_empty()).then(|| Text::new(Msg::TerminalStartingFolder).arg(&self.cwd))
    }
    /// Start before any session, Restart after one.
    pub fn start_label(&self) -> Msg {
        if self.phase == Phase::None {
            Msg::TerminalStart
        } else {
            Msg::TerminalRestart
        }
    }
    /// Start is disabled while a process is attached.
    pub fn can_start(&self) -> bool {
        !self.phase.live()
    }
    /// Interrupt sends Ctrl+C to a running shell only.
    pub fn can_interrupt(&self) -> bool {
        self.phase == Phase::Running
    }
    /// End cancels a start or ends a running shell.
    pub fn can_close(&self) -> bool {
        matches!(self.phase, Phase::Running | Phase::Starting)
    }
    /// The feedback line: the error, else the view's feedback, else the startup note.
    pub fn feedback(&self, feedback: Option<Msg>) -> Option<Msg> {
        self.error.or(feedback).or(self.startup_note)
    }
}

/// The phase as the toolbar and the status bar show it; an ended session shows its exit
/// code (`?` when it is unknown).
pub fn label(state: &TerminalState) -> Text {
    let with_code = |msg| match state.exit_code {
        Some(code) => Text::new(msg).arg(code),
        None => Text::new(msg).arg("?"),
    };
    match state.phase {
        Phase::None => Msg::TerminalPhaseNone.into(),
        Phase::Starting => Msg::TerminalPhaseStarting.into(),
        Phase::Running => Msg::TerminalPhaseRunning.into(),
        Phase::Closing => Msg::TerminalPhaseClosing.into(),
        Phase::Closed if state.exit_code.is_none() => Msg::TerminalPhaseClosed.into(),
        Phase::Closed => with_code(Msg::TerminalPhaseClosedCode),
        Phase::Failed => Msg::TerminalPhaseFailed.into(),
        Phase::Exited if state.exit_code == Some(0) => with_code(Msg::TerminalPhaseFinished),
        Phase::Exited => with_code(Msg::TerminalPhaseExitFailed),
    }
}

/// The status bar item's tooltip: the label, "Show Terminal" and the error, if any (the
/// trailing space stays without one).
pub fn status_title(state: &TerminalState) -> Text {
    let phase: TextArg = label(state).into();
    let error = state.error.map_or(TextArg::from(""), TextArg::from);
    Text::with(Msg::TerminalStatusTitle, [phase, error])
}

/// A failed start or a shell that exited with a nonzero code.
pub fn failed(state: &TerminalState) -> bool {
    state.phase == Phase::Failed || state.phase == Phase::Exited && state.exit_code != Some(0)
}

/// The UTF-16 length of `text`.
pub fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Input admitted per one-second window (`TerminalService.input`): excess is refused, not
/// queued.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputBudget {
    since_ms: f64,
    used: usize,
}

impl InputBudget {
    /// Admits `units` at `now_ms` (a monotonic clock in milliseconds), or refuses them.
    pub fn admit(&mut self, now_ms: f64, units: usize) -> bool {
        if now_ms - self.since_ms >= 1000.0 {
            self.since_ms = now_ms;
            self.used = 0;
        }
        if self.used + units > INPUT_BUDGET {
            return false;
        }
        self.used += units;
        true
    }
}

/// One page of output for the emulator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputPage {
    pub data: String,
    /// Older output was dropped since the last page: the emulator starts over.
    pub dropped: bool,
}

/// `TerminalOutput`: decoded shell output waiting for the emulator. It keeps at most
/// [`OUTPUT_LIMIT`] UTF-16 units, dropping the oldest, and hands out pages of at most
/// [`PAGE_LIMIT`] units that never split a character.
#[derive(Clone, Debug, Default)]
pub struct TerminalOutput {
    chunks: std::collections::VecDeque<String>,
    /// Retained UTF-16 units.
    length: usize,
    dropped: bool,
}

impl TerminalOutput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0 && !self.dropped
    }

    /// Retained UTF-16 units.
    pub fn len(&self) -> usize {
        self.length
    }

    pub fn append(&mut self, data: &str) {
        if data.is_empty() {
            return;
        }
        self.length += utf16_len(data);
        self.chunks.push_back(data.to_owned());
        while self.length > OUTPUT_LIMIT {
            let excess = self.length - OUTPUT_LIMIT;
            let Some(first) = self.chunks.pop_front() else {
                self.length = 0;
                break;
            };
            self.dropped = true;
            let first_len = utf16_len(&first);
            if first_len > excess {
                // Cut at the first character boundary that removes at least the excess.
                let (cut, removed) = split_utf16(&first, excess, true);
                self.chunks.push_front(first[cut..].to_owned());
                self.length -= removed;
            } else {
                self.length -= first_len;
            }
        }
    }

    /// The next page, if any output (or a drop) is waiting.
    pub fn take_page(&mut self) -> Option<OutputPage> {
        if self.is_empty() {
            return None;
        }
        let mut data = String::new();
        let mut units = 0;
        while let Some(first) = self.chunks.front_mut() {
            let room = PAGE_LIMIT - units;
            if room == 0 {
                break;
            }
            let first_len = utf16_len(first);
            if first_len <= room {
                units += first_len;
                data.push_str(first);
                self.chunks.pop_front();
            } else {
                let (cut, taken) = split_utf16(first, room, false);
                if cut == 0 {
                    break;
                }
                units += taken;
                data.push_str(&first[..cut]);
                first.drain(..cut);
                break;
            }
        }
        self.length -= units;
        let dropped = std::mem::take(&mut self.dropped);
        Some(OutputPage { data, dropped })
    }
}

/// The byte index after the characters that make up `units` UTF-16 units of `text`, and the
/// units actually covered: with `up`, the cut may pass `units` to finish a character;
/// otherwise it stays at or below it (a surrogate pair is never split).
fn split_utf16(text: &str, units: usize, up: bool) -> (usize, usize) {
    let mut count = 0;
    for (i, c) in text.char_indices() {
        if count >= units {
            return (i, count);
        }
        let next = count + c.len_utf16();
        if next > units && !up {
            return (i, count);
        }
        count = next;
    }
    (text.len(), count)
}

/// The emulator's size for a viewport (CSS px) and a cell (CSS px): the width keeps 16px for the scrollbar; columns and rows are clamped to the valid
/// size. `None` while the viewport is too small to measure (under 20×10).
pub fn fit(width: f32, height: f32, cell_width: f32, cell_height: f32) -> Option<(u16, u16)> {
    if !(width >= 20.0 && height >= 10.0 && cell_width > 0.0 && cell_height > 0.0) {
        return None;
    }
    let cols = ((width - 16.0) / cell_width).floor();
    let rows = (height / cell_height).floor();
    Some((
        cols.clamp(f32::from(MIN_COLUMNS), f32::from(MAX_COLUMNS)) as u16,
        rows.clamp(f32::from(MIN_ROWS), f32::from(MAX_ROWS)) as u16,
    ))
}

/// Whether a size is valid for the pseudoconsole.
pub fn valid_size(cols: u16, rows: u16) -> bool {
    (MIN_COLUMNS..=MAX_COLUMNS).contains(&cols) && (MIN_ROWS..=MAX_ROWS).contains(&rows)
}

// ---- launch configuration -------------------------------------------------------------------

/// The fixed launch script: PSReadLine saves nothing and reads no history file before the
/// first prompt; a configuration failure exits with a real failure.
pub const PSREADLINE_SCRIPT: &str = "try { if (Get-Module -ListAvailable -Name PSReadLine) { Import-Module PSReadLine -ErrorAction Stop; Set-PSReadLineOption -HistorySaveStyle SaveNothing -HistorySavePath 'NUL' -ErrorAction Stop } } catch { Write-Error 'Falha ao desativar o historico do shell.'; exit 1 }";

/// The shell's arguments, fixed.
pub const SHELL_ARGUMENTS: [&str; 5] = [
    "-NoLogo",
    "-NoProfile",
    "-NoExit",
    "-Command",
    PSREADLINE_SCRIPT,
];

/// The prefix of the test hooks' variables: none of them reaches the shell.
pub const TEST_ENVIRONMENT_PREFIX: &str = "GEPPIO_TEST_";

const DEFAULT_PROGRAM_FILES: &str = r"C:\Program Files";
const DEFAULT_SYSTEM_ROOT: &str = r"C:\Windows";

/// Whether `path` is an absolute drive path (`C:\…`) without a NUL or a double quote.
pub fn absolute_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && &bytes[1..3] == b":\\"
        && !path.contains(['\0', '"'])
}

/// `path.join` for the drive paths here: one backslash between the parts.
fn join(base: &str, parts: &[&str]) -> String {
    let mut out = base.trim_end_matches(['\\', '/']).to_owned();
    if out.len() == 2 {
        // `C:` + `\` keeps the volume root absolute.
        out.push('\\');
    }
    for part in parts {
        if !out.ends_with('\\') {
            out.push('\\');
        }
        out.push_str(part);
    }
    out
}

/// An environment folder the paths are built from, or its default when it is missing or not
/// an absolute drive path (a relative value would resolve against the working directory).
fn folder_or(value: Option<&str>, default: &str) -> String {
    match value {
        Some(value) if absolute_drive_path(value) => value.to_owned(),
        _ => default.to_owned(),
    }
}

/// The shells to try, in order: PowerShell 7 under `ProgramFiles`, then Windows PowerShell
/// under `SystemRoot`. The host picks the first that exists as a file.
pub fn shell_candidates(
    program_files: Option<&str>,
    system_root: Option<&str>,
) -> [(Shell, String); 2] {
    let program_files = folder_or(program_files, DEFAULT_PROGRAM_FILES);
    let system_root = folder_or(system_root, DEFAULT_SYSTEM_ROOT);
    [
        (
            Shell::PowerShell7,
            join(&program_files, &["PowerShell", "7", "pwsh.exe"]),
        ),
        (
            Shell::WindowsPowerShell,
            join(
                &system_root,
                &["System32", "WindowsPowerShell", "v1.0", "powershell.exe"],
            ),
        ),
    ]
}

/// `PSModulePath` rebuilt from the shell's own modules and the machine's Windows PowerShell
/// modules, so the project folder never supplies an automatically imported module.
pub fn module_path(shell: &str, program_files: Option<&str>) -> String {
    let folder = shell.rfind('\\').map_or(shell, |i| &shell[..i]);
    let program_files = folder_or(program_files, DEFAULT_PROGRAM_FILES);
    format!(
        "{};{}",
        join(folder, &["Modules"]),
        join(&program_files, &["WindowsPowerShell", "Modules"])
    )
}

/// How environment names compare (Windows ignores their case): the Unicode uppercase, so a
/// spelling such as `PſModulePath` counts as `PSMODULEPATH`. The environment filter and the
/// platform's block both use it.
pub fn environment_key(name: &str) -> String {
    name.to_uppercase()
}

/// The shell's environment: the host's variables without the hidden per-drive `=C:` ones,
/// the removed keys, the comparison hooks and every spelling of `PSModulePath`,
/// with the rebuilt `PSModulePath` first (where a colliding name could never win). Names
/// compare as [`environment_key`].
pub fn environment(
    vars: impl IntoIterator<Item = (String, String)>,
    shell: &str,
    program_files: Option<&str>,
) -> Vec<(String, String)> {
    let mut out = vec![("PSModulePath".to_owned(), module_path(shell, program_files))];
    out.extend(vars.into_iter().filter(|(name, _)| {
        let key = environment_key(name);
        !name.is_empty()
            && !name.starts_with('=')
            && !key.starts_with(TEST_ENVIRONMENT_PREFIX)
            && key != "PSMODULEPATH"
    }));
    out
}

/// Whether Win32 opens `path` as the same folder when it becomes a process's working
/// directory: an absolute drive path shorter than `MAX_PATH` whose
/// components neither end in a dot or a space (which Win32 strips) nor name a DOS device
/// (`CON`, `NUL`, `COM1`…, which Win32 maps to the device). The Explorer reaches such
/// folders through verbatim `\\?\` paths, where none of this applies.
pub fn win32_directory(path: &str) -> bool {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    if !absolute_drive_path(path) || utf16_len(path) >= 258 || path.contains('/') {
        return false;
    }
    path[3..]
        .split('\\')
        .filter(|c| !c.is_empty())
        .all(|component| {
            if component == "." || component == ".." || component.ends_with(['.', ' ']) {
                return false;
            }
            let stem = component
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end_matches(' ')
                .to_uppercase();
            let numbered = |prefix: &str| {
                stem.strip_prefix(prefix).is_some_and(|n| {
                    matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
                        || matches!(n, "¹" | "²" | "³")
                })
            };
            !(DEVICES.contains(&stem.as_str()) || numbered("COM") || numbered("LPT"))
        })
}

/// One argument quoted for `CommandLineToArgvW` (the C runtime's rules): an empty argument or
/// one with whitespace or a quote is enclosed in quotes; backslashes before a quote (and
/// before the closing quote) are doubled and the quote is escaped.
pub fn quote_argument(arg: &str) -> String {
    let quote = arg.is_empty() || arg.contains([' ', '\t', '\n', '\u{b}', '"']);
    let mut out = String::with_capacity(arg.len() + 2);
    if quote {
        out.push('"');
    }
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    if quote {
        out.extend(std::iter::repeat_n('\\', backslashes * 2));
        out.push('"');
    } else {
        out.extend(std::iter::repeat_n('\\', backslashes));
    }
    out
}

/// The command line of `application` (an absolute path without quotes, quoted when it holds
/// whitespace) and its arguments; `None` for a program name that cannot be quoted.
pub fn command_line(application: &str, arguments: &[&str]) -> Option<String> {
    if !absolute_drive_path(application) {
        return None;
    }
    let mut out = if application.contains([' ', '\t']) {
        format!("\"{application}\"")
    } else {
        application.to_owned()
    };
    for arg in arguments {
        out.push(' ');
        out.push_str(&quote_argument(arg));
    }
    Some(out)
}

/// Pasted text as the terminal receives it: line breaks become carriage returns; with bracketed
/// paste the text is enclosed in `ESC[200~` … `ESC[201~`, and an escape inside it is dropped so
/// the paste cannot end the bracket early.
pub fn paste(text: &str, bracketed: bool) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let inner: String = text.chars().filter(|&c| c != '\u{1b}').collect();
        format!("\u{1b}[200~{inner}\u{1b}[201~")
    } else {
        text
    }
}

/// Keystrokes as the bytes sent to the shell.
pub mod keys {
    /// The modifiers of a keystroke.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Mods {
        pub shift: bool,
        pub ctrl: bool,
        pub alt: bool,
        pub meta: bool,
    }

    impl Mods {
        /// The modifier parameter minus one (shift 1, alt 2, ctrl 4, meta 8).
        fn code(self) -> u8 {
            u8::from(self.shift)
                | u8::from(self.alt) << 1
                | u8::from(self.ctrl) << 2
                | u8::from(self.meta) << 3
        }
    }

    /// What a keystroke does in the terminal.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Key {
        /// Bytes for the shell.
        Send(String),
        /// Ctrl+Shift+C (and Ctrl+Insert): copy the selection.
        Copy,
        /// Ctrl+V (and Shift+Insert): paste the clipboard.
        Paste,
        /// Shift+PageUp / Shift+PageDown: scroll the viewport by a page.
        PageUp,
        PageDown,
        /// Printable text: it arrives through the text input path (IME included).
        Text,
        /// One of the window's menu accelerators (zoom, full screen, minimize, close).
        App,
        /// Nothing to send.
        Ignore,
    }

    const ESC: &str = "\u{1b}";

    /// Cursor-style keys: `ESC [ 1 ; m X` with modifiers, `ESC O X` in application cursor
    /// mode, else `ESC [ X`.
    fn cursor(m: Mods, app_cursor: bool, x: char) -> String {
        if m.code() != 0 {
            format!("{ESC}[1;{}{x}", m.code() + 1)
        } else if app_cursor {
            format!("{ESC}O{x}")
        } else {
            format!("{ESC}[{x}")
        }
    }

    /// Tilde keys: `ESC [ n ; m ~` with modifiers, else `ESC [ n ~`.
    fn tilde(m: Mods, n: u8) -> String {
        if m.code() != 0 {
            format!("{ESC}[{n};{}~", m.code() + 1)
        } else {
            format!("{ESC}[{n}~")
        }
    }

    /// Whether the keystroke is one of the window's zoom accelerators that win over the
    /// terminal: the zoom keys the terminal leaves unhandled (Ctrl+0, Ctrl+Plus as
    /// Ctrl+Shift+=, Ctrl+-; exact modifiers). F11, Ctrl+M and Ctrl+W belong to the terminal
    /// (`ESC [ 23 ~`, CR, ETB), so they reach the shell instead.
    pub fn app_accelerator(key: &str, m: Mods) -> bool {
        zoom_accelerator(key, m).is_some()
    }

    /// The zoom accelerators with their exact modifiers: `Some(0)` resets
    /// (Ctrl+0), `Some(1)` zooms in (Ctrl+Plus, which is Ctrl+Shift+= on the keyboard),
    /// `Some(-1)` zooms out (Ctrl+-). Ctrl+= alone and Ctrl+Shift+- are not accelerators.
    pub fn zoom_accelerator(key: &str, m: Mods) -> Option<i8> {
        let ctrl = (m.ctrl || m.meta) && !m.alt;
        if !ctrl {
            return None;
        }
        match key {
            "0" if !m.shift => Some(0),
            "-" if !m.shift => Some(-1),
            // The shifted key may arrive as "+" without the Shift flag.
            "+" => Some(1),
            "=" if m.shift => Some(1),
            _ => None,
        }
    }

    /// The terminal's meaning of a keystroke. `key` is the key's name ("enter", "a", "f5"),
    /// `text` the character it types, if any, and `app_cursor` the DECCKM mode.
    pub fn encode(key: &str, text: Option<&str>, m: Mods, app_cursor: bool) -> Key {
        if app_accelerator(key, m) {
            return Key::App;
        }
        let send = |s: String| Key::Send(s);
        match key {
            "enter" => send(if m.alt {
                format!("{ESC}\r")
            } else {
                "\r".into()
            }),
            "backspace" => {
                let base = if m.ctrl { "\u{8}" } else { "\u{7f}" };
                send(if m.alt {
                    format!("{ESC}{base}")
                } else {
                    base.into()
                })
            }
            "tab" => send(if m.shift {
                format!("{ESC}[Z")
            } else {
                "\t".into()
            }),
            "escape" => send(if m.alt {
                format!("{ESC}{ESC}")
            } else {
                ESC.into()
            }),
            "up" => send(cursor(m, app_cursor, 'A')),
            "down" => send(cursor(m, app_cursor, 'B')),
            "right" => send(cursor(m, app_cursor, 'C')),
            "left" => send(cursor(m, app_cursor, 'D')),
            "home" => send(cursor(m, app_cursor, 'H')),
            "end" => send(cursor(m, app_cursor, 'F')),
            "pageup" if m.shift && !m.ctrl => Key::PageUp,
            "pagedown" if m.shift && !m.ctrl => Key::PageDown,
            "pageup" => send(tilde(m, 5)),
            "pagedown" => send(tilde(m, 6)),
            "insert" if m.shift && !m.ctrl => Key::Paste,
            "insert" if m.ctrl && !m.shift => Key::Copy,
            "insert" => send(tilde(Mods::default(), 2)),
            "delete" => send(tilde(m, 3)),
            "f1" | "f2" | "f3" | "f4" => {
                let x = match key {
                    "f1" => 'P',
                    "f2" => 'Q',
                    "f3" => 'R',
                    _ => 'S',
                };
                send(if m.code() != 0 {
                    format!("{ESC}[1;{}{x}", m.code() + 1)
                } else {
                    format!("{ESC}O{x}")
                })
            }
            "f5" => send(tilde(m, 15)),
            "f6" => send(tilde(m, 17)),
            "f7" => send(tilde(m, 18)),
            "f8" => send(tilde(m, 19)),
            "f9" => send(tilde(m, 20)),
            "f10" => send(tilde(m, 21)),
            "f11" => send(tilde(m, 23)),
            "f12" => send(tilde(m, 24)),
            _ => character(key, text, m),
        }
    }

    /// Letters, digits, punctuation and space, with their Ctrl and Alt forms.
    fn character(key: &str, text: Option<&str>, m: Mods) -> Key {
        let mut chars = key.chars();
        let single = match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ if key == "space" => Some(' '),
            _ => None,
        };
        // AltGr (Ctrl+Alt on Windows) that types a character is text.
        if m.ctrl && m.alt && text.is_some() {
            return Key::Text;
        }
        if m.ctrl && !m.alt && !m.meta {
            if m.shift {
                return match single {
                    Some('c') => Key::Copy,
                    // Ctrl+Shift+6 and Ctrl+Shift+2 are ^^ and ^@ on a US layout.
                    Some('6') => Key::Send("\u{1e}".into()),
                    Some('2') => Key::Send("\u{0}".into()),
                    _ => Key::Ignore,
                };
            }
            return match single {
                Some('v') => Key::Paste,
                Some(c @ 'a'..='z') => Key::Send(char::from(c as u8 - b'a' + 1).to_string()),
                Some(' ' | '2') => Key::Send("\u{0}".into()),
                Some('3' | '[') => Key::Send(ESC.into()),
                Some('4' | '\\') => Key::Send("\u{1c}".into()),
                Some('5' | ']') => Key::Send("\u{1d}".into()),
                Some('6') => Key::Send("\u{1e}".into()),
                Some('7' | '/') => Key::Send("\u{1f}".into()),
                Some('8') => Key::Send("\u{7f}".into()),
                _ => Key::Ignore,
            };
        }
        if m.alt && !m.ctrl && !m.meta {
            let typed = match single {
                Some(c @ 'a'..='z') if m.shift => Some(c.to_ascii_uppercase().to_string()),
                Some(' ') => Some(" ".to_owned()),
                Some(c) if !m.shift => Some(c.to_string()),
                _ => text.map(str::to_owned),
            };
            return typed.map_or(Key::Ignore, |t| Key::Send(format!("{ESC}{t}")));
        }
        if m.meta {
            return Key::Ignore;
        }
        if text.is_some() || single.is_some() {
            Key::Text
        } else {
            Key::Ignore
        }
    }
}

/// Mouse reporting: a program that enables a protocol (X10 `?9`, normal `?1000`, button `?1002`,
/// any-event `?1003`) receives the pointer instead of the selection (Shift forces the
/// selection); the reports travel through the terminal's text input, which carries the
/// SGR encoding (`?1006`) only. The default (X10 byte) encoding is not wired, so those
/// reports are swallowed without being sent.
pub mod mouse {
    /// The mouse protocol.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Protocol {
        None,
        /// `?9`: presses only, without modifiers.
        X10,
        /// `?1000` (`VT200`): presses, releases and the wheel.
        Normal,
        /// `?1002` (`DRAG`): also moves with a button held.
        Button,
        /// `?1003` (`ANY`): also moves without a button.
        Any,
    }

    impl Protocol {
        /// Whether the wheel is reported (every protocol but X10).
        pub fn wheel(self) -> bool {
            matches!(self, Self::Normal | Self::Button | Self::Any)
        }
    }

    /// `CoreMouseButton` (the left, middle and right buttons, none and the wheel).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Button {
        Left,
        Middle,
        Right,
        None,
        Wheel,
    }

    /// `CoreMouseAction`; the wheel reports `Up` (away from the user) or `Down`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Action {
        Up,
        Down,
        Move,
    }

    /// One pointer event on the grid: 1-based cell, button, action and modifiers.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Event {
        pub col: u16,
        pub row: u16,
        pub button: Button,
        pub action: Action,
        pub ctrl: bool,
        pub alt: bool,
        pub shift: bool,
    }

    /// The 1-based cell of a point `x`, `y` (CSS px from the
    /// grid's origin) for a `cell` size, clamped to the grid (`Math.ceil`, so the left and
    /// top edges belong to the first cell).
    pub fn cell(x: f32, y: f32, cell: (f32, f32), size: (u16, u16)) -> (u16, u16) {
        let at = |v: f32, step: f32, count: u16| {
            let n = if step > 0.0 && v.is_finite() {
                (v / step).ceil()
            } else {
                1.0
            };
            n.clamp(1.0, f32::from(count.max(1))) as u16
        };
        (at(x, cell.0, size.0), at(y, cell.1, size.1))
    }

    /// `_eventCode`.
    fn code(e: &Event, sgr: bool) -> u32 {
        let mut code = (if e.ctrl { 16 } else { 0 })
            | (if e.shift { 4 } else { 0 })
            | (if e.alt { 8 } else { 0 });
        match e.button {
            Button::Wheel => code |= 64 | u32::from(e.action == Action::Down),
            button => {
                code |= match button {
                    Button::Left => 0,
                    Button::Middle => 1,
                    Button::Right => 2,
                    _ => 3,
                };
                if e.action == Action::Move {
                    code |= 32;
                } else if e.action == Action::Up && !sgr {
                    code |= 3;
                }
            }
        }
        code
    }

    /// Filters the event (no wheel move, no button-less
    /// press or release, a move repeated in the same cell with the same state is dropped,
    /// then the protocol's restriction) and encoded. `Some(report)` when the event counts
    /// (and becomes `last`): the SGR report to send, or an empty string under the default
    /// encoding (swallowed, see the module documentation). `None` when it is filtered out.
    pub fn report(
        protocol: Protocol,
        sgr: bool,
        mut e: Event,
        last: &mut Option<Event>,
    ) -> Option<String> {
        if (e.button == Button::Wheel && e.action == Action::Move)
            || (e.button == Button::None && e.action != Action::Move)
        {
            return None;
        }
        if e.action == Action::Move && last.as_ref() == Some(&e) {
            return None;
        }
        let allowed = match protocol {
            Protocol::None => false,
            Protocol::X10 => {
                let ok = e.button != Button::Wheel && e.action == Action::Down;
                e.ctrl = false;
                e.alt = false;
                e.shift = false;
                ok
            }
            Protocol::Normal => e.action != Action::Move,
            Protocol::Button => !(e.action == Action::Move && e.button == Button::None),
            Protocol::Any => true,
        };
        if !allowed {
            return None;
        }
        *last = Some(e);
        if !sgr {
            return Some(String::new());
        }
        let release = e.action == Action::Up && e.button != Button::Wheel;
        Some(format!(
            "\u{1b}[<{};{};{}{}",
            code(&e, true),
            e.col,
            e.row,
            if release { 'm' } else { 'M' }
        ))
    }

    /// The mouse protocol the shell's output selects, followed in one place (the emulator
    /// ignores `?9` and keeps `?1000` set after a later `?9l`): setting `?9`, `?1000`, `?1002` or `?1003` selects X10, normal, button or
    /// any-event; resetting any of them turns reporting off; `ESC c` resets it. Parameters
    /// apply in order. Sequences may span outputs; parameters are bounded.
    #[derive(Clone, Debug)]
    pub struct MouseModes {
        state: ScanState,
        params: Vec<u32>,
        current: Option<u32>,
        pub protocol: Protocol,
    }

    impl Default for MouseModes {
        fn default() -> Self {
            Self {
                state: ScanState::Ground,
                params: Vec::new(),
                current: None,
                protocol: Protocol::None,
            }
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum ScanState {
        #[default]
        Ground,
        Escape,
        Csi,
        Private,
    }

    impl MouseModes {
        pub fn feed(&mut self, bytes: &[u8]) {
            for &byte in bytes {
                self.state = match (self.state, byte) {
                    (_, 0x1b) => ScanState::Escape,
                    (ScanState::Escape, b'[') => ScanState::Csi,
                    (ScanState::Escape, b'c') => {
                        self.protocol = Protocol::None;
                        ScanState::Ground
                    }
                    (ScanState::Csi, b'?') => {
                        self.params.clear();
                        self.current = None;
                        ScanState::Private
                    }
                    (ScanState::Private, b'0'..=b'9') => {
                        let digit = u32::from(byte - b'0');
                        self.current = Some(
                            self.current
                                .unwrap_or(0)
                                .saturating_mul(10)
                                .saturating_add(digit),
                        );
                        ScanState::Private
                    }
                    (ScanState::Private, b';') => {
                        if self.params.len() < 32 {
                            self.params.push(self.current.take().unwrap_or(0));
                        }
                        ScanState::Private
                    }
                    (ScanState::Private, b'h' | b'l') => {
                        if self.params.len() < 32 {
                            self.params.push(self.current.take().unwrap_or(0));
                        }
                        for &mode in &self.params {
                            let selected = match mode {
                                9 => Protocol::X10,
                                1000 => Protocol::Normal,
                                1002 => Protocol::Button,
                                1003 => Protocol::Any,
                                _ => continue,
                            };
                            self.protocol = if byte == b'h' {
                                selected
                            } else {
                                Protocol::None
                            };
                        }
                        ScanState::Ground
                    }
                    _ => ScanState::Ground,
                };
            }
        }
    }
}

/// The overlay scrollbar: 14 CSS px at the right edge of the viewport, a slider at least 20 px
/// tall, shown while the pointer is over the terminal, while it is dragged and for 500 ms
/// after a scroll (fading in over 100 ms and out over 800 ms), coloured with the foreground
/// at 20 % (40 % under the pointer, 50 % while dragged).
pub mod scrollbar {
    /// `DEFAULT_SCROLL_BAR_WIDTH`, CSS px.
    pub const WIDTH: f32 = 14.0;
    /// `MINIMUM_SLIDER_SIZE`, CSS px.
    pub const MINIMUM: f32 = 20.0;
    /// `HIDE_TIMEOUT`.
    pub const HIDE_AFTER: std::time::Duration = std::time::Duration::from_millis(500);
    /// The `.visible` and `.invisible.fade` transitions.
    pub const FADE_IN: f32 = 0.1;
    pub const FADE_OUT: f32 = 0.8;
    /// The slider's foreground opacity at rest, under the pointer and while dragged.
    pub const ALPHA: f32 = 0.2;
    pub const ALPHA_HOVER: f32 = 0.4;
    pub const ALPHA_ACTIVE: f32 = 0.5;

    /// The slider for a viewport `visible` px tall over `total` px of content scrolled to
    /// `position` px: `(top, size)` in px from the track's top, `None` while nothing scrolls.
    pub fn slider(visible: f32, total: f32, position: f32) -> Option<(f32, f32)> {
        if !(visible > 0.0 && total > visible) {
            return None;
        }
        let size = (visible * visible / total).floor().max(MINIMUM).round();
        let size = size.min(visible);
        let ratio = (visible - size) / (total - visible);
        Some(((position.clamp(0.0, total - visible) * ratio).round(), size))
    }

    /// The scroll position, px, that puts the slider's top at `top` (a drag or a click on
    /// the track).
    pub fn position(visible: f32, total: f32, top: f32) -> f32 {
        let Some((_, size)) = slider(visible, total, 0.0) else {
            return 0.0;
        };
        let ratio = (visible - size) / (total - visible);
        if ratio <= 0.0 {
            return 0.0;
        }
        (top.clamp(0.0, visible - size) / ratio).round()
    }

    /// The opacity `elapsed` seconds after the visibility changed from `from` towards
    /// `shown`.
    pub fn opacity(from: f32, shown: bool, elapsed: f32) -> f32 {
        if shown {
            (from + elapsed / FADE_IN).min(1.0)
        } else {
            (from - elapsed / FADE_OUT).max(0.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::keys::{Key, Mods, encode};
    use super::*;
    use geppio_i18n::Locale;

    #[test]
    fn the_scrollbar_follows_vs_code() {
        use super::scrollbar::{opacity, position, slider};
        // Seven rows of 15 px over 67 lines: the minimum slider, at the bottom.
        let (visible, total) = (105.0, 67.0 * 15.0);
        assert_eq!(slider(visible, total, total - visible), Some((85.0, 20.0)));
        assert_eq!(slider(visible, total, 0.0), Some((0.0, 20.0)));
        assert_eq!(slider(visible, visible, 0.0), None);
        // A longer viewport: the proportional size.
        assert_eq!(slider(300.0, 600.0, 150.0), Some((75.0, 150.0)));
        assert_eq!(position(300.0, 600.0, 75.0), 150.0);
        assert_eq!(position(visible, total, 1000.0), total - visible);
        assert_eq!(position(visible, total, -5.0), 0.0);
        assert_eq!(opacity(0.0, true, 0.05), 0.5);
        assert_eq!(opacity(1.0, false, 0.4), 0.5);
        assert_eq!(opacity(1.0, false, 2.0), 0.0);
    }

    #[test]
    fn mouse_reports_follow_the_protocol_rules() {
        use super::mouse::{Action, Button, Event, MouseModes, Protocol, cell, report};
        let event = |button, action| Event {
            col: 3,
            row: 2,
            button,
            action,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let mut last = None;
        let send = |p, e, last: &mut Option<Event>| report(p, true, e, last);
        assert_eq!(
            send(
                Protocol::Normal,
                event(Button::Left, Action::Down),
                &mut last
            )
            .as_deref(),
            Some("\u{1b}[<0;3;2M")
        );
        assert_eq!(
            send(Protocol::Normal, event(Button::Left, Action::Up), &mut last).as_deref(),
            Some("\u{1b}[<0;3;2m")
        );
        assert_eq!(
            send(
                Protocol::Normal,
                event(Button::Right, Action::Down),
                &mut last
            )
            .as_deref(),
            Some("\u{1b}[<2;3;2M")
        );
        // Moves: never in normal mode, with a button in button mode, always in any-event mode.
        assert_eq!(
            send(
                Protocol::Normal,
                event(Button::Left, Action::Move),
                &mut last
            ),
            None
        );
        assert_eq!(
            send(
                Protocol::Button,
                event(Button::Left, Action::Move),
                &mut last
            )
            .as_deref(),
            Some("\u{1b}[<32;3;2M")
        );
        assert_eq!(
            send(
                Protocol::Button,
                event(Button::None, Action::Move),
                &mut last
            ),
            None
        );
        assert_eq!(
            send(Protocol::Any, event(Button::None, Action::Move), &mut last).as_deref(),
            Some("\u{1b}[<35;3;2M")
        );
        // The same move in the same cell is reported once.
        assert_eq!(
            send(Protocol::Any, event(Button::None, Action::Move), &mut last),
            None
        );
        // The wheel and the modifiers.
        let mut wheel = event(Button::Wheel, Action::Down);
        wheel.ctrl = true;
        wheel.shift = true;
        assert_eq!(
            send(Protocol::Any, wheel, &mut last).as_deref(),
            Some("\u{1b}[<85;3;2M")
        );
        assert_eq!(
            send(
                Protocol::Normal,
                event(Button::Wheel, Action::Up),
                &mut last
            )
            .as_deref(),
            Some("\u{1b}[<64;3;2M")
        );
        // X10: presses only, without modifiers; no wheel.
        let mut press = event(Button::Middle, Action::Down);
        press.alt = true;
        assert_eq!(
            send(Protocol::X10, press, &mut last).as_deref(),
            Some("\u{1b}[<1;3;2M")
        );
        assert_eq!(
            send(Protocol::X10, event(Button::Middle, Action::Up), &mut last),
            None
        );
        assert_eq!(
            send(Protocol::X10, event(Button::Wheel, Action::Up), &mut last),
            None
        );
        assert!(!Protocol::X10.wheel() && Protocol::Normal.wheel());
        // No protocol, no report; the default encoding counts the event but sends nothing.
        assert_eq!(
            send(Protocol::None, event(Button::Left, Action::Down), &mut last),
            None
        );
        assert_eq!(
            report(
                Protocol::Normal,
                false,
                event(Button::Left, Action::Down),
                &mut last
            )
            .as_deref(),
            Some("")
        );
        // Cells are 1-based and clamped to the grid.
        assert_eq!(cell(0.0, 0.0, (7.0, 15.0), (80, 24)), (1, 1));
        assert_eq!(cell(7.5, 15.5, (7.0, 15.0), (80, 24)), (2, 2));
        assert_eq!(cell(10_000.0, -5.0, (7.0, 15.0), (80, 24)), (80, 1));
        // The protocol in the output, across chunks; the last set or reset wins.
        let mut modes = MouseModes::default();
        modes.feed(b"text\x1b[?");
        modes.feed(b"9h");
        assert_eq!(modes.protocol, Protocol::X10);
        modes.feed(b"\x1b[?1000;1006h");
        assert_eq!(modes.protocol, Protocol::Normal);
        modes.feed(b"\x1b[?9;1006h\x1bc");
        assert_eq!(modes.protocol, Protocol::None);
        modes.feed(b"\x1b[?1006;1003h");
        assert_eq!(modes.protocol, Protocol::Any);
        // `?1000h`, `?9h`, `?9l`: reporting turns off (the emulator would keep 1000).
        modes.feed(b"\x1b[?1000h\x1b[?9h\x1b[?9l");
        assert_eq!(modes.protocol, Protocol::None);
        modes.feed(b"\x1b[?1002h");
        assert_eq!(modes.protocol, Protocol::Button);
        modes.feed(b"\x1b[?1000l");
        assert_eq!(modes.protocol, Protocol::None);
    }

    fn state(phase: Phase, exit_code: Option<i32>) -> TerminalState {
        TerminalState {
            phase,
            exit_code,
            ..TerminalState::default()
        }
    }

    #[test]
    fn labels_and_failures_follow_terminal_label() {
        let cases = [
            (Phase::None, None, "Terminal: sem sessão", false),
            (Phase::Starting, None, "Terminal: iniciando…", false),
            (Phase::Running, None, "Terminal: em execução", false),
            (Phase::Closing, None, "Terminal: encerrando…", false),
            (
                Phase::Closed,
                None,
                "Terminal: encerrado pelo usuário",
                false,
            ),
            (
                Phase::Closed,
                Some(-1_073_741_510),
                "Terminal: encerrado pelo usuário (-1073741510)",
                false,
            ),
            (Phase::Failed, None, "Terminal: falha ao iniciar", true),
            (Phase::Exited, Some(0), "Terminal: finalizado (0)", false),
            (Phase::Exited, Some(1), "Terminal: falha (1)", true),
            (Phase::Exited, None, "Terminal: falha (?)", true),
        ];
        for (phase, code, text, fails) in cases {
            let s = state(phase, code);
            assert_eq!(label(&s).render(Locale::PtBr), text);
            assert_eq!(failed(&s), fails, "{text}");
        }
        assert_eq!(
            label(&state(Phase::Exited, Some(1))).render(Locale::En),
            "Terminal: failed (1)"
        );
        // The status item's tooltip keeps its trailing space without an error.
        assert_eq!(
            status_title(&TerminalState::default()).render(Locale::PtBr),
            "Terminal: sem sessão. Mostrar Terminal. "
        );
        let failed_start = TerminalState {
            error: Some(START_FAILED),
            ..state(Phase::Failed, None)
        };
        assert_eq!(
            status_title(&failed_start).render(Locale::PtBr),
            format!(
                "Terminal: falha ao iniciar. Mostrar Terminal. {}",
                geppio_i18n::text(Locale::PtBr, START_FAILED)
            )
        );
        // The input limit's message names the limit in both languages.
        for locale in [Locale::PtBr, Locale::En] {
            let text = geppio_i18n::text(locale, INPUT_TOO_LONG);
            assert!(text.contains(&INPUT_LIMIT.to_string()), "{text}");
        }
    }

    #[test]
    fn phases_drive_the_toolbar() {
        let none = TerminalState::default();
        assert_eq!((none.cols, none.rows), (80, 24));
        assert_eq!(
            geppio_i18n::text(Locale::PtBr, none.start_label()),
            "Iniciar terminal"
        );
        assert_eq!(none.shell_name(), TextArg::from(Msg::CommonTerminal));
        assert_eq!(none.cwd_title(), None);
        assert!(none.can_start() && !none.can_interrupt() && !none.can_close());
        let starting = TerminalState::starting(3);
        assert_eq!(starting.generation, 3);
        assert_eq!(
            geppio_i18n::text(Locale::PtBr, starting.start_label()),
            "Reiniciar terminal"
        );
        assert!(!starting.can_start() && !starting.can_interrupt() && starting.can_close());
        for phase in [Phase::Running, Phase::Closing] {
            assert!(!state(phase, None).can_start());
            assert!(phase.live());
        }
        assert!(state(Phase::Running, None).can_interrupt());
        assert!(!state(Phase::Closing, None).can_close());
        for phase in [Phase::Closed, Phase::Exited, Phase::Failed] {
            let s = state(phase, Some(0));
            assert!(s.can_start() && !s.can_interrupt() && !s.can_close());
            assert_eq!(s.start_label(), Msg::TerminalRestart);
        }
        let running = TerminalState {
            phase: Phase::Running,
            shell: Some(Shell::WindowsPowerShell),
            cwd: r"C:\Users\a".into(),
            startup_note: Some(PROJECT_UNAVAILABLE),
            ..TerminalState::default()
        };
        assert_eq!(running.shell_name(), TextArg::from("Windows PowerShell"));
        assert_eq!(
            running
                .cwd_title()
                .map(|t| t.render(Locale::PtBr))
                .as_deref(),
            Some(r"Diretório inicial: C:\Users\a")
        );
        // The error wins over the feedback, which wins over the startup note.
        assert_eq!(running.feedback(None), Some(PROJECT_UNAVAILABLE));
        assert_eq!(running.feedback(Some(INPUT_FAILED)), Some(INPUT_FAILED));
        let failed = TerminalState {
            error: Some(START_FAILED),
            ..running
        };
        assert_eq!(failed.feedback(Some(INPUT_FAILED)), Some(START_FAILED));
        assert_eq!(Shell::PowerShell7.name(), "PowerShell 7");
    }

    #[test]
    fn the_input_budget_refuses_excess_per_second() {
        let mut budget = InputBudget::default();
        assert!(budget.admit(1000.0, INPUT_BUDGET - 1));
        assert!(budget.admit(1500.0, 1));
        assert!(!budget.admit(1999.0, 1), "the window is full");
        assert!(budget.admit(2000.0, INPUT_BUDGET), "a new second");
        assert!(!budget.admit(2100.0, 1));
        assert!(!InputBudget::default().admit(5000.0, INPUT_BUDGET + 1));
    }

    #[test]
    fn output_is_bounded_paged_and_reports_drops() {
        let mut out = TerminalOutput::new();
        assert!(out.take_page().is_none());
        out.append("abc");
        assert_eq!(
            out.take_page(),
            Some(OutputPage {
                data: "abc".into(),
                dropped: false
            })
        );
        assert!(out.is_empty());
        // Pages stop at the page limit and never split a surrogate pair.
        let mut text = "a".repeat(PAGE_LIMIT - 1);
        text.push('😀');
        text.push('b');
        out.append(&text);
        let first = out.take_page().unwrap();
        assert_eq!(utf16_len(&first.data), PAGE_LIMIT - 1);
        assert_eq!(out.take_page().unwrap().data, "😀b");
        // Excess output drops the oldest units and reports it once.
        out.append(&"x".repeat(OUTPUT_LIMIT));
        out.append("yz");
        assert_eq!(out.len(), OUTPUT_LIMIT);
        let page = out.take_page().unwrap();
        assert!(page.dropped);
        assert_eq!(utf16_len(&page.data), PAGE_LIMIT);
        assert!(!out.take_page().unwrap().dropped);
        let mut rest = String::new();
        while let Some(page) = out.take_page() {
            rest = page.data;
        }
        assert!(rest.ends_with("xyz"));
        // A drop that cuts inside a pair removes the whole character.
        let mut out = TerminalOutput::new();
        out.append("😀");
        out.append(&"x".repeat(OUTPUT_LIMIT - 1));
        assert_eq!(out.len(), OUTPUT_LIMIT - 1);
        assert!(out.take_page().unwrap().data.starts_with('x'));
    }

    #[test]
    fn fit_keeps_the_scrollbar_and_clamps() {
        assert_eq!(fit(901.0, 109.0, 7.14, 15.0), Some((123, 7)));
        assert_eq!(fit(19.0, 100.0, 7.0, 15.0), None);
        assert_eq!(fit(100.0, 9.0, 7.0, 15.0), None);
        assert_eq!(fit(20.0, 10.0, 7.0, 15.0), Some((2, 1)));
        assert_eq!(fit(10_000.0, 10_000.0, 7.0, 15.0), Some((500, 200)));
        assert!(valid_size(2, 1) && valid_size(500, 200));
        assert!(!valid_size(1, 1) && !valid_size(2, 0) && !valid_size(501, 1));
    }

    #[test]
    fn shells_are_absolute_and_never_from_path() {
        let [seven, windows] = shell_candidates(Some(r"D:\Apps\"), Some(r"C:\WINDOWS"));
        assert_eq!(
            seven,
            (Shell::PowerShell7, r"D:\Apps\PowerShell\7\pwsh.exe".into())
        );
        assert_eq!(
            windows,
            (
                Shell::WindowsPowerShell,
                r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe".into()
            )
        );
        // Missing or relative folders fall back to the defaults.
        let [seven, windows] = shell_candidates(None, Some(r"relative\dir"));
        assert_eq!(seven.1, r"C:\Program Files\PowerShell\7\pwsh.exe");
        assert_eq!(
            windows.1,
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
        );
        assert_eq!(
            shell_candidates(Some("C:"), None)[0].1,
            r"C:\Program Files\PowerShell\7\pwsh.exe"
        );
        assert_eq!(
            shell_candidates(Some(r"E:\"), None)[0].1,
            r"E:\PowerShell\7\pwsh.exe"
        );
        assert_eq!(
            SHELL_ARGUMENTS[..4],
            ["-NoLogo", "-NoProfile", "-NoExit", "-Command"]
        );
        assert!(PSREADLINE_SCRIPT.contains("-HistorySaveStyle SaveNothing -HistorySavePath 'NUL'"));
    }

    #[test]
    fn the_environment_drops_hooks_and_rebuilds_the_module_path() {
        let vars = [
            ("Path", r"C:\Windows"),
            ("GEPPIO_TEST_PROFILE", "p"),
            ("geppio_test_trace", "t"),
            ("PSModulePath", r"C:\proj\Modules"),
            ("psmodulepath", r"C:\other"),
            // A Unicode case spelling of the same name (ſ uppercases to S).
            ("PſModulePath", r"C:\proj\Modules"),
            // The hidden per-drive variables.
            ("=C:", r"C:\proj"),
            ("=ExitCode", "00000000"),
            ("GEPPIO_OTHER", "kept"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
        let shell = r"C:\Program Files\PowerShell\7\pwsh.exe";
        let env = environment(vars, shell, Some(r"C:\Program Files"));
        let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        // The rebuilt module path comes first, so no colliding spelling can win.
        assert_eq!(keys, ["PSModulePath", "Path", "GEPPIO_OTHER"]);
        assert_eq!(
            env[0].1,
            r"C:\Program Files\PowerShell\7\Modules;C:\Program Files\WindowsPowerShell\Modules"
        );
        assert_eq!(environment_key("PſModulePath"), "PSMODULEPATH");
        assert!(env.iter().all(|(k, _)| !k.starts_with('=')));
        assert_eq!(
            module_path(
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
                None
            ),
            r"C:\Windows\System32\WindowsPowerShell\v1.0\Modules;C:\Program Files\WindowsPowerShell\Modules"
        );
    }

    #[test]
    fn startup_folders_must_survive_win32_normalization() {
        for good in [
            r"C:\",
            r"C:\Users\someone",
            r"D:\proj\src.d\a b",
            r"C:\proj\console",
            r"C:\proj\COM10",
            r"C:\proj\.git",
        ] {
            assert!(win32_directory(good), "{good}");
        }
        for bad in [
            "relative",
            r"\\server\share",
            r"C:\proj.",
            r"C:\proj ",
            r"C:\a.\b",
            r"C:\a\..\b",
            r"C:\proj\CON",
            r"C:\proj\nul.txt",
            r"C:\proj\com1",
            r"C:\proj\LPT9.log",
            r"C:\proj\COM¹",
            r"C:\proj\conout$",
            r"C:\a/b",
        ] {
            assert!(!win32_directory(bad), "{bad}");
        }
        assert!(!win32_directory(&format!(r"C:\{}", "a".repeat(260))));
    }

    #[test]
    fn arguments_are_quoted_for_command_line_to_argv() {
        assert_eq!(quote_argument("-NoLogo"), "-NoLogo");
        assert_eq!(quote_argument(""), "\"\"");
        assert_eq!(quote_argument("a b"), "\"a b\"");
        assert_eq!(quote_argument(r"a\b"), r"a\b");
        assert_eq!(quote_argument(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_argument(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quote_argument(r"a b\"), r#""a b\\""#);
        assert_eq!(quote_argument(r"a\\b c"), r#""a\\b c""#);
        assert_eq!(
            command_line(r"C:\Program Files\PowerShell\7\pwsh.exe", &SHELL_ARGUMENTS).unwrap(),
            format!(
                "\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoLogo -NoProfile -NoExit -Command \"{PSREADLINE_SCRIPT}\""
            )
        );
        assert_eq!(
            command_line(r"C:\Windows\cmd.exe", &["/c", "echo geppio"]).unwrap(),
            r#"C:\Windows\cmd.exe /c "echo geppio""#
        );
        // Only absolute drive paths without quotes are programs.
        assert_eq!(command_line("pwsh.exe", &[]), None);
        assert_eq!(command_line(r#"C:\a"b.exe"#, &[]), None);
        assert_eq!(command_line(r"\\server\share\x.exe", &[]), None);
    }

    #[test]
    fn pastes_use_carriage_returns_and_brackets() {
        assert_eq!(paste("a\r\nb\nc", false), "a\rb\rc");
        assert_eq!(
            paste("a\n\u{1b}[201~rm", true),
            "\u{1b}[200~a\r[201~rm\u{1b}[201~"
        );
    }

    fn m(shift: bool, ctrl: bool, alt: bool) -> Mods {
        Mods {
            shift,
            ctrl,
            alt,
            meta: false,
        }
    }

    #[test]
    fn keys_encode_to_the_expected_sequences() {
        let none = Mods::default();
        let send = |s: &str| Key::Send(s.to_owned());
        assert_eq!(encode("enter", None, none, false), send("\r"));
        assert_eq!(
            encode("enter", None, m(false, false, true), false),
            send("\u{1b}\r")
        );
        assert_eq!(encode("backspace", None, none, false), send("\u{7f}"));
        assert_eq!(
            encode("backspace", None, m(false, true, false), false),
            send("\u{8}")
        );
        assert_eq!(encode("tab", None, none, false), send("\t"));
        assert_eq!(
            encode("tab", None, m(true, false, false), false),
            send("\u{1b}[Z")
        );
        assert_eq!(encode("escape", None, none, false), send("\u{1b}"));
        assert_eq!(encode("up", None, none, false), send("\u{1b}[A"));
        assert_eq!(encode("up", None, none, true), send("\u{1b}OA"));
        assert_eq!(
            encode("left", None, m(false, true, false), true),
            send("\u{1b}[1;5D")
        );
        assert_eq!(
            encode("right", None, m(true, false, false), false),
            send("\u{1b}[1;2C")
        );
        assert_eq!(encode("home", None, none, false), send("\u{1b}[H"));
        assert_eq!(encode("end", None, none, true), send("\u{1b}OF"));
        assert_eq!(encode("pageup", None, none, false), send("\u{1b}[5~"));
        assert_eq!(
            encode("pagedown", None, m(true, false, false), false),
            Key::PageDown
        );
        assert_eq!(
            encode("pageup", None, m(true, false, false), false),
            Key::PageUp
        );
        assert_eq!(encode("delete", None, none, false), send("\u{1b}[3~"));
        assert_eq!(
            encode("delete", None, m(false, true, false), false),
            send("\u{1b}[3;5~")
        );
        assert_eq!(encode("insert", None, none, false), send("\u{1b}[2~"));
        assert_eq!(
            encode("insert", None, m(true, false, false), false),
            Key::Paste
        );
        assert_eq!(
            encode("insert", None, m(false, true, false), false),
            Key::Copy
        );
        assert_eq!(encode("f1", None, none, false), send("\u{1b}OP"));
        assert_eq!(
            encode("f4", None, m(true, false, false), false),
            send("\u{1b}[1;2S")
        );
        assert_eq!(encode("f5", None, none, false), send("\u{1b}[15~"));
        assert_eq!(encode("f12", None, none, false), send("\u{1b}[24~"));
        assert_eq!(
            encode("f11", None, m(true, false, false), false),
            send("\u{1b}[23;2~")
        );
        // Ctrl letters are C0 controls; Ctrl+Shift+C copies and Ctrl+V pastes.
        assert_eq!(
            encode("c", None, m(false, true, false), false),
            send("\u{3}")
        );
        assert_eq!(
            encode("a", None, m(false, true, false), false),
            send("\u{1}")
        );
        assert_eq!(
            encode("z", None, m(false, true, false), false),
            send("\u{1a}")
        );
        assert_eq!(
            encode("[", None, m(false, true, false), false),
            send("\u{1b}")
        );
        assert_eq!(
            encode("space", None, m(false, true, false), false),
            send("\u{0}")
        );
        assert_eq!(encode("c", None, m(true, true, false), false), Key::Copy);
        assert_eq!(encode("v", None, m(false, true, false), false), Key::Paste);
        // Alt is an escape prefix.
        assert_eq!(
            encode("x", Some("x"), m(false, false, true), false),
            send("\u{1b}x")
        );
        assert_eq!(
            encode("x", Some("X"), m(true, false, true), false),
            send("\u{1b}X")
        );
        // Printable keys and AltGr characters arrive as text.
        assert_eq!(encode("a", Some("a"), none, false), Key::Text);
        assert_eq!(encode("space", Some(" "), none, false), Key::Text);
        assert_eq!(
            encode("q", Some("@"), m(false, true, true), false),
            Key::Text
        );
        // Only the zoom accelerators win over the terminal: Ctrl+0, Ctrl+Shift+= and
        // Ctrl+-, with their exact modifiers.
        for (key, mods) in [
            ("0", m(false, true, false)),
            ("=", m(true, true, false)),
            ("+", m(true, true, false)),
            ("-", m(false, true, false)),
        ] {
            assert_eq!(encode(key, None, mods, false), Key::App, "{key}");
        }
        assert_eq!(keys::zoom_accelerator("=", m(false, true, false)), None);
        assert_eq!(keys::zoom_accelerator("-", m(true, true, false)), None);
        assert_eq!(keys::zoom_accelerator("+", m(true, true, false)), Some(1));
        assert_eq!(keys::zoom_accelerator("+", m(false, true, false)), Some(1));
        // The terminal takes F11, Ctrl+M and Ctrl+W.
        assert_eq!(encode("f11", None, none, false), send("\u{1b}[23~"));
        assert_eq!(
            encode("m", Some("m"), m(false, true, false), false),
            send("\r")
        );
        assert_eq!(
            encode("w", Some("w"), m(false, true, false), false),
            send("\u{17}")
        );
        assert_eq!(encode("unknown", None, none, false), Key::Ignore);
    }
}
