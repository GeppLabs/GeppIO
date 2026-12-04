//! The seven demonstration widgets. All content is synthetic; geometry and type are
//! measured at 1280×800.
use geppui::{
    Accessible, AutomationId, Metrics, Theme, css_weight, icon, scroll_area, spaced_text,
};
use gpui::{
    AnyElement, Div, Hsla, IntoElement, ParentElement, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder,
};

/// Demo widget identity and title.
pub const DEMO: [(&str, &str); 7] = [
    ("summary", "Panorama"),
    ("queue", "Fila de trabalho"),
    ("library", "Biblioteca"),
    ("notes", "Ideias em aberto"),
    ("activity", "Atividade"),
    ("properties", "Propriedades"),
    ("chart", "Ritmo"),
];

/// The render key of the host Explorer widget (`host:file-explorer`).
pub const FILE_EXPLORER: &str = "file-explorer";
/// The render key of the host file editor widget (`host:file-editor`).
pub const FILE_EDITOR: &str = "file-editor";
/// The render key of the host terminal widget (`host:terminal`).
pub const TERMINAL: &str = "terminal";
/// The render key of "Alterações Git" (`host:git-changes`).
pub const GIT_CHANGES: &str = "git-changes";

/// What this host draws for a widget type: a demo fixture, or a host widget it renders
/// itself (the Explorer, the file editor, the terminal), or a plugin widget's placeholder.
/// Other host types (no fixture) are not placeable here yet; the core keeps `fixture: None` for every real widget, so this key
/// lives on the app side.
pub fn render_key(t: &geppio_core::workbench::WidgetType) -> Option<String> {
    t.fixture.clone().or_else(|| match t.id.as_str() {
        "host:file-explorer" => Some(FILE_EXPLORER.to_owned()),
        "host:file-editor" => Some(FILE_EDITOR.to_owned()),
        "host:terminal" => Some(TERMINAL.to_owned()),
        geppio_core::git::WIDGET_TYPE => Some(GIT_CHANGES.to_owned()),
        // A plugin widget's key is its type identity: its frame shows the placeholder body.
        id if t.plugin_id.is_some() => Some(id.to_owned()),
        _ => None,
    })
}

/// What a plugin widget's placeholder says (`PluginWidgetBody` without a runtime).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginBody {
    /// The plugin is enabled and active: its content is not available in this version.
    Active,
    /// Paused, disabled or still activating ("Plugin desativado ou aguardando publicação.").
    Inactive,
    /// Declared only for recovery ("Widget ausente na geração atual. …").
    Missing,
}

/// The placeholder for an active plugin widget (no plugin code runs in this host).
pub const PLUGIN_UNAVAILABLE: &str = "Conteúdo do plugin indisponível nesta versão.";

thread_local! {
    /// Plugin widget render keys, their interned titles and body states (set by the plugin
    /// manager whenever the inventory or a phase changes).
    static PLUGIN_WIDGETS: std::cell::RefCell<Vec<(String, &'static str, PluginBody)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Interned plugin titles: one leak per distinct title (bounded by the inventory limits).
    static TITLES: std::cell::RefCell<std::collections::HashSet<&'static str>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

fn intern(text: &str) -> &'static str {
    TITLES.with(|titles| {
        let mut titles = titles.borrow_mut();
        if let Some(found) = titles.get(text) {
            return *found;
        }
        let leaked: &'static str = Box::leak(text.to_owned().into_boxed_str());
        titles.insert(leaked);
        leaked
    })
}

/// Replaces the plugin widget table: `(type id, title, body)`.
pub fn set_plugin_widgets(widgets: Vec<(String, String, PluginBody)>) {
    let table = widgets
        .into_iter()
        .map(|(id, title, body)| (id, intern(&title), body))
        .collect();
    PLUGIN_WIDGETS.with(|w| *w.borrow_mut() = table);
}

fn plugin_widget(key: &str) -> Option<(&'static str, PluginBody)> {
    PLUGIN_WIDGETS.with(|w| {
        w.borrow()
            .iter()
            .find(|(id, _, _)| id == key)
            .map(|(_, title, body)| (*title, *body))
    })
}

/// Whether the host draws this render key's content itself (it scrolls itself).
pub fn host_drawn(key: &str) -> bool {
    key == FILE_EXPLORER || key == FILE_EDITOR || key == TERMINAL || key == GIT_CHANGES
}

pub fn title(id: &str) -> &'static str {
    if id == FILE_EXPLORER {
        return "Explorador de arquivos";
    }
    if id == FILE_EDITOR {
        return "Editor de arquivo";
    }
    if id == TERMINAL {
        return "Terminal";
    }
    if id == GIT_CHANGES {
        return geppio_core::git::TITLE;
    }
    if let Some((title, _)) = plugin_widget(id) {
        return title;
    }
    DEMO.iter()
        .find(|(k, _)| *k == id)
        .map(|(_, t)| *t)
        .unwrap_or("Widget de teste")
}

