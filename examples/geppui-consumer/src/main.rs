//! A host of its own built on GeppUI's public API only: a theme switch over the built-in
//! themes and the host's own ([`setup`]), GeppUI's texts in the host's language, a text field
//! whose select-all key the host rebound, buttons, a popover, a dialog, a scroll area, an
//! interruptible transition, a segmented control with a sliding indicator, and a widget
//! board with a free area and a vertical stack (drag, resize, transfer with refusals,
//! undo/redo, keyboard move, edit mode switched on and off, and announcements of each
//! completed gesture in the host's language). A second window shows a virtual list of
//! 100,000 rows and a tree of 1,000 folders ([`lists`]).
#![forbid(unsafe_code)]

use std::rc::Rc;

mod board;
mod lists;
mod setup;

use board::{Kind, Model, Zone, refusal_text};
use geppui::{
    AnchorHandle, GeppuiAssets, Metrics, Rect, Segment, TextField, Transition, anchor_probe,
    button, dialog, icon_button, menu_item,
    motion::{self, duration},
    popover, scroll_area, segmented, spaced_text,
};
use geppui_board_view::board::{Direction, Gesture, Widget};
use geppui_board_view::{
    Announcement, AreaView, BoardEvent, BoardIds, BoardModel, BoardView, Chrome, Grip, KeyInput,
    KeyboardChrome, Press, Scene, Shown, WidgetContent,
};
use gpui::{
    AnyElement, App, AppContext, Bounds as WindowRect, Context, Entity, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, div, point,
    prelude::FluentBuilder, px, size,
};

// ---- the demo window ----------------------------------------------------------------------

struct Demo {
    open: bool,
    dialog: bool,
    anchor: AnchorHandle,
    slide: Transition,
    /// The segmented control's selection.
    view_mode: usize,
    scroll: ScrollHandle,
    focus: FocusHandle,
    model: Model,
    view: BoardView<Zone>,
    /// The stack's scroll handle (a vertical stack grows downwards).
    stack_scroll: ScrollHandle,
    /// The areas as laid out at the last render, and its metrics.
    areas: Vec<AreaView<Zone>>,
    m: Metrics,
    status: (String, bool),
    /// A text field: Ctrl+Shift+A selects its text ([`setup::keymap`]).
    name: Entity<TextField>,
}

impl Demo {
    fn toggle_slide(&mut self, cx: &mut Context<Self>) {
        let target = if self.slide.target() > 0.0 {
            0.0
        } else {
            240.0
        };
        let d = geppui::appearance(cx).duration(duration::REGION);
        self.slide.request(target, d, motion::REGION);
        cx.notify();
    }

    fn lay_out(&mut self, m: Metrics) {
        self.m = m;
        self.areas = Zone::ALL
            .into_iter()
            .map(|z| {
                let view = AreaView::of(z, self.model.area(z), z.container());
                if z == Zone::Stack {
                    view.scrolled_by(&self.stack_scroll)
                } else {
                    view
                }
            })
            .collect();
    }

    fn report(&mut self, events: Vec<BoardEvent<Zone>>) {
        for e in events {
            let title = |id: &str| self.model.widget(id).data.label();
            self.status = match &e {
                BoardEvent::Started { id, gesture } => (
                    format!(
                        "{} {}",
                        if *gesture == Gesture::Move {
                            "Movendo"
                        } else {
                            "Redimensionando"
                        },
                        title(id)
                    ),
                    false,
                ),
                BoardEvent::Preview { .. } => continue,
                BoardEvent::Committed { id } => (format!("{}: gesto concluído.", title(id)), false),
                BoardEvent::Transferred { id, to } => {
                    (format!("{} foi para {}.", title(id), to.label()), false)
                }
                BoardEvent::Dropped { id, .. } => (format!("{} foi colocado.", title(id)), false),
                BoardEvent::Inserted { .. } => continue,
                BoardEvent::Cancelled { .. } => ("Gesto cancelado.".to_owned(), false),
                BoardEvent::Refused { id, refusal } => {
                    let zone = self.view.zones.over();
                    (
                        format!("{}: {}", title(id), refusal_text(refusal, zone)),
                        true,
                    )
                }
                BoardEvent::Clicked { id } => (
                    format!("Alça de {}: arraste ou use as setas.", title(id)),
                    false,
                ),
            };
        }
    }

