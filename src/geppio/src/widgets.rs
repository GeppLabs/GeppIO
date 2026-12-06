//! Widget frames and the render keys of the widgets the workbench draws itself. The sample
//! widgets of the test-only build are drawn by `samples`.
use geppui::{Metrics, Theme, css_weight, scroll_area};
use gpui::{
    AnyElement, Context, Div, IntoElement, ParentElement, ScrollHandle, SharedString, Styled, div,
    prelude::FluentBuilder,
};

use crate::i18n::Msg;
use crate::workbench::Workbench;

/// The render key of the host Explorer widget (`host:file-explorer`).
pub const FILE_EXPLORER: &str = "file-explorer";
/// The render key of the host file editor widget (`host:file-editor`).
pub const FILE_EDITOR: &str = "file-editor";
/// The render key of the host terminal widget (`host:terminal`).
pub const TERMINAL: &str = "terminal";
/// The render key of "Alterações Git" (`host:git-changes`).
pub const GIT_CHANGES: &str = "git-changes";

/// What this host draws for a widget type: a widget it renders itself (the Explorer, the
/// file editor, the terminal, Git changes) or a type with a fixed view identity (the samples
/// of the test-only build). Other types are not placeable here.
pub fn render_key(t: &geppio_core::workbench::WidgetType) -> Option<String> {
    t.fixture.clone().or_else(|| match t.id.as_str() {
        "host:file-explorer" => Some(FILE_EXPLORER.to_owned()),
        "host:file-editor" => Some(FILE_EDITOR.to_owned()),
        "host:terminal" => Some(TERMINAL.to_owned()),
        geppio_core::git::WIDGET_TYPE => Some(GIT_CHANGES.to_owned()),
        _ => None,
    })
}

/// The icon of a widget type in the catalog and the bar form: the grid, or a sample's own
/// in the test-only build.
pub fn glyph(type_id: &str) -> &'static str {
    #[cfg(feature = "automation")]
    if let Some(glyph) = crate::samples::glyph(type_id) {
        return glyph;
    }
    let _ = type_id;
    "squares-2x2"
}

/// Whether the host draws this render key's content itself (it scrolls itself).
pub fn host_drawn(key: &str) -> bool {
    key == FILE_EXPLORER || key == FILE_EDITOR || key == TERMINAL || key == GIT_CHANGES
}

/// The title of a frame by its render key, in the current language.
pub fn title(key: &str) -> SharedString {
    let msg = match key {
        FILE_EXPLORER => Msg::WidgetsFileExplorer,
        FILE_EDITOR => Msg::WidgetsFileEditor,
        TERMINAL => Msg::CommonTerminal,
        GIT_CHANGES => Msg::WidgetsGitChanges,
        _ => {
            #[cfg(feature = "automation")]
            if let Some(title) = crate::samples::title(key) {
                return title.into();
            }
            Msg::WidgetsTestWidget
        }
    };
    crate::i18n::t(msg)
}

/// How a frame is drawn while editing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameLook {
    /// The last pointer-downed frame (`.widget-frame.selected`).
    pub selected: bool,
    /// Its last preview or drop was refused (`.widget-frame.invalid`).
    pub invalid: bool,
    /// Its grip holds the keyboard focus: a 2px focus ring outside the border.
    pub focused: bool,
    /// Content is inert while editing (`contentLocked`): its scroll keeps its offset and the
    /// wheel goes to the region; its controls are drawn without interaction.
    pub locked: bool,
    /// A closed panel: only its 31px bar (`[data-panel-open="false"]`).
    pub bar: bool,
    /// A closed panel on the left or right edge: a 31px column whose title runs down
    /// (`writing-mode: vertical-rl`; GPUI cannot rotate text, so the letters stack).
    pub vertical: bool,
    /// A closed free panel keeps 105px for its controls (`padding-right: 105px`).
    pub free_bar: bool,
    /// The content scrolls itself (`.widget-content:has(> .file-explorer) { overflow: hidden }`).
    pub fill: bool,
    /// The header holds the surface actions (`padding-right: 42px` for the maximize button).
    pub surface_actions: bool,
}