/// Interactive state of the Propriedades demo (host model, not persisted in layout).
#[derive(Clone, Debug, PartialEq)]
pub struct Properties {
    pub name: String,
    pub comfortable: bool,
    pub details: bool,
}

impl Default for Properties {
    fn default() -> Self {
        Self {
            name: "Meu espaço de trabalho".into(),
            comfortable: false,
            details: true,
        }
    }
}

struct Ink {
    m: Metrics,
    t: Theme,
}

impl Ink {
    fn text(
        &self,
        size: f32,
        line: f32,
        weight: f32,
        color: Hsla,
        value: impl Into<SharedString>,
    ) -> Div {
        div()
            .text_size(self.m.px(size))
            .line_height(self.m.px(line))
            .font_weight(css_weight(weight))
            .text_color(color)
            .child(crate::i18n::t(&value.into()))
    }
    /// Text that is already composed from translated parts.
    fn raw(&self, size: f32, line: f32, weight: f32, color: Hsla, value: String) -> Div {
        div()
            .text_size(self.m.px(size))
            .line_height(self.m.px(line))
            .font_weight(css_weight(weight))
            .text_color(color)
            .child(SharedString::from(value))
    }
    fn caption(&self, value: &'static str, line: f32) -> Div {
        self.text(9.0, line, 400.0, self.t.text_muted, value)
    }
    fn tight(
        &self,
        size: f32,
        line: f32,
        weight: f32,
        spacing_px: f32,
        color: Hsla,
        value: &'static str,
    ) -> AnyElement {
        spaced_text(crate::i18n::t(value), self.m)
            .size(size, line)
            .weight(css_weight(weight))
            .color(color)
            .letter_spacing_em(spacing_px / size)
            .into_any_element()
    }
}