    fn board_press(&mut self, press: &Press, e: &MouseDownEvent, cx: &mut Context<Self>) {
        let (now, reduced) = (geppui::now(cx), geppui::appearance(cx).reduced_motion);
        let pos = (self.m.css(e.position.x), self.m.css(e.position.y));
        let areas = self.areas.clone();
        let scene = Scene {
            areas: &areas,
            m: self.m,
            now,
            reduced,
        };
        let events = self.view.press(press, pos, &scene, &mut self.model);
        self.report(events);
        cx.notify();
    }

    /// A key of a focused grip; whether the board took it.
    fn board_key(&mut self, press: &Press, input: KeyInput, cx: &mut Context<Self>) -> bool {
        let (now, reduced) = (geppui::now(cx), geppui::appearance(cx).reduced_motion);
        let areas = self.areas.clone();
        let scene = Scene {
            areas: &areas,
            m: self.m,
            now,
            reduced,
        };
        let Some(events) = self.view.key(press, input, &scene, &mut self.model) else {
            return false;
        };
        if !events.is_empty() {
            self.report(events);
            cx.notify();
        }
        true
    }

    fn history(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.view.busy() {
            return;
        }
        let (now, reduced) = (geppui::now(cx), geppui::appearance(cx).reduced_motion);
        let areas = self.areas.clone();
        let scene = Scene {
            areas: &areas,
            m: self.m,
            now,
            reduced,
        };
        let done = self.view.flip(&scene, &mut self.model, |model| {
            if redo {
                model.tx.redo()
            } else {
                model.tx.undo()
            }
        });
        if done {
            self.status = (
                if redo { "Refeito." } else { "Desfeito." }.to_owned(),
                false,
            );
        }
        cx.notify();
    }

    /// Enters or leaves edit mode: outside it the frames show no chrome and take no gesture.
    fn toggle_editing(&mut self, cx: &mut Context<Self>) {
        let (now, reduced) = (geppui::now(cx), geppui::appearance(cx).reduced_motion);
        let areas = self.areas.clone();
        let scene = Scene {
            areas: &areas,
            m: self.m,
            now,
            reduced,
        };
        let editing = !self.view.editing();
        let events = self.view.set_editing(editing, &scene, &mut self.model);
        self.report(events);
        cx.notify();
    }
}

/// What the demo draws for each widget: its card, and the edit chrome with keyboard move
/// and resize and the last announcement in Portuguese.
struct Cards<'a> {
    m: Metrics,
    t: geppui::Theme,
    model: &'a Model,
    ids: BoardIds,
    host: WeakEntity<Demo>,
    /// The widget the last announcement is about and its sentence.
    announcement: Option<(String, SharedString)>,
}

impl WidgetContent<Zone> for Cards<'_> {
    fn content(&mut self, shown: &Shown<Zone>, _: &mut Window, _: &mut App) -> AnyElement {
        let state = shown.state;
        card(
            self.m,
            &self.t,
            self.model.widget(&shown.id),
            shown.rect,
            state.selected,
            state.blocked,
        )
    }

    fn chrome(&mut self, shown: &Shown<Zone>) -> Option<Chrome> {
        let (id, zone) = (shown.id.clone(), shown.area?);
        let title = self.model.widget(&id).data.label();
        let (v1, v2) = (self.host.clone(), self.host.clone());
        let announcement = self
            .announcement
            .as_ref()
            .filter(|(widget, _)| *widget == id)
            .map(|(_, text)| text.clone());
        Some(Chrome {
            id: id.clone(),
            heading: 34.0,
            zones: self.model.zones(&id, zone),
            grip: Some(Grip {
                group: self.ids.group(&id),
                icon: "arrows-pointing-out".into(),
            }),
            zone_title: Rc::new(|d: Direction| {
                SharedString::from(format!("Redimensionar pela {}", side(d)))
            }),
            on_press: Rc::new(move |press, e, _, cx| {
                let _ = v1.update(cx, |this, cx| this.board_press(press, e, cx));
            }),
            keyboard: Some(KeyboardChrome {
                on_key: Rc::new(move |press, input, _, cx| {
                    v2.update(cx, |this, cx| this.board_key(press, input, cx))
                        .unwrap_or(false)
                }),
                grip_label: SharedString::from(format!("Mover {title}")),
                description: announcement.or_else(|| {
                    Some("Setas movem; Shift dá passos maiores; Ctrl com as setas redimensiona; Esc cancela.".into())
                }),
            }),
        })
    }
}

