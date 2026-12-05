//! The keys of the GeppUI components the application shows (text fields, the code editor
//! and its find widget, selects, popovers and menus, dialogs, scroll areas and segmented
//! controls), bound through GeppUI's keymap layer: its defaults, unchanged. The window's own
//! keys (`window_keys`) and the application's views handle their keys themselves.
use geppui::Keymap;

/// The application's keymap.
pub fn keymap() -> Keymap {
    Keymap::defaults()
}

#[cfg(test)]
mod tests {
    #[gpui::test]
    fn the_keymap_installs(cx: &mut gpui::TestAppContext) {
        let installed = cx.update(|cx| super::keymap().install(cx));
        assert_eq!(installed, Ok(()));
        assert!(!super::keymap().bindings().is_empty());
    }
}