/// How a frame is drawn while editing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameLook {
    /// The last pointer-downed frame (`.widget-frame.selected`).
    pub selected: bool,
    /// Its last preview or drop was refused (`.widget-frame.invalid`).
    pub invalid: bool,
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
        .when(look.invalid, |el| {
            el.shadow(vec![
                gpui::BoxShadow::new(m.px(0.0), m.px(0.0), t.accent).spread_radius(m.px(1.0)),
            ])
        })
        .bg(t.surface)
        .when(look.vertical, |el| {
            let name = crate::i18n::t(title(id));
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
                            .child(crate::i18n::t(title(id))),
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

/// The frame a widget's content is drawn in. Every frame (and drag picture) is an
/// inline-size container, and two container queries adapt the fixtures to its content box
/// (the width minus the 1px border): `@container (max-width: 220px)` and
/// `@container (max-width: 209px)` (which wins where both apply).
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// The Bottom variants (`[data-owner-region="bottom"]`).
    pub bottom: bool,
    /// The frame's width in CSS pixels, border included.
    pub width: f64,
}

impl Fit {
    pub fn new(bottom: bool, width: impl Into<f64>) -> Self {
        Self {
            bottom,
            width: width.into(),
        }
    }
    fn within(self, max: f64) -> bool {
        self.width - 2.0 <= max
    }
    /// `@container (max-width: 220px)`.
    fn narrow(self) -> bool {
        self.within(220.0)
    }
    /// `@container (max-width: 209px)`.
    fn tight(self) -> bool {
        self.within(209.0)
    }
}

/// Widget content by id. `fit.bottom` selects the Bottom variants.
/// `name`: the live "Nome de exemplo" field of the visible frame; copies (drag pictures,
/// the floating Sidebar) show its text.
#[allow(clippy::too_many_arguments)]
pub fn content(
    id: &str,
    fit: Fit,
    m: Metrics,
    t: Theme,
    props: &Properties,
    on_props: impl Fn(Properties, &mut gpui::App) + Clone + 'static,
    name: Option<AnyElement>,
    locked: bool,
) -> AnyElement {
    let k = Ink { m, t };
    let compact = fit.bottom;
    match id {
        "summary" => {
            // Bottom: 4px 8px padding, a 14px statement and 3px gaps. A tight container: 10px
            // padding, a 16px statement and a 10/12 block eyebrow.
            let (px, py, size, gap) = if compact {
                (8.0, 4.0, 14.0, 3.0)
            } else if fit.tight() {
                (10.0, 10.0, 16.0, 7.0)
            } else {
                (17.0, 13.0, 20.0, 7.0)
            };
            let line = (size * 1.2f32 * 100.0).round() / 100.0;
            let (eyebrow, eyebrow_line) = if fit.tight() && !compact { (10.0, 12.0) } else { (13.0, 17.0) };
            div()
                .px(m.px(px))
                .py(m.px(py))
                .child(k.text(eyebrow, eyebrow_line, 400.0, t.text, "ESPAÇO EM CONSTRUÇÃO"))
                .child(
                    div()
                        .my(m.px(gap))
                        .child(k.tight(size, line, 500.0, -0.5, t.text, "Seu próximo"))
                        .child(k.tight(size, line, 500.0, -0.5, t.text, "ambiente de trabalho.")),
                )
                .child(div().mt(m.px(gap)).child(k.text(9.0, 12.0, 400.0, t.text_muted, "7 widgets de demonstração.")))
                .into_any_element()
        }
        "queue" => queue(&k).into_any_element(),
        "library" => {
            // Two columns; one in a narrow container; two again, denser, in a tight one.
            let (pad, gap, basis, min_h, tile_x, tile_y, tile_gap) = if fit.tight() {
                (8.0, 7.0, 0.45, 76.0, 6.0, 10.0, 7.0)
            } else if fit.narrow() {
                (14.0, 9.0, 1.0, 82.0, 11.0, 16.0, 12.0)
            } else {
                (14.0, 9.0, 0.45, 82.0, 11.0, 16.0, 12.0)
            };
            div()
            .p(m.px(pad))
            .flex()
            .flex_wrap()
            .gap(m.px(gap))
            .children([("archive-box", "Coleções"), ("cube", "Componentes"), ("photo", "Referências"), ("document-text", "Documentos")].map(|(glyph, label)| {
                div()
                    .flex_basis(gpui::relative(basis))
                    .flex_grow(1.0)
                    .min_w_0()
                    .min_h(m.px(min_h))
                    .px(m.px(tile_x))
                    .py(m.px(tile_y))
                    .flex()
                    .flex_col()
                    .gap(m.px(tile_gap))
                    .rounded(m.px(7.0))
                    .border(m.border(1.0))
                    .border_color(t.border)
                    .bg(t.input)
                    .child(icon(glyph, m).size(20.0).color(t.text_muted))
                    .child(k.text(9.0, 12.0, 400.0, t.text, label))
            }))
            .into_any_element()
        }
        "notes" => div()
            .p(m.px(if fit.narrow() { 10.0 } else { 18.0 }))
            .child(k.text(13.0, 17.0, 400.0, t.text, "NOTAS DE LABORATÓRIO"))
            .child(
                div()
                    .my(m.px(9.0))
                    .text_size(m.px(if fit.tight() { 16.0 } else { 19.0 }))
                    .line_height(m.px(if fit.tight() { 22.4 } else { 26.6 }))
                    .font_weight(css_weight(500.0))
                    .text_color(t.text)
                    .child(crate::i18n::t("Uma base, antes das ferramentas.")),
            )
            .child(div().my(m.px(12.0)).child(k.text(11.0, 19.8, 400.0, t.text_muted, "O objetivo aqui é experimentar a organização, a densidade e o comportamento dos widgets.")))
            .child(
                div()
                    .my(m.px(17.0))
                    .pl(m.px(10.0))
                    .border_l(m.border(2.0))
                    .border_color(t.accent)
                    .child(k.text(11.0, 19.8, 400.0, t.text, "O layout só muda quando você entra no modo de edição.")),
            )
            .child(div().my(m.px(12.0)).child(k.text(11.0, 19.8, 400.0, t.text_muted, "O cabeçalho é fixo. Sidebar, Main e Bottom são regiões irmãs.")))
            .child(k.caption("Texto fictício para testar leitura e rolagem.", 14.4))
            .into_any_element(),
        "activity" => div()
            .px(m.px(15.0))
            .py(m.px(2.0))
            .children((0..18).map(|i| {
                let title = ["Composição carregada", "Referência disponível", "Nova possibilidade"][i % 3];
                div()
                    .flex()
                    .gap(m.px(10.0))
                    .py(m.px(14.0))
                    .border_b(m.border(1.0))
                    .border_color(t.border)
                    .child(div().mt(m.px(5.0)).size(m.px(5.0)).flex_none().rounded_full().bg(t.text_muted))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            // An inline strong inside a 13px block: the line box is 17px tall.
                            .child(k.text(10.0, 17.0, 500.0, t.text, title))
                            .child(div().mt(m.px(4.0)).child(k.raw(9.0, 14.4, 400.0, t.text_muted, format!("{} {:02} {}", crate::i18n::t("Registro de exemplo"), i + 1, crate::i18n::t("· atividade simulada."))))),
                    )
            }))
            .into_any_element(),
        "properties" => properties(&k, fit, props, on_props, name, locked).into_any_element(),
        "chart" => chart(&k, compact, fit.tight()).into_any_element(),
        // The live Explorer, editor and terminal are drawn by the workbench; copies (drag
        // picture, flight) stay empty.
        FILE_EXPLORER | FILE_EDITOR | TERMINAL => div().into_any_element(),
        // `.host-plugin-content`: 0 11px 11px padding, the wrapped paragraph.
        key if key.starts_with("plugin:") => {
            let text = match plugin_widget(key).map(|(_, body)| body) {
                Some(PluginBody::Active) => PLUGIN_UNAVAILABLE,
                Some(PluginBody::Missing) => {
                    "Widget ausente na geração atual. Referência e posição preservadas para recuperação."
                }
                _ => "Plugin desativado ou aguardando publicação.",
            };
            div()
                .pt(m.px(0.0))
                .px(m.px(11.0))
                .pb(m.px(if compact { 6.0 } else { 11.0 }))
                .text_size(m.px(13.0))
                .line_height(m.px(17.0))
                .text_color(t.text)
                .child(crate::i18n::t(text))
                .into_any_element()
        }
        _ => k.text(13.0, 17.0, 400.0, t.text, "Widget de teste").into_any_element(),
    }
}

