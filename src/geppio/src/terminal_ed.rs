//! The terminal's escape handler: alacritty's `Term` with one difference, so the emulator
//! keeps its scrollback. `ESC [ 2 J` erases the screen in place
//! where alacritty scrolls the
//! screen's lines into history, which also pushes one blank line on an empty screen
//! (ConPTY clears the screen when a shell starts). Every other sequence goes to `Term`.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::cursor_icon::CursorIcon;
use alacritty_terminal::vte::ansi::{
    Attr, CharsetIndex, ClearMode, CursorShape, CursorStyle, Handler, Hyperlink, KeyboardModes,
    KeyboardModesApplyBehavior, LineClearMode, Mode, ModifyOtherKeys, PrivateMode, Rgb,
    ScpCharPath, ScpUpdateMode, StandardCharset, TabulationClearMode,
};

/// `Term` behind the erase-in-display rule (see the module docs).
pub struct TerminalHandler<'a, T: EventListener>(pub &'a mut Term<T>);

/// Erases every screen line in place, with the cursor's background, keeping the cursor and
/// the history: `ED 0` from the top-left corner.
fn erase_viewport<T: EventListener>(term: &mut Term<T>) {
    let cursor = term.grid().cursor.point;
    term.grid_mut().cursor.point = Point::new(Line(0), Column(0));
    term.clear_screen(ClearMode::Below);
    term.grid_mut().cursor.point = cursor;
}

