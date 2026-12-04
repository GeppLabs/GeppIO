//! A host that knows nothing about GeppIO: theme switch, buttons, a popover, a dialog,
//! a scroll area, an interruptible transition, a segmented control with a sliding indicator,
//! and a widget board with a free area and a
//! vertical stack (drag, resize, transfer with refusals, undo/redo and keyboard move),
//! through GeppUI's public API only.
#![forbid(unsafe_code)]

use std::rc::Rc;

use geppui::board::{
    Area, Arrangement, Board, Bounds, Direction, Document, Gesture, Inset, Pickup, Placement,
    Pointer, Refusal, ScrollAxis, Size, Status, Transaction, Widget,
};
use geppui::board_view::{
    AreaView, BoardEvent, BoardModel, BoardView, Chrome, Grip, KeyboardChrome, Press, Preview,
    Scene, WidgetFrame, geometry,
};
use geppui::{
    AnchorHandle, Appearance, GeppuiAssets, Metrics, Rect, Segment, ThemeName, Transition,
    anchor_probe, button, dialog, icon_button, menu_item,
    motion::{self, duration},
    popover, scroll_area, segmented, spaced_text,
};
use gpui::{
    AnyElement, App, AppContext, Bounds as WindowRect, Context, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, point, prelude::FluentBuilder, px,
    size,
};

// ---- the board: two areas of the consumer's own --------------------------------------------

/// The demo's areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    Free,
    Stack,
}

impl Zone {
    const ALL: [Zone; 2] = [Zone::Free, Zone::Stack];
    fn id(self) -> &'static str {
        match self {
            Zone::Free => "free",
            Zone::Stack => "stack",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Zone::Free => "Área livre",
            Zone::Stack => "Pilha",
        }
    }
    /// The area's container in window CSS px.
    fn container(self) -> (f64, f64, f64, f64) {
        match self {
            Zone::Free => (400.0, 92.0, 500.0, 440.0),
            Zone::Stack => (920.0, 92.0, 236.0, 440.0),
        }
    }
}

/// The widget types; the stack refuses charts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Note,
    Clock,
    Chart,
    Tasks,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Note => "Notas",
            Kind::Clock => "Relógio",
            Kind::Chart => "Gráfico",
            Kind::Tasks => "Tarefas",
        }
    }
}

fn board() -> Board<Kind> {
    Board::new()
        .with(
            Area::new(Zone::Free.id(), Arrangement::Free)
                .with_gap(12.0)
                .with_inset(Inset::new(14.0, 12.0))
                .with_budget(4)
                .with_scroll(ScrollAxis::None),
        )
        .with(
            Area::new(Zone::Stack.id(), Arrangement::VerticalStack)
                .with_gap(8.0)
                .with_inset(Inset::new(10.0, 10.0))
                .with_budget(3)
                .accepting(|w: &Widget<Kind>| {
                    if w.data == Kind::Chart {
                        Err("A pilha não aceita gráficos.".to_owned())
                    } else {
                        Ok(())
                    }
                }),
        )
}

fn widgets() -> Vec<Widget<Kind>> {
    let w = |id: &str, kind, min: (f64, f64), max: (f64, f64)| {
        Widget::with_data(id, Size::new(min.0, min.1), Size::new(max.0, max.1), kind)
    };
    vec![
        w("notes", Kind::Note, (140.0, 90.0), (420.0, 320.0)),
        w("clock", Kind::Clock, (120.0, 70.0), (240.0, 140.0)),
        w("chart", Kind::Chart, (180.0, 120.0), (460.0, 360.0)),
        w("tasks", Kind::Tasks, (150.0, 100.0), (360.0, 300.0)),
    ]
}

/// The edited document: each widget's area and placement.
#[derive(Clone, Debug, PartialEq)]
struct Doc(Vec<(Zone, Placement)>);

