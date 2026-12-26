//! The surfaces of a window: what shows something to work with (the Explorer, the terminal, the
//! changes of Git), registered once each, with where it can be shown and what draws it there.
//!
//! A host is a part of the window that has a place for surfaces: a frame of the Workbench, the
//! layer of a maximized one, a region of GeppIO Code, a floating window. It asks the registry of
//! the window ([`Surfaces`]) which surface goes there, by its id, by the widget type of the layout
//! or by what it offers, and draws it with the entry's [`Factory`]: it never looks at whose the
//! surface is, nor at what drew it. The factory gets `W`, whatever holds the window's state, and
//! one [`Showing`]; it knows no host.
use std::mem::discriminant;
use std::rc::Rc;

use geppio_core::layout::Region;
use geppio_i18n::TextArg;
use geppui::automation::well_formed;
use geppui::{Metrics, Theme};
use gpui::{AnyElement, Context, SharedString, Window};

#[cfg(test)]
mod tests;

/// What a surface is called, whoever shows it and wherever it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceId(SharedString);

impl SurfaceId {
    pub const fn new_static(id: &'static str) -> Self {
        Self(SharedString::new_static(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The folder of the project.
pub const FILE_EXPLORER: SurfaceId = SurfaceId::new_static("file-explorer");
/// The open documents.
pub const FILE_EDITOR: SurfaceId = SurfaceId::new_static("file-editor");
/// The terminal.
pub const TERMINAL: SurfaceId = SurfaceId::new_static("terminal");
/// "Alterações Git".
pub const GIT_CHANGES: SurfaceId = SurfaceId::new_static("git-changes");
/// "Busca no projeto".
pub const PROJECT_SEARCH: SurfaceId = SurfaceId::new_static("project-search");
/// "Relatórios do projeto".
pub const PROJECT_REPORTS: SurfaceId = SurfaceId::new_static("project-reports");

/// Who registered a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contributor {
    /// GeppIO itself.
    BuiltIn,
}

/// A kind of place that a surface can be in, with what the host of that place asks of it. An
/// entry has each kind once at most.
#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    /// A frame of the Workbench.
    Widget(Widget),
    /// A picture of its own while the widget is dragged or flies to its place. Without it the
    /// picture is an empty frame.
    Picture,
    /// Over all of Main.
    Maximized,
    /// The Sidebar of GeppIO Code, chosen in its rail.
    Activity(Activity),
    /// All of Main in GeppIO Code.
    Main,
    /// All of the Bottom in GeppIO Code.
    Bottom,
    /// A floating window, over the Workbench and over GeppIO Code.
    Floating(Floating),
}

/// What the Workbench asks of a surface that it shows as a widget.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// The type that the layout stores (`host:terminal`).
    pub type_id: SharedString,
    /// It scrolls by itself, so its frame has no scroll area.
    pub scrolls: bool,
}

/// What GeppIO Code asks of a surface that is an activity of its rail.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    /// The activity's name in the state of GeppIO Code and in the id of its button, so words of
    /// such an id ([`well_formed`]).
    pub key: SharedString,
    /// Read in the current language only ([`Activity::label`]).
    label: TextArg,
    pub icon: SharedString,
}

impl Activity {
    pub fn new(
        key: impl Into<SharedString>,
        label: impl Into<TextArg>,
        icon: impl Into<SharedString>,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            icon: icon.into(),
        }
    }

    /// What its button is called and what heads its panel, in the current language.
    pub fn label(&self) -> SharedString {
        crate::text::current().arg(&self.label)
    }
}

/// What a floating window asks of the surface that it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Floating {
    /// What the ids of the window's elements start with, so words of such an id
    /// ([`well_formed`]).
    pub key: SharedString,
    /// The width and the height in CSS pixels, when there is room for them.
    pub size: (f32, f32),
    /// How many steps from the first place of a window it opens, so that two do not cover
    /// each other.
    pub step: f32,
}

/// How a surface is shown in one place of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    Widget {
        region: Region,
        /// It takes the input and the focus. The second copy of a surface in one frame does not.
        live: bool,
        /// The layout is being edited: it is drawn as ever, and takes no input.
        locked: bool,
    },
    Picture {
        /// It has the low heading of the Bottom.
        compact: bool,
    },
    Maximized,
    Activity,
    Main,
    Bottom,
    Floating,
}