fn queue(k: &Ink) -> Div {
    let (m, t) = (k.m, k.t);
    let widths = [221.2 / 446.5, 88.02 / 446.5, 137.28 / 446.5];
    let cell = |w: f32| {
        div()
            .w(gpui::relative(w))
            .flex_none()
            .px(m.px(13.0))
            .py(m.px(12.0))
    };
    let header = ["Experimento", "Tipo", "Estado"];
    let rows = [
        ("Organizar uma composição", "Layout", "Explorar"),
        ("Experimentar o painel", "Surface", "Disponível"),
        ("Trocar a aparência", "Tema", "Disponível"),
        ("SDK para terceiros", "Futuro", "Fora desta base"),
    ];
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .pt(m.px(16.0))
                .px(m.px(14.0))
                .pb(m.px(10.0))
                .child(k.text(10.0, 14.0, 400.0, t.text_muted, "Conteúdo simulado"))
                .child(k.text(10.0, 14.0, 400.0, t.text_muted, "04 itens")),
        )
        .child(
            div()
                .flex()
                .border_b(m.border(1.0))
                .border_color(t.border)
                .children(header.iter().zip(widths).map(|(label, w)| {
                    cell(w).child(
                        spaced_text(crate::i18n::t(label).to_uppercase(), m)
                            .size(8.0, 11.0)
                            .weight(css_weight(500.0))
                            .color(t.text_muted)
                            .letter_spacing_em(0.8 / 8.0),
                    )
                })),
        )
        .children(rows.map(|(name, kind, status)| {
            div()
                .flex()
                .border_b(m.border(1.0))
                .border_color(t.border)
                .child(cell(widths[0]).child(k.text(10.0, 16.0, 400.0, t.text, name)))
                .child(cell(widths[1]).child(k.text(10.0, 16.0, 400.0, t.text, kind)))
                .child(
                    cell(widths[2]).child(
                        // The tag is inline: its padding does not grow the 16px line box.
                        div().h(m.px(16.0)).flex().items_center().child(
                            div()
                                .px(m.px(5.0))
                                .py(m.px(3.0))
                                .rounded(m.px(4.0))
                                .bg(t.input)
                                .whitespace_nowrap()
                                .child(k.text(8.0, 12.8, 400.0, t.text_muted, status)),
                        ),
                    ),
                )
        }))
        .child(div().px(m.px(13.0)).py(m.px(8.0)).child(k.caption(
            "Tabela de referência · não é uma fila real de tarefas.",
            14.4,
        )))
}