/// The demo's sentence about a completed gesture.
fn announce(a: &Announcement<Zone>, title: &str) -> String {
    match a {
        Announcement::Moved { rect, .. } => {
            format!("{title} foi para {:.0}, {:.0}.", rect.x, rect.y)
        }
        Announcement::Resized { rect, .. } => {
            format!("{title} agora mede {:.0} por {:.0}.", rect.w, rect.h)
        }
        Announcement::Transferred { area, .. } => format!("{title} foi para {}.", area.label()),
        Announcement::Added { area, .. } => format!("{title} entrou em {}.", area.label()),
        Announcement::Dropped { .. } => format!("{title} foi colocado."),
        Announcement::Cancelled { .. } => format!("{title}: gesto cancelado."),
        Announcement::Refused { .. } => format!("{title} ficou onde estava."),
    }
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = geppui::theme(cx);
        let m = geppui::metrics(window, cx);
        let now = geppui::now(cx);
        let reduced = geppui::appearance(cx).reduced_motion;
        let x = self.slide.sample(now) as f32;
        self.lay_out(m);
        self.view.settle(now);
        let areas = self.areas.clone();
        let scene = Scene {
            areas: &areas,
            m,
            now,
            reduced,
        };
        let (events, scrolled) = self.view.tick(&scene, &mut self.model);
        self.report(events);
        if self.slide.animating(now) || self.view.animating(now) || scrolled {
            window.request_animation_frame();
        }
        let view = cx.entity().downgrade();
        let view2 = view.clone();
        let controls = div()
            .absolute()
            .left_0()
            .top_0()
            .w(m.px(380.0))
            .p(m.px(22.0))
            .flex()
            .flex_col()
            .gap(m.px(16.0))
            .child(
                spaced_text("GEPPUI", m)
                    .size(14.0, 22.0)
                    .color(t.text_muted)
                    .letter_spacing_em(0.08),
            )
            .child(
                div()
                    .flex()
                    .gap(m.px(11.0))
                    .child(button("theme").label("Alternar tema").on_click(cx.listener(
                        |_, _, _, cx| {
                            let next = setup::next_theme(geppui::appearance(cx).theme_name());
                            geppui::appearance_mut(cx).set_theme(next);
                            cx.refresh_windows();
                        },
                    )))
                    .child(
                        div()
                            .w(m.px(260.0))
                            .h(m.px(36.0))
                            .px(m.px(9.0))
                            .flex()
                            .items_center()
                            .rounded(m.px(8.0))
                            .border(m.border(1.0))
                            .border_color(t.input_border)
                            .bg(t.input)
                            .child(self.name.clone()),
                    )
                    .child(
                        button("slide")
                            .label("Mover")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_slide(cx))),
                    )
                    .child(
                        div().relative().child(anchor_probe(&self.anchor)).child(
                            icon_button("menu", "ellipsis-horizontal")
                                .label("Menu")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open = !this.open;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            // A segmented control: the pill slides (interruptible) and its accent label
            // travels with it.
            .child({
                let modes = view.clone();
                segmented(
                    "view-mode",
                    vec![
                        Segment::new("mode-list", "Lista").icon("queue-list"),
                        Segment::new("mode-grid", "Grade").icon("squares-2x2"),
                        Segment::new("mode-stack", "Pilha")
                            .icon("rectangle-stack")
                            .name("Pilha de cartões"),
                    ],
                )
                .label("Visualização")
                .selected(Some(self.view_mode))
                .on_select(move |i, _, cx| {
                    let _ = modes.update(cx, |this, cx| {
                        this.view_mode = i;
                        cx.notify();
                    });
                })
            })
            .child(
                div().relative().h(m.px(40.0)).child(
                    div()
                        .absolute()
                        .left(m.px(x))
                        .size(m.px(40.0))
                        .rounded(m.px(8.0))
                        .bg(t.accent),
                ),
            )
            .child(
                div()
                    .h(m.px(160.0))
                    .w(m.px(320.0))
                    .border(m.border(1.0))
                    .border_color(t.border)
                    .rounded(m.px(12.0))
                    .bg(t.surface)
                    .child(
                        scroll_area("list", &self.scroll).children((1..=20).map(|i| {
                            div()
                                .px(m.px(11.0))
                                .py(m.px(6.0))
                                .child(format!("Item {i}"))
                        })),
                    ),
            );

        // The board: the toolbar, each area's container with its frames, and the overlays.
        let busy = self.view.busy();
        let (can_undo, can_redo) = (self.model.tx.can_undo(), self.model.tx.can_redo());
        let toolbar = div()
            .absolute()
            .left(m.px(400.0))
            .top(m.px(22.0))
            .flex()
            .items_center()
            .gap(m.px(11.0))
            .child(
                spaced_text("BOARD", m)
                    .size(14.0, 22.0)
                    .color(t.text_muted)
                    .letter_spacing_em(0.08),
            )
            .child(
                button("undo")
                    .label("Desfazer")
                    .disabled(busy || !can_undo)
                    .on_click(cx.listener(|this, _, _, cx| this.history(false, cx))),
            )
            .child(
                button("redo")
                    .label("Refazer")
                    .disabled(busy || !can_redo)
                    .on_click(cx.listener(|this, _, _, cx| this.history(true, cx))),
            )
            .child(
                button("editing")
                    .label(if self.view.editing() {
                        "Concluir edição"
                    } else {
                        "Editar"
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_editing(cx))),
            );
        let mut layers: Vec<AnyElement> =
            vec![controls.into_any_element(), toolbar.into_any_element()];
        let frames = self.model.frames();
        let announcement = self.view.announcement().map(|a| {
            let title = self.model.widget(a.widget()).data.label();
            (
                a.widget().to_owned(),
                SharedString::from(announce(a, title)),
            )
        });
        let mut cards = Cards {
            m,
            t: t.clone(),
            model: &self.model,
            ids: self.view.ids().clone(),
            host: view.clone(),
            announcement,
        };
        for zone in Zone::ALL {
            let (cx0, cy0, cw, ch) = zone.container();
            let area = self.model.area(zone);
            let inset = area.inset;
            let header = format!(
                "{} · folga {:.0} · até {} widgets{}",
                zone.label(),
                area.gap,
                area.budget,
                if zone == Zone::Stack {
                    " · sem gráficos"
                } else {
                    ""
                }
            );
            layers.push(
                div()
                    .absolute()
                    .left(m.px(cx0 as f32))
                    .top(m.px(cy0 as f32 - 22.0))
                    .text_size(m.px(11.0))
                    .text_color(t.text_muted)
                    .child(header)
                    .into_any_element(),
            );
            let children = self
                .view
                .frames(zone, &scene, &frames, &mut cards, window, cx);
            let world = frames
                .iter()
                .filter(|f| f.area == zone)
                .map(|f| f.rect.bottom())
                .fold(0.0f32, f32::max);
            let port = div()
                .absolute()
                .left(m.px(inset.x as f32))
                .top(m.px(inset.y as f32))
                .w(m.px((cw - 2.0 * inset.x) as f32))
                .h(m.px(world.max((ch - 2.0 * inset.y) as f32)))
                .children(children);
            let content = div()
                .relative()
                .w_full()
                .h(m.px(world + 2.0 * inset.y as f32))
                .child(port);
            let container = div()
                .id(self.view.ids().area(zone.id()))
                .absolute()
                .left(m.px(cx0 as f32))
                .top(m.px(cy0 as f32))
                .w(m.px(cw as f32))
                .h(m.px(ch as f32))
                .rounded(m.px(12.0))
                .border(m.border(1.0))
                .border_color(t.border)
                .bg(t.workspace);
            layers.push(if zone == Zone::Stack {
                container
                    .overflow_y_scroll()
                    .track_scroll(&self.stack_scroll)
                    .child(content)
                    .into_any_element()
            } else {
                container
                    .overflow_hidden()
                    .child(content)
                    .into_any_element()
            });
        }
        let (status, refused) = self.status.clone();
        layers.push(
            div()
                .absolute()
                .left(m.px(400.0))
                .top(m.px(548.0))
                .w(m.px(756.0))
                .flex()
                .flex_col()
                .gap(m.px(6.0))
                .text_size(m.px(12.0))
                .child(
                    div()
                        .text_color(t.text_muted)
                        .child("Arraste pelo título; redimensione pelas bordas e cantos; Tab até a alça e use as setas (Shift: passos maiores; Ctrl: redimensiona; Esc cancela). Ctrl+Z desfaz, Ctrl+Y refaz."),
                )
                .child(
                    div()
                        .id("board-status")
                        .font_weight(geppui::css_weight(600.0))
                        .text_color(if refused { t.destructive } else { t.text })
                        .child(status),
                )
                .into_any_element(),
        );
        let label = self
            .view
            .drag
            .as_ref()
            .filter(|g| !g.resizing())
            .map(|g| format!("Movendo {}", self.model.widget(&g.id).data.label()));
        let viewport = window.viewport_size();
        let viewport = (m.css(viewport.width), m.css(viewport.height));
        let overlays =
            self.view
                .overlays(&scene, viewport, label.as_deref(), &mut cards, window, cx);
        layers.extend(overlays.under);
        layers.extend(overlays.over);

        div()
            .id("root")
            .relative()
            .size_full()
            .bg(t.region)
            .text_color(t.text)
            .font_family(geppui::fonts(cx).ui.name.clone())
            .text_size(m.px(13.0))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                let ctrl = k.modifiers.control || k.modifiers.platform;
                match (k.key.as_str(), ctrl, k.modifiers.shift) {
                    ("tab", false, shift) => {
                        if shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                    }
                    ("z", true, false) => this.history(false, cx),
                    ("y", true, _) | ("z", true, true) => this.history(true, cx),
                    ("escape", _, _) => {
                        let (now, reduced) =
                            (geppui::now(cx), geppui::appearance(cx).reduced_motion);
                        let areas = this.areas.clone();
                        let scene = Scene {
                            areas: &areas,
                            m: this.m,
                            now,
                            reduced,
                        };
                        let events = this.view.cancel(&scene, &mut this.model);
                        this.report(events);
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.view.drag.is_none() {
                    return;
                }
                let (now, reduced) = (geppui::now(cx), geppui::appearance(cx).reduced_motion);
                let pos = (this.m.css(e.position.x), this.m.css(e.position.y));
                let pressed = e.pressed_button == Some(MouseButton::Left);
                let areas = this.areas.clone();
                let scene = Scene {
                    areas: &areas,
                    m: this.m,
                    now,
                    reduced,
                };
                let events = this
                    .view
                    .pointer_move(pos, pressed, &scene, &mut this.model);
                this.report(events);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| this.board_release(e, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, e: &MouseUpEvent, _, cx| this.board_release(e, cx)),
            )
            .children(layers)
            .when(self.open, |el| {
                el.child(
                    popover("demo-menu", &self.anchor)
                        .width(248.0)
                        .padding(9.0, 11.0)
                        .on_dismiss(move |_, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.open = false;
                                cx.notify();
                            });
                        })
                        .child(
                            menu_item("about", "Abrir diálogo")
                                .icon("information-circle")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open = false;
                                    this.dialog = true;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(self.dialog, |el| {
                el.child(dialog("demo-dialog", "Diálogo").on_dismiss(move |_, cx| {
                    let _ = view2.update(cx, |this, cx| {
                        this.dialog = false;
                        cx.notify();
                    });
                }))
            })
    }
}

impl Demo {
    fn board_release(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.view.drag.is_none() {
            return;
        }
        let (now, reduced) = (geppui::now(cx), geppui::appearance(cx).reduced_motion);
        let pos = (self.m.css(e.position.x), self.m.css(e.position.y));
        let areas = self.areas.clone();
        let scene = Scene {
            areas: &areas,
            m: self.m,
            now,
            reduced,
        };
        let events = self.view.release(pos, &scene, &mut self.model);
        self.report(events);
        cx.notify();
    }
}

/// A widget's card at `r`: its title row (under the move heading), a detail and its size.
fn card(
    m: Metrics,
    t: &geppui::Theme,
    w: &Widget<Kind>,
    r: Rect,
    selected: bool,
    blocked: bool,
) -> AnyElement {
    let detail = match w.data {
        Kind::Note => "Anotações rápidas",
        Kind::Clock => "10:42",
        Kind::Chart => "▁▃▅▇▅▆▂",
        Kind::Tasks => "☐ Revisar  ☑ Publicar",
    };
    div()
        .size_full()
        .rounded(m.px(10.0))
        .border(m.border(1.0))
        .border_color(if blocked {
            t.destructive
        } else if selected {
            t.accent
        } else {
            t.border
        })
        .bg(t.elevated)
        .overflow_hidden()
        .child(
            div()
                .h(m.px(34.0))
                .pl(m.px(40.0))
                .flex()
                .items_center()
                .font_weight(geppui::css_weight(600.0))
                .child(w.data.label()),
        )
        .child(div().px(m.px(12.0)).text_size(m.px(13.0)).child(detail))
        .child(
            div()
                .px(m.px(12.0))
                .pt(m.px(6.0))
                .text_size(m.px(11.0))
                .text_color(t.text_muted)
                .child(format!(
                    "{:.0} × {:.0} · mín {:.0}×{:.0} · máx {:.0}×{:.0}",
                    r.w, r.h, w.min.width, w.min.height, w.max.width, w.max.height
                )),
        )
        .into_any_element()
}

/// The name of a resize side.
fn side(d: Direction) -> &'static str {
    match d {
        Direction::N => "borda superior",
        Direction::E => "borda direita",
        Direction::S => "borda inferior",
        Direction::W => "borda esquerda",
        Direction::Ne => "canto superior direito",
        Direction::Nw => "canto superior esquerdo",
        Direction::Se => "canto inferior direito",
        Direction::Sw => "canto inferior esquerdo",
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(GeppuiAssets)
        .run(|cx: &mut App| {
            geppui::init(cx, setup::appearance());
            setup::labels().install(cx);
            if let Err(error) = setup::keymap().install(cx) {
                eprintln!("the keymap was not installed: {error}");
            }
            let bounds = WindowRect {
                origin: point(px(40.0), px(40.0)),
                size: size(px(1180.0), px(640.0)),
            };
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("GeppUI consumer".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let m = geppui::metrics(window, cx);
                    cx.new(|cx| {
                        let focus = cx.focus_handle();
                        window.focus(&focus, cx);
                        Demo {
                            open: false,
                            dialog: false,
                            anchor: AnchorHandle::default(),
                            slide: Transition::new(0.0),
                            view_mode: 0,
                            scroll: ScrollHandle::new(),
                            focus,
                            model: Model::new(),
                            view: BoardView::new("board", Zone::ALL),
                            name: cx.new(|cx| {
                                TextField::new("name", cx)
                                    .placeholder("Nome (Ctrl+Shift+A seleciona tudo)")
                                    .label("Nome")
                            }),
                            stack_scroll: ScrollHandle::new(),
                            areas: Vec::new(),
                            m,
                            status: (
                                "Arraste um widget entre as áreas; a pilha recusa gráficos."
                                    .to_owned(),
                                false,
                            ),
                        }
                    })
                },
            )
            .expect("open the demo window");
            lists::open(cx);
            cx.activate(true);
        });
}