impl Presentation {
    /// Whether this copy is the one that takes the input when nothing locks it.
    pub fn live(self) -> bool {
        match self {
            Self::Widget { live, .. } => live,
            Self::Picture { .. } => false,
            _ => true,
        }
    }

    /// Whether the input is off while the layout is edited.
    pub fn locked(self) -> bool {
        match self {
            Self::Widget { locked, .. } => locked,
            Self::Picture { .. } => true,
            _ => false,
        }
    }
}

/// One showing of a surface: how, and the room and the look that it has there.
#[derive(Clone, Copy)]
pub struct Showing {
    pub at: Presentation,
    /// The room of the content in CSS pixels, without the host's border and heading.
    pub width: f32,
    pub height: f32,
    pub m: Metrics,
    pub t: Theme,
}

/// Draws a surface from the window's state `W`.
pub type Factory<W> = Rc<dyn Fn(&mut W, &Showing, &mut Window, &mut Context<W>) -> AnyElement>;

/// What a contributor says of a surface.
#[derive(Clone, Debug)]
pub struct Declaration {
    /// Read in the current language only ([`Surface::title`]).
    title: TextArg,
    /// Where it can be shown.
    pub offers: Vec<Offer>,
}

/// One entry of the registry.
pub struct Surface<W> {
    pub id: SurfaceId,
    pub contributor: Contributor,
    pub declaration: Declaration,
    pub factory: Factory<W>,
    /// Whether a dialog of its own is open: the window that shows it then leaves Escape and the
    /// focus to the dialog.
    pub dialog: Rc<dyn Fn(&W) -> bool>,
}

impl<W> Surface<W> {
    /// A surface that has no place yet ([`Surface::with`]).
    pub fn new(
        id: SurfaceId,
        contributor: Contributor,
        title: impl Into<TextArg>,
        factory: impl Fn(&mut W, &Showing, &mut Window, &mut Context<W>) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id,
            contributor,
            declaration: Declaration {
                title: title.into(),
                offers: Vec::new(),
            },
            factory: Rc::new(factory),
            dialog: Rc::new(|_| false),
        }
    }

    /// The same surface, which can be shown there too.
    pub fn with(mut self, offer: Offer) -> Self {
        self.declaration.offers.push(offer);
        self
    }

    /// The same surface, with a dialog of its own ([`Surface::dialog`]).
    pub fn with_dialog(mut self, open: impl Fn(&W) -> bool + 'static) -> Self {
        self.dialog = Rc::new(open);
        self
    }

    /// Its title in the current language.
    pub fn title(&self) -> SharedString {
        crate::text::current().arg(&self.declaration.title)
    }

    /// What it is as a widget, when it can be one.
    pub fn widget(&self) -> Option<&Widget> {
        let mut offers = self.declaration.offers.iter();
        offers.find_map(|offer| match offer {
            Offer::Widget(widget) => Some(widget),
            _ => None,
        })
    }

    /// What it is in the rail of GeppIO Code, when it can be there.
    pub fn activity(&self) -> Option<&Activity> {
        let mut offers = self.declaration.offers.iter();
        offers.find_map(|offer| match offer {
            Offer::Activity(activity) => Some(activity),
            _ => None,
        })
    }

    /// What it is as a floating window, when it can be one.
    pub fn floating(&self) -> Option<&Floating> {
        let mut offers = self.declaration.offers.iter();
        offers.find_map(|offer| match offer {
            Offer::Floating(floating) => Some(floating),
            _ => None,
        })
    }

    /// Whether it can be shown so.
    pub fn offers(&self, at: Presentation) -> bool {
        self.declaration.offers.iter().any(|offer| {
            matches!(
                (offer, at),
                (Offer::Widget(_), Presentation::Widget { .. })
                    | (Offer::Picture, Presentation::Picture { .. })
                    | (Offer::Maximized, Presentation::Maximized)
                    | (Offer::Activity(_), Presentation::Activity)
                    | (Offer::Main, Presentation::Main)
                    | (Offer::Bottom, Presentation::Bottom)
                    | (Offer::Floating(_), Presentation::Floating)
            )
        })
    }
}