impl Document for Doc {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

fn start() -> Doc {
    let at = |id: &str, x, y, w, h| Placement::new(id, Bounds::new(x, y, w, h));
    Doc(vec![
        (Zone::Free, at("notes", 0.0, 0.0, 220.0, 140.0)),
        (Zone::Free, at("chart", 232.0, 0.0, 240.0, 170.0)),
        (Zone::Free, at("clock", 0.0, 152.0, 160.0, 90.0)),
        (Zone::Stack, at("tasks", 0.0, 0.0, 216.0, 150.0)),
    ])
}

/// The model seam over a `Transaction` of [`Doc`]: one pointer gesture is one intention.
struct Model {
    board: Board<Kind>,
    widgets: Vec<Widget<Kind>>,
    tx: Transaction<Doc>,
    held: Option<(Zone, Pickup)>,
}

impl Model {
    fn new() -> Self {
        let mut tx = Transaction::new(start());
        tx.begin();
        Self {
            board: board(),
            widgets: widgets(),
            tx,
            held: None,
        }
    }
    fn area(&self, zone: Zone) -> &Area<Kind> {
        self.board
            .area(zone.id())
            .expect("the demo configures both areas")
    }
    fn widget(&self, id: &str) -> &Widget<Kind> {
        self.widgets
            .iter()
            .find(|w| w.id == id)
            .expect("a demo widget")
    }
    /// The inner size of an area's port.
    fn size(&self, zone: Zone) -> Size {
        let p = geometry::port(
            zone.container().0,
            zone.container().1,
            zone.container().2,
            zone.container().3,
            self.area(zone).inset,
        );
        Size::new(p.w as f64, p.h as f64)
    }
    fn surface(&self, zone: Zone) -> geppui::board::Surface {
        let s = self.size(zone);
        self.area(zone).surface(s.width, s.height, false)
    }
    fn scene(&self, zone: Zone) -> Vec<Placement> {
        self.tx
            .draft()
            .0
            .iter()
            .filter(|(z, _)| *z == zone)
            .map(|(_, p)| p.clone())
            .collect()
    }
    /// The resize zones of a widget where it is now (a stack widget resizes its height only).
    fn zones(&self, id: &str, zone: Zone) -> Vec<Direction> {
        let area = self.area(zone);
        let fitted = self
            .widget(id)
            .fitted(area.arrangement, self.surface(zone).size());
        geometry::resize_zones(&fitted.constraint(true))
    }
}

impl BoardModel<Zone> for Model {
    fn frames(&self) -> Vec<WidgetFrame<Zone>> {
        self.tx
            .draft()
            .0
            .iter()
            .map(|(zone, p)| WidgetFrame {
                id: p.id.clone(),
                area: *zone,
                rect: Rect::new(p.x as f32, p.y as f32, p.width as f32, p.height as f32),
            })
            .collect()
    }
    fn pick_up(&mut self, id: &str, area: Zone, gesture: Gesture) -> Result<Vec<Zone>, Refusal> {
        let pickup = Pickup::new(self.scene(area), id, gesture).ok_or(Refusal::Invalid)?;
        self.tx.pick_up().map_err(|_| Refusal::Invalid)?;
        self.held = Some((area, pickup));
        // Both areas are drop zones: a refusal says why when the widget is dropped.
        Ok(Zone::ALL.to_vec())
    }
    fn preview(&mut self, _: &str, area: Zone, _: Gesture, pointer: Pointer) -> Option<Preview> {
        let surface = self.surface(area);
        let a = self.area(area).clone();
        let cs = a.constraints(&self.widgets, &surface);
        let (_, pickup) = self.held.as_mut()?;
        let solved = pickup.frame(pointer, &surface, &cs, a.features)?;
        let blocked = solved.result.status != Status::Valid;
        if !blocked {
            let mut next = self.tx.draft().clone();
            for (zone, p) in &mut next.0 {
                if *zone == area
                    && let Some(q) = solved.result.placements.iter().find(|q| q.id == p.id)
                {
                    *p = q.clone();
                }
            }
            let _ = self.tx.preview(next);
        }
        Some(Preview {
            blocked,
            guides: solved.guides,
        })
    }
    fn commit(&mut self) -> Result<(), Refusal> {
        self.held = None;
        self.tx.commit_gesture().map_err(|_| Refusal::Invalid)
    }
    fn transfer(&mut self, to: Zone, at: (f64, f64)) -> Result<(), Refusal> {
        let (from, pickup) = self.held.take().ok_or(Refusal::Invalid)?;
        // The transfer starts from the scene at pickup: the gesture's preview is undone.
        let _ = self.tx.cancel_gesture();
        let arriving = pickup.original().clone();
        let widget = self.widget(&arriving.id).clone();
        let placed = self.board.transfer(
            to.id(),
            &self.scene(to),
            &arriving,
            &widget,
            &self.widgets,
            self.size(to),
            false,
            Some(at),
        )?;
        let mut next: Vec<(Zone, Placement)> = self
            .tx
            .draft()
            .0
            .iter()
            .filter(|(z, p)| *z != to && !(*z == from && p.id == arriving.id))
            .cloned()
            .collect();
        next.extend(placed.into_iter().map(|p| (to, p)));
        self.tx.act(Doc(next)).map_err(|_| Refusal::Invalid)
    }
    fn cancel(&mut self) {
        self.held = None;
        let _ = self.tx.cancel_gesture();
    }
}

fn refusal_text(r: &Refusal, zone: Option<Zone>) -> String {
    match r {
        Refusal::Rejected(reason) => reason.clone(),
        Refusal::Full => format!(
            "{} já tem o máximo de widgets.",
            zone.map_or("A área", Zone::label)
        ),
        Refusal::TooSmall => "A área é menor que o mínimo deste widget.".to_owned(),
        Refusal::Blocked(_) => "Sem espaço para este widget.".to_owned(),
        Refusal::Invalid | Refusal::UnknownArea => "Gesto recusado.".to_owned(),
    }
}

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