/// The frame of a widget: 1px border, 12px radius, surface background, heading and a
/// scrolling content area. `compact` is the Bottom heading (28px, 13/18 title).
pub fn frame(
    id: &str,
    compact: bool,
    m: Metrics,
    t: Theme,
    content: AnyElement,
    scroll: &ScrollHandle,
    look: FrameLook,
) -> Div {
    let (heading_h, pad_y, title_size, title_line) = if look.bar {
        (31.0, 6.0, 11.0, 18.0)
    } else if compact {
        (28.0, 5.0, 13.0, 18.0)
    } else {
        (42.0, 11.0, 16.0, 20.0)
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(m.px(12.0))
        .border(m.border(1.0))
        .border_color(if look.selected || look.invalid {
            t.accent
        } else {
            t.border
        })
        // `--warning` is the accent: a 1px ring outside the border.
        .when(look.invalid && !look.focused, |el| {
            el.shadow(vec![
                gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.accent).spread_radius(m.px(1.0)),
            ])
        })
        .when(look.focused, |el| {
            el.shadow(vec![
                gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.ring).spread_radius(m.px(2.0)),
            ])
        })
        .bg(t.surface)
        .when(look.vertical, |el| {
            let name = title(id);
            el.child(
                div()
                    .flex_none()
                    .w(m.px(31.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .overflow_hidden()
                    .pt(m.px(9.0))
                    .pb(m.px(130.0))
                    .text_size(m.px(11.0))
                    .line_height(m.px(13.0))
                    .font_weight(css_weight(650.0))
                    .text_color(t.text)
                    .children(name.chars().map(|c| div().child(c.to_string()))),
            )
        })
        .when(!look.vertical, |el| {
            el.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .min_h(m.px(heading_h))
                    .pl(m.px(11.0))
                    .pr(m.px(if look.free_bar {
                        105.0
                    } else if look.surface_actions {
                        42.0
                    } else {
                        11.0
                    }))
                    .py(m.px(pad_y))
                    .text_size(m.px(title_size))
                    .line_height(m.px(title_line))
                    .font_weight(css_weight(650.0))
                    .text_color(t.text)
                    // `.widget-heading > strong` wraps a long title ("Explorador de /
                    // arquivos") and the heading grows; a closed panel's 31px bar keeps one line.
                    .child(
                        div()
                            .min_w_0()
                            .when(look.bar, |el| {
                                el.overflow_hidden().whitespace_nowrap().text_ellipsis()
                            })
                            .child(title(id)),
                    ),
            )
        })
        .when(!look.bar, |el| {
            el.child(
                if compact || look.fill {
                    // Bottom content clips instead of scrolling (`[data-owner-region="bottom"] .widget-content`).
                    div().flex_1().min_h_0().overflow_hidden().child(content)
                } else {
                    div().flex_1().min_h_0().child(
                        scroll_area(
                            format!("widget-scroll-{}", crate::identity::kebab(id)),
                            scroll,
                        )
                        .thin()
                        .arrows(true)
                        .locked(look.locked)
                        .child(content),
                    )
                }
                .relative(),
            )
        })
}

impl Workbench {
    /// The content of a frame by its render key: a sample in the test-only build, an empty
    /// copy of a widget the workbench draws in place (the Explorer, the editor, the terminal:
    /// a drag picture or a flight), or the placeholder text. `bottom` and `width` are the
    /// frame's region and width; `live` is the visible frame outside Edit, whose sample
    /// fields take input; `locked` draws controls without interaction.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn widget_content(
        &mut self,
        key: &str,
        bottom: bool,
        width: f64,
        live: bool,
        locked: bool,
        m: Metrics,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "automation")]
        if let Some(content) = self.sample_content(key, bottom, width, live, locked, m, t, cx) {
            return content;
        }
        let _ = (bottom, width, live, locked, cx);
        match key {
            FILE_EXPLORER | FILE_EDITOR | TERMINAL => div().into_any_element(),
            _ => div()
                .text_size(m.px(13.0))
                .line_height(m.px(17.0))
                .font_weight(css_weight(400.0))
                .text_color(t.text)
                .child(crate::i18n::t(Msg::WidgetsTestWidget))
                .into_any_element(),
        }
    }
}