/// Whether both say something, and the same.
fn agree<T: PartialEq>(one: Option<T>, other: Option<T>) -> bool {
    one.is_some() && one == other
}

/// Why a surface was refused. Nothing takes the place of what the registry has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another one has its id, its widget type or a key of it.
    Taken {
        id: SurfaceId,
        /// Whose the one that stays is.
        by: Contributor,
    },
    /// It offers one kind of place twice.
    Twice { id: SurfaceId },
    /// The key of its activity or of its window is no part of an element's id.
    Key { id: SurfaceId },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Taken { id, .. } => {
                let id = id.as_str();
                write!(
                    f,
                    "the surface `{id}`, its widget type or a key of it is registered"
                )
            }
            Self::Twice { id } => {
                let id = id.as_str();
                write!(f, "the surface `{id}` offers a kind of place twice")
            }
            Self::Key { id } => {
                let id = id.as_str();
                write!(
                    f,
                    "a key of the surface `{id}` is no part of an element's id"
                )
            }
        }
    }
}

impl std::error::Error for Refused {}

/// The surfaces of a window, in the order that they were registered.
pub struct Surfaces<W> {
    entries: Vec<Surface<W>>,
}

impl<W> Default for Surfaces<W> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<W> Surfaces<W> {
    pub fn register(&mut self, surface: Surface<W>) -> Result<(), Refused> {
        let offers = &surface.declaration.offers;
        let twice = offers.iter().enumerate().any(|(at, offer)| {
            let kind = discriminant(offer);
            offers
                .iter()
                .take(at)
                .any(|other| discriminant(other) == kind)
        });
        if twice {
            return Err(Refused::Twice { id: surface.id });
        }
        let keys = [
            surface.activity().map(|own| &own.key),
            surface.floating().map(|own| &own.key),
        ];
        if !keys.into_iter().flatten().all(|key| well_formed(key)) {
            return Err(Refused::Key { id: surface.id });
        }
        let same = self.entries.iter().find(|entry| {
            let types = |s: &Surface<W>| s.widget().map(|own| own.type_id.clone());
            let activities = |s: &Surface<W>| s.activity().map(|own| own.key.clone());
            let windows = |s: &Surface<W>| s.floating().map(|own| own.key.clone());
            entry.id == surface.id
                || agree(types(entry), types(&surface))
                || agree(activities(entry), activities(&surface))
                || agree(windows(entry), windows(&surface))
        });
        if let Some(same) = same {
            return Err(Refused::Taken {
                by: same.contributor,
                id: surface.id,
            });
        }
        self.entries.push(surface);
        Ok(())
    }

    pub fn get(&self, id: &SurfaceId) -> Option<&Surface<W>> {
        self.entries.iter().find(|entry| entry.id == *id)
    }

    /// The surface that shows the widget type `type_id` of the layout.
    pub fn of_type(&self, type_id: &str) -> Option<&Surface<W>> {
        self.entries.iter().find(|entry| {
            let widget = entry.widget();
            widget.is_some_and(|widget| widget.type_id == type_id)
        })
    }

    /// The surface of the activity `key` of GeppIO Code's rail.
    pub fn of_activity(&self, key: &str) -> Option<&Surface<W>> {
        self.iter()
            .find(|entry| entry.activity().is_some_and(|own| own.key == key))
    }

    /// The surface of a place that has one and names none: the first that can be shown so.
    pub fn first(&self, at: Presentation) -> Option<&Surface<W>> {
        self.iter().find(|entry| entry.offers(at))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Surface<W>> {
        self.entries.iter()
    }

    /// What draws the surface `id` shown so; `None` when no entry has the id or the entry does
    /// not offer the place. It is a handle of its own, so that the state which holds this
    /// registry can be given to it.
    pub fn factory(&self, id: &SurfaceId, at: Presentation) -> Option<Factory<W>> {
        let surface = self.get(id).filter(|surface| surface.offers(at))?;
        Some(surface.factory.clone())
    }
}