    fn board_key(&mut self, press: &Press, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let (now, reduced) = (geppui::now(cx), geppui::appearance(cx).reduced_motion);
        let k = &e.keystroke;
        let areas = self.areas.clone();
        let scene = Scene {
            areas: &areas,
            m: self.m,
            now,
            reduced,
        };
        if let Some(events) =
            self.view
                .key(press, &k.key, k.modifiers.shift, &scene, &mut self.model)
        {
            self.report(events);
            cx.stop_propagation();
            cx.notify();
        }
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
                            let next = geppui::theme(cx).name.toggled();
                            cx.global_mut::<Appearance>().set_theme(next);
                            cx.refresh_windows();
                        },
                    )))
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
            );
        let mut layers: Vec<AnyElement> =
            vec![controls.into_any_element(), toolbar.into_any_element()];
        let frames = self.model.frames();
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
            let mut children = Vec::new();
            for f in frames.iter().filter(|f| f.area == zone) {
                let id = f.id.clone();
                let title = self.model.widget(&id).data.label();
                let (v1, v2) = (view.clone(), view.clone());
                let chrome = Chrome {
                    id: id.clone(),
                    heading: 34.0,
                    zones: self.model.zones(&id, zone),
                    grip: Some(Grip {
                        group: SharedString::from(format!("frame-{id}")),
                        icon: "arrows-pointing-out".into(),
                    }),
                    zone_title: Rc::new(|d: Direction| {
                        SharedString::from(format!("Redimensionar pela {}", side(d)))
                    }),
                    on_press: Rc::new(move |press, e, _, cx| {
                        let _ = v1.update(cx, |this, cx| this.board_press(press, e, cx));
                    }),
                    keyboard: Some(KeyboardChrome {
                        on_key: Rc::new(move |press, e, _, cx| {
                            let _ = v2.update(cx, |this, cx| this.board_key(press, e, cx));
                        }),
                        grip_label: SharedString::from(format!("Mover {title}")),
                        zone_label: Rc::new(move |d: Direction| {
                            SharedString::from(format!("Redimensionar {title}: {}", side(d)))
                        }),
                    }),
                };
                let selected = self.view.selected.as_deref() == Some(id.as_str());
                let blocked = self.view.blocked.as_deref() == Some(id.as_str());
                let widget = self.model.widget(&id);
                let frame = self.view.frame(
                    f,
                    &scene,
                    |r| card(m, &t, widget, r, selected, blocked),
                    Some(chrome),
                    window,
                    cx,
                );
                children.push(frame);
            }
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
                .id(SharedString::from(format!("area-{}", zone.id())))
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
                        .child("Arraste pelo título; redimensione pelas bordas e cantos; Tab até a alça ou uma borda e use as setas (Shift: 10 px). Ctrl+Z desfaz, Ctrl+Y refaz."),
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
        let model = &self.model;
        let overlays = self
            .view
            .overlays(&scene, viewport, &t, label.as_deref(), |id, r| {
                card(m, &t, model.widget(id), r, false, false)
            });
        layers.extend(overlays);

        div()
            .id("root")
            .relative()
            .size_full()
            .bg(t.region)
            .text_color(t.text)
            .font_family(geppui::UI_FONT)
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
            geppui::init(cx, Appearance::new(ThemeName::Light));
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
                            view: BoardView::new(Zone::ALL),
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
            cx.activate(true);
        });
}
