//! The demo's board: two areas of the consumer's own (a free area and a vertical stack),
//! its widget types and the model seam over a `Transaction` of its document.
use geppui::Rect;
use geppui_board_view::board::{
    Area, Arrangement, Board, Bounds, Direction, Document, Gesture, Inset, Pickup, Placement,
    Pointer, Refusal, ScrollAxis, Size, Status, Transaction, Widget,
};
use geppui_board_view::{BoardModel, Preview, WidgetFrame, geometry};

/// The demo's areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Zone {
    Free,
    Stack,
}

impl Zone {
    pub(crate) const ALL: [Zone; 2] = [Zone::Free, Zone::Stack];
    pub(crate) fn id(self) -> &'static str {
        match self {
            Zone::Free => "free",
            Zone::Stack => "stack",
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Zone::Free => "Área livre",
            Zone::Stack => "Pilha",
        }
    }
    /// The area's container in window CSS px.
    pub(crate) fn container(self) -> (f64, f64, f64, f64) {
        match self {
            Zone::Free => (400.0, 92.0, 500.0, 440.0),
            Zone::Stack => (920.0, 92.0, 236.0, 440.0),
        }
    }
}

/// The widget types; the stack refuses charts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Note,
    Clock,
    Chart,
    Tasks,
}

impl Kind {
    pub(crate) fn label(self) -> &'static str {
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
pub(crate) struct Doc(Vec<(Zone, Placement)>);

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
pub(crate) struct Model {
    board: Board<Kind>,
    widgets: Vec<Widget<Kind>>,
    pub(crate) tx: Transaction<Doc>,
    held: Option<(Zone, Pickup)>,
}

impl Model {
    pub(crate) fn new() -> Self {
        let mut tx = Transaction::new(start());
        tx.begin();
        Self {
            board: board(),
            widgets: widgets(),
            tx,
            held: None,
        }
    }
    pub(crate) fn area(&self, zone: Zone) -> &Area<Kind> {
        self.board
            .area(zone.id())
            .expect("the demo configures both areas")
    }
    pub(crate) fn widget(&self, id: &str) -> &Widget<Kind> {
        self.widgets
            .iter()
            .find(|w| w.id == id)
            .expect("a demo widget")
    }
    /// The inner size of an area's port.
    pub(crate) fn size(&self, zone: Zone) -> Size {
        let p = geometry::port(
            zone.container().0,
            zone.container().1,
            zone.container().2,
            zone.container().3,
            self.area(zone).inset,
        );
        Size::new(p.w as f64, p.h as f64)
    }
    pub(crate) fn surface(&self, zone: Zone) -> geppui_board_view::board::Surface {
        let s = self.size(zone);
        self.area(zone).surface(s.width, s.height, false)
    }
    pub(crate) fn scene(&self, zone: Zone) -> Vec<Placement> {
        self.tx
            .draft()
            .0
            .iter()
            .filter(|(z, _)| *z == zone)
            .map(|(_, p)| p.clone())
            .collect()
    }
    /// The resize zones of a widget where it is now (a stack widget resizes its height only).
    pub(crate) fn zones(&self, id: &str, zone: Zone) -> Vec<Direction> {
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

pub(crate) fn refusal_text(r: &Refusal, zone: Option<Zone>) -> String {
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
