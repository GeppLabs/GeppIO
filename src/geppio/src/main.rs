//! GeppIO desktop application (Windows first). Composes GeppUI and the pure `geppio-core` model.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app_host;
mod app_state;
mod areas;
mod automation;
mod bars;
mod bell_time;
mod catalog;
mod catalog_category;
#[cfg(any(test, feature = "automation"))]
mod channel;
// The automation channel is test-only: it builds only with debug assertions, which the shipped
// build never has. Its two builds keep them: `uitest`, and `perf`, the optimised test build,
// which `xtask check policy` holds to the release profile with debug assertions and nothing
// else; `check release-binary` refuses an executable that holds the channel.
#[cfg(all(feature = "automation", not(debug_assertions)))]
compile_error!(
    "the `automation` feature is test-only: build it with `--profile uitest` or `--profile perf`"
);
mod code_view;
mod compositions_controls;
mod compositions_fs;
mod compositions_import;
mod compositions_view;
mod contributed;
mod crash;
mod disk_follow;
mod disk_watch;
mod document_follow;
mod document_fs;
mod document_refused;
mod document_reload;
mod document_text;
mod document_view;
mod draft_fs;
mod edit;
mod edit_board;
mod edit_chrome;
mod edit_gestures;
mod edit_view;
mod executor_clock;
mod explorer_follow;
mod explorer_fs;
mod explorer_listing;
mod explorer_progress;
mod explorer_rows;
mod explorer_took;
mod explorer_trace;
mod explorer_tree;
mod explorer_view;
mod floating;
mod git_fs;
mod git_process;
mod git_queue;
mod git_text;
mod git_timing;
mod git_trace;
mod git_view;
mod host_fs;
mod keymap;
mod labels;
mod layout_store;
mod maximize_view;
mod missing_view;
mod options;
mod pairs_view;
mod panels;
mod plugins_bell;
mod plugins_panel;
mod plugins_start;
mod plugins_told;
mod plugins_ui;
mod prefs;
mod presentations_view;
mod project_told;
mod projects_fs;
mod projects_view;
mod quick_open_view;
mod rail_frame;
mod recovery_io;
mod recovery_view;
mod regions;
mod replace_fs;
mod said;
#[cfg(feature = "automation")]
mod samples;
mod scene;
mod search_fs;
mod search_results;
mod search_view;
mod status_bar;
mod surfaces;
mod terminal_ed;
mod terminal_session;
mod terminal_view;
#[cfg(feature = "automation")]
mod test_plugins;
#[cfg(test)]
mod testkit;
mod toast_view;
mod tools_fs;
mod tools_view;
mod whose;
mod widgets;
mod window_keys;
mod workbench;
mod workspace_fs;
mod workspace_view;
mod writes;
mod writes_ui;

use std::borrow::Cow;

use geppui::{Appearance, GeppuiAssets};
use gpui::{
    App, AppContext, AssetSource, Bounds, SharedString, TitlebarOptions, WindowBounds,
    WindowOptions, point, px, size,
};

// Seen by every module below under these names.
use geppio_app_core::{identity, layers, signal, text as i18n};

use crate::{options::Options, prefs::Prefs, workbench::Workbench};

/// GeppIO-owned artwork; GeppUI serves the shared icons.
struct Assets;

impl Assets {
    fn get(path: &str) -> Option<&'static [u8]> {
        match path {
            "avatar.png" => Some(include_bytes!("../assets/avatar.png")),
            "icons/workspace.svg" => Some(include_bytes!("../assets/icons/workspace.svg")),
            "icons/sidebar.svg" => Some(include_bytes!("../assets/icons/sidebar.svg")),
            "icons/empty-region.svg" => Some(include_bytes!("../assets/icons/empty-region.svg")),
            "icons/undo.svg" => Some(include_bytes!("../assets/icons/undo.svg")),
            "icons/redo.svg" => Some(include_bytes!("../assets/icons/redo.svg")),
            "icons/move.svg" => Some(include_bytes!("../assets/icons/move.svg")),
            "icons/git.svg" => Some(include_bytes!("../assets/icons/git.svg")),
            "icons/pin.svg" => Some(include_bytes!("../assets/icons/pin.svg")),
            "icons/star-filled.svg" => Some(include_bytes!("../assets/icons/star-filled.svg")),
            _ => GeppuiAssets::get(path),
        }
    }
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::get(path).map(Cow::Borrowed))
    }
    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(GeppuiAssets::list(path))
    }
}

