//! The window's own keys, handled before any other key of the Workbench, with their exact
//! modifiers:
//!
//! - the interface scale: Zoom In (Ctrl+= or Ctrl+Plus), Zoom Out (Ctrl+-) and Actual Size
//!   (Ctrl+0), from 50% to 300% in steps of 10%, kept in the preferences;
//! - full screen (F11) and minimize (Ctrl+M);
//! - Ctrl+W, which closes the current tab of the focused editor group as its close button
//!   does (a changed document asks first); with no tab it does nothing. The window closes
//!   with its own button and the system's keys (Alt+F4).
//!
//! Inside the terminal only the zoom keys arrive here: the terminal takes F11, Ctrl+M and
//! Ctrl+W.
use geppio_core::terminal::keys::{Mods, zoom_accelerator};
use geppui::Appearance;
use gpui::{Context, KeyDownEvent, Window};

use crate::i18n::{Msg, Text};
use crate::prefs::{ZOOM_DEFAULT, zoom_step};
use crate::workbench::Workbench;

impl Workbench {
    /// Handles `event` when it is one of the window's keys; returns whether it was.
    pub(crate) fn window_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        let ctrl = (k.modifiers.control || k.modifiers.platform) && !k.modifiers.alt;
        let mods = Mods {
            shift: k.modifiers.shift,
            ctrl: k.modifiers.control,
            alt: k.modifiers.alt,
            meta: k.modifiers.platform,
        };
        if let Some(step) = zoom_accelerator(&k.key, mods) {
            let next = match step {
                0 => ZOOM_DEFAULT,
                step => zoom_step(self.prefs.zoom, i32::from(step)),
            };
            self.set_zoom(next, cx);
            return true;
        }
        match (k.key.as_str(), ctrl, k.modifiers.shift) {
            ("f11", false, false) => window.toggle_fullscreen(),
            ("m", true, false) => window.minimize_window(),
            ("w", true, false) => {
                let side = self.documents.groups.active;
                self.document_close_occurrence(side, None, cx);
            }
            _ => return false,
        }
        true
    }

    /// Applies and keeps the interface scale `percent` (kept across launches).
    fn set_zoom(&mut self, percent: u32, cx: &mut Context<Self>) {
        if percent == self.prefs.zoom {
            return;
        }
        self.prefs.zoom = percent;
        cx.global_mut::<Appearance>().zoom = self.base_zoom * self.prefs.zoom_factor();
        if self.store_prefs().is_err() {
            let message = Text::new(Msg::SettingsPreferenceSessionOnly);
            self.edit.toast(&message, geppui::now(cx));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