impl<T: EventListener> Handler for TerminalHandler<'_, T> {
    fn set_title(&mut self, a0: Option<String>) {
        self.0.set_title(a0);
    }
    fn set_cursor_style(&mut self, a0: Option<CursorStyle>) {
        self.0.set_cursor_style(a0);
    }
    fn set_cursor_shape(&mut self, a0: CursorShape) {
        self.0.set_cursor_shape(a0);
    }
    fn input(&mut self, a0: char) {
        self.0.input(a0);
    }
    fn goto(&mut self, a0: i32, a1: usize) {
        self.0.goto(a0, a1);
    }
    fn goto_line(&mut self, a0: i32) {
        self.0.goto_line(a0);
    }
    fn goto_col(&mut self, a0: usize) {
        self.0.goto_col(a0);
    }
    fn insert_blank(&mut self, a0: usize) {
        self.0.insert_blank(a0);
    }
    fn move_up(&mut self, a0: usize) {
        self.0.move_up(a0);
    }
    fn move_down(&mut self, a0: usize) {
        self.0.move_down(a0);
    }
    fn identify_terminal(&mut self, a0: Option<char>) {
        self.0.identify_terminal(a0);
    }
    fn device_status(&mut self, a0: usize) {
        self.0.device_status(a0);
    }
    fn move_forward(&mut self, a0: usize) {
        self.0.move_forward(a0);
    }
    fn move_backward(&mut self, a0: usize) {
        self.0.move_backward(a0);
    }
    fn move_down_and_cr(&mut self, a0: usize) {
        self.0.move_down_and_cr(a0);
    }
    fn move_up_and_cr(&mut self, a0: usize) {
        self.0.move_up_and_cr(a0);
    }
    fn put_tab(&mut self, a0: u16) {
        self.0.put_tab(a0);
    }
    fn backspace(&mut self) {
        self.0.backspace();
    }
    fn carriage_return(&mut self) {
        self.0.carriage_return();
    }
    fn linefeed(&mut self) {
        self.0.linefeed();
    }
    fn bell(&mut self) {
        self.0.bell();
    }
    fn substitute(&mut self) {
        self.0.substitute();
    }
    fn newline(&mut self) {
        self.0.newline();
    }
    fn set_horizontal_tabstop(&mut self) {
        self.0.set_horizontal_tabstop();
    }
    fn scroll_up(&mut self, a0: usize) {
        self.0.scroll_up(a0);
    }
    fn scroll_down(&mut self, a0: usize) {
        self.0.scroll_down(a0);
    }
    fn insert_blank_lines(&mut self, a0: usize) {
        self.0.insert_blank_lines(a0);
    }
    fn delete_lines(&mut self, a0: usize) {
        self.0.delete_lines(a0);
    }
    fn erase_chars(&mut self, a0: usize) {
        self.0.erase_chars(a0);
    }
    fn delete_chars(&mut self, a0: usize) {
        self.0.delete_chars(a0);
    }
    fn move_backward_tabs(&mut self, a0: u16) {
        self.0.move_backward_tabs(a0);
    }
    fn move_forward_tabs(&mut self, a0: u16) {
        self.0.move_forward_tabs(a0);
    }
    fn save_cursor_position(&mut self) {
        self.0.save_cursor_position();
    }
    fn restore_cursor_position(&mut self) {
        self.0.restore_cursor_position();
    }
    fn clear_line(&mut self, a0: LineClearMode) {
        self.0.clear_line(a0);
    }
    fn clear_screen(&mut self, a0: ClearMode) {
        if matches!(a0, ClearMode::All) && !self.0.mode().contains(TermMode::ALT_SCREEN) {
            erase_viewport(self.0);
        } else {
            self.0.clear_screen(a0);
        }
    }
    fn clear_tabs(&mut self, a0: TabulationClearMode) {
        self.0.clear_tabs(a0);
    }
    fn set_tabs(&mut self, a0: u16) {
        self.0.set_tabs(a0);
    }
    fn reset_state(&mut self) {
        self.0.reset_state();
    }
    fn reverse_index(&mut self) {
        self.0.reverse_index();
    }
    fn terminal_attribute(&mut self, a0: Attr) {
        self.0.terminal_attribute(a0);
    }
    fn set_mode(&mut self, a0: Mode) {
        self.0.set_mode(a0);
    }
    fn unset_mode(&mut self, a0: Mode) {
        self.0.unset_mode(a0);
    }
    fn report_mode(&mut self, a0: Mode) {
        self.0.report_mode(a0);
    }
    fn set_private_mode(&mut self, a0: PrivateMode) {
        self.0.set_private_mode(a0);
    }
    fn unset_private_mode(&mut self, a0: PrivateMode) {
        self.0.unset_private_mode(a0);
    }
    fn report_private_mode(&mut self, a0: PrivateMode) {
        self.0.report_private_mode(a0);
    }
    fn set_scrolling_region(&mut self, a0: usize, a1: Option<usize>) {
        self.0.set_scrolling_region(a0, a1);
    }
    fn set_keypad_application_mode(&mut self) {
        self.0.set_keypad_application_mode();
    }
    fn unset_keypad_application_mode(&mut self) {
        self.0.unset_keypad_application_mode();
    }
    fn set_active_charset(&mut self, a0: CharsetIndex) {
        self.0.set_active_charset(a0);
    }
    fn configure_charset(&mut self, a0: CharsetIndex, a1: StandardCharset) {
        self.0.configure_charset(a0, a1);
    }
    fn set_color(&mut self, a0: usize, a1: Rgb) {
        self.0.set_color(a0, a1);
    }
    fn dynamic_color_sequence(&mut self, a0: String, a1: usize, a2: &str) {
        self.0.dynamic_color_sequence(a0, a1, a2);
    }
    fn reset_color(&mut self, a0: usize) {
        self.0.reset_color(a0);
    }
    fn clipboard_store(&mut self, a0: u8, a1: &[u8]) {
        self.0.clipboard_store(a0, a1);
    }
    fn clipboard_load(&mut self, a0: u8, a1: &str) {
        self.0.clipboard_load(a0, a1);
    }
    fn decaln(&mut self) {
        self.0.decaln();
    }
    fn push_title(&mut self) {
        self.0.push_title();
    }
    fn pop_title(&mut self) {
        self.0.pop_title();
    }
    fn text_area_size_pixels(&mut self) {
        self.0.text_area_size_pixels();
    }
    fn text_area_size_chars(&mut self) {
        self.0.text_area_size_chars();
    }
    fn set_hyperlink(&mut self, a0: Option<Hyperlink>) {
        self.0.set_hyperlink(a0);
    }
    fn set_mouse_cursor_icon(&mut self, a0: CursorIcon) {
        self.0.set_mouse_cursor_icon(a0);
    }
    fn report_keyboard_mode(&mut self) {
        self.0.report_keyboard_mode();
    }
    fn push_keyboard_mode(&mut self, a0: KeyboardModes) {
        self.0.push_keyboard_mode(a0);
    }
    fn pop_keyboard_modes(&mut self, a0: u16) {
        self.0.pop_keyboard_modes(a0);
    }
    fn set_keyboard_mode(&mut self, a0: KeyboardModes, a1: KeyboardModesApplyBehavior) {
        self.0.set_keyboard_mode(a0, a1);
    }
    fn set_modify_other_keys(&mut self, a0: ModifyOtherKeys) {
        self.0.set_modify_other_keys(a0);
    }
    fn report_modify_other_keys(&mut self) {
        self.0.report_modify_other_keys();
    }
    fn set_scp(&mut self, a0: ScpCharPath, a1: ScpUpdateMode) {
        self.0.set_scp(a0, a1);
    }
}