/// A labelled row (`grid-template-columns: 105px 1fr`); `stacked` is the narrow container's
/// single column with that gap.
fn field(
    k: &Ink,
    label: &'static str,
    height: f32,
    stacked: Option<f32>,
    control: AnyElement,
) -> Div {
    let m = k.m;
    let text = k.text(10.0, 14.0, 400.0, k.t.text, label);
    match stacked {
        Some(gap) => div()
            .flex()
            .flex_col()
            .gap(m.px(gap))
            .my(m.px(9.0))
            .child(text)
            .child(div().w_full().h(m.px(height)).child(control)),
        None => div()
            .flex()
            .items_center()
            .gap(m.px(10.0))
            .my(m.px(9.0))
            .child(div().w(m.px(105.0)).flex_none().child(text))
            .child(div().flex_1().h(m.px(height)).child(control)),
    }
}

fn properties(
    k: &Ink,
    fit: Fit,
    props: &Properties,
    on_props: impl Fn(Properties, &mut gpui::App) + Clone + 'static,
    name: Option<AnyElement>,
    locked: bool,
) -> Div {
    let (m, t) = (k.m, k.t);
    let boxed = |value: AnyElement| {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .px(m.px(8.0))
            .rounded(m.px(5.0))
            .border(m.border(1.0))
            .border_color(t.border)
            .bg(t.canvas)
            .text_size(m.px(10.0))
            .text_color(t.text)
            .child(value)
    };
    let choose_density = {
        let (on_props, props) = (on_props.clone(), props.clone());
        move |value: &SharedString, _: &mut gpui::Window, cx: &mut gpui::App| {
            on_props(
                Properties {
                    comfortable: value.as_ref() == "comfortable",
                    ..props.clone()
                },
                cx,
            )
        }
    };
    let toggle_details = {
        let (on_props, props) = (on_props.clone(), props.clone());
        move |_: &gpui::ClickEvent, _: &mut gpui::Window, cx: &mut gpui::App| {
            on_props(
                Properties {
                    details: !props.details,
                    ..props.clone()
                },
                cx,
            )
        }
    };
    let name = name.unwrap_or_else(|| {
        div()
            .child(SharedString::from(props.name.clone()))
            .into_any_element()
    });
    let stacked = if fit.tight() {
        Some(5.0)
    } else if fit.narrow() {
        Some(4.0)
    } else {
        None
    };
    let (px, py) = if fit.tight() {
        (10.0, 10.0)
    } else {
        (17.0, 13.0)
    };
    div()
        .px(m.px(px))
        .py(m.px(py))
        .child(div().mb(m.px(11.0)).child(k.text(
            10.0,
            14.0,
            400.0,
            t.text_muted,
            "Controles de demonstração. Não executam operações externas.",
        )))
        .child(field(
            k,
            "Nome de exemplo",
            32.0,
            stacked,
            boxed(name).into_any_element(),
        ))
        .child(field(
            k,
            "Visualização",
            34.0,
            stacked,
            if locked {
                // Inert while editing: the closed select, without its list.
                boxed(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(crate::i18n::t(if props.comfortable {
                            "Confortável"
                        } else {
                            "Compacta"
                        }))
                        .child(icon("chevron-down", m).size(12.0).color(t.text_muted))
                        .into_any_element(),
                )
                .into_any_element()
            } else {
                geppui::select(
                    "properties-density",
                    vec![
                        ("compact".into(), crate::i18n::t("Compacta")),
                        ("comfortable".into(), crate::i18n::t("Confortável")),
                    ],
                    if props.comfortable {
                        "comfortable"
                    } else {
                        "compact"
                    },
                )
                .label(crate::i18n::t("Visualização"))
                .metrics(34.0, 10.0, 14.0)
                .boxed(5.0, t.canvas, t.border, 8.0)
                .on_change(choose_density)
                .into_any_element()
            },
        ))
        .child(
            div()
                .automation_id("properties-details")
                .accessible_role(gpui::Role::CheckBox)
                .accessible_name(crate::i18n::t("Mostrar detalhes de exemplo"))
                .accessible_toggled(props.details.into())
                .mt(m.px(15.0))
                .flex()
                .items_center()
                .gap(m.px(7.0))
                .when(!locked, |el| el.cursor_pointer().on_click(toggle_details))
                .child(
                    div()
                        .size(m.px(13.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(m.px(3.0))
                        .when(props.details, |el| el.bg(t.accent))
                        .when(!props.details, |el| {
                            el.border(m.border(1.0))
                                .border_color(t.input_border)
                                .bg(t.canvas)
                        })
                        .when(props.details, |el| {
                            el.child(icon("check", m).size(11.0).color(t.primary_foreground))
                        }),
                )
                .child(k.text(10.0, 14.0, 400.0, t.text, "Mostrar detalhes de exemplo")),
        )
        .child(div().mt(m.px(13.0)).child(k.text(
            9.0,
            12.0,
            400.0,
            t.text_muted,
            "Interagir com um campo não desloca o widget.",
        )))
}

fn chart(k: &Ink, compact: bool, tight: bool) -> Div {
    let (m, t) = (k.m, k.t);
    let heights = [
        30.0, 45.0, 37.0, 63.0, 52.0, 81.0, 74.0, 92.0, 64.0, 85.0, 97.0, 78.0,
    ];
    let (pad_y, pad_x, bars) = if compact {
        (4.0, 8.0, 79.31)
    } else if tight {
        (10.0, 10.0, 62.0)
    } else {
        (12.0, 16.0, 62.0)
    };
    div()
        .px(m.px(pad_x))
        .py(m.px(pad_y))
        .child(
            div()
                .flex()
                .justify_between()
                .child(k.text(10.0, 14.0, 400.0, t.text, "Ritmo fictício"))
                .child(k.text(10.0, 14.0, 700.0, t.accent, "+24%")),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap(m.px(5.0))
                .h(m.px(bars))
                .my(m.px(if compact { 2.0 } else { 9.0 }))
                .children(heights.map(|h| {
                    div()
                        .flex_1()
                        .h(gpui::relative(h / 100.0))
                        .rounded_t(m.px(2.0))
                        .bg(t.accent_muted)
                })),
        )
        .child(k.caption(
            "Não representa memória, CPU nem métricas reais.",
            if compact { 11.7 } else { 14.4 },
        ))
}

#[cfg(test)]
mod tests {
    use super::Fit;

    #[test]
    fn fit_follows_the_container_queries() {
        // The content box is the frame minus its 1px border.
        assert!(!Fit::new(false, 223.0).narrow());
        assert!(Fit::new(false, 222.0).narrow() && !Fit::new(false, 222.0).tight());
        assert!(!Fit::new(false, 212.0).tight());
        assert!(Fit::new(false, 211.0).tight() && Fit::new(false, 211.0).narrow());
        // The floating Sidebar's frames (238px panel) are tight; the docked default is not.
        assert!(Fit::new(false, 205.0).tight());
        assert!(!Fit::new(false, 250.0).narrow());
    }
}