fn main() {
    // The start of the application, for the channel's `stats` (automation builds only).
    #[cfg(feature = "automation")]
    channel::paint::started();
    // Before the framework's time library can look for its files.
    geppio_platform::environment::guard_time_zone_places();
    let options = Options::from_env(
        |key| std::env::var(key).ok(),
        &std::env::temp_dir(),
        &geppio_fs::RealDisk,
    );
    let prefs = Prefs::load(options.profile.as_ref());
    i18n::preset(
        i18n::I18n {
            preference: options.language.unwrap_or(prefs.locale()),
            system: i18n::system_locale(),
        }
        .locale(),
    );
    // Every write to the data folder runs on one background thread from here on.
    let mut options = options;
    options.writes = options.profile.as_ref().and_then(writes::Writes::start);
    crash::install(
        plugins_start::on_panic,
        options.profile.clone(),
        writes::writer(&options.writes).cloned(),
    );
    #[cfg(feature = "automation")]
    if let Err(problem) = test_plugins::start(&mut options) {
        // Never without them, as if they had nothing to show.
        eprintln!("GEPPIO_TEST_PLUGINS: {problem}");
        std::process::exit(2);
    }
    let mut appearance = Appearance::new(options.theme.clone().unwrap_or(prefs.theme()));
    // The emulated comparison zoom times the user's interface scale (Ctrl+=, Ctrl+-, Ctrl+0).
    appearance.zoom = options.zoom * prefs.zoom_factor();
    appearance.reduced_motion = options
        .reduced_motion
        .unwrap_or_else(geppio_platform::reduced_motion);
    let (width, height) = options.size.unwrap_or((1480.0, 980.0));
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            geppui::init(cx, appearance.clone());
            if let Err(error) = keymap::keymap().install(cx) {
                crash::window_failed(&error.to_string());
                cx.quit();
                return;
            }
            let zoom = options.zoom;
            // Centred on the work area; a window
            // larger than the work area starts at its top-left so the header stays on screen.
            let wanted = size(px(width * zoom), px(height * zoom));
            let bounds = match cx.primary_display() {
                Some(display) => {
                    let area = display.visible_bounds();
                    let x = area.origin.x + (area.size.width - wanted.width).max(px(0.0)) / 2.0;
                    let y = area.origin.y + (area.size.height - wanted.height).max(px(0.0)) / 2.0;
                    Bounds::new(point(x, y), wanted)
                }
                None => Bounds::centered(None, wanted, cx),
            };
            let window = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("GeppIO".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_min_size: Some(size(px(1000.0 * zoom), px(720.0 * zoom))),
                app_id: Some("GeppLabs.GeppIO".into()),
                ..Default::default()
            };
            let crash_test = options.crash;
            #[cfg(feature = "automation")]
            let channel_profile = channel::profile_for(&options);
            let options = options.clone();
            let opening = cx.open_window(window, move |window, cx| {
                cx.new(|cx| Workbench::new(&options, window, cx))
            });
            cx.spawn(async move |cx| {
                let opened = opening.await;
                cx.update(|cx| match opened {
                    Ok(_window) => {
                        #[cfg(feature = "automation")]
                        if let Some(profile) = channel_profile {
                            channel::start(profile, _window, cx);
                        }
                        cx.activate(true);
                        if crash_test {
                            crash::test_panic();
                        }
                    }
                    Err(error) => {
                        crash::window_failed(&error.to_string());
                        cx.quit();
                    }
                });
            })
            .detach();
        });
}
