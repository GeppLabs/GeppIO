//! The surfaces of a window: what shows something to work with (the Explorer, the terminal, the
//! changes of Git), registered once each, with where it can be shown and what draws it there.
//!
//! A host is a part of the window that has a place for surfaces: a frame of the Workbench, the
//! layer of a maximized one. It asks the registry of the window ([`Surfaces`]) which surface goes
//! there, by its id or by the widget type of the layout, and draws it with the entry's
//! [`Factory`]: it never looks at whose the surface is, nor at what drew it. The factory gets
//! `W`, whatever holds the window's state, and one [`Showing`]; it knows no host.
use std::mem::discriminant;
use std::rc::Rc;

use geppio_core::layout::Region;
use geppio_i18n::TextArg;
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
}

/// What the Workbench asks of a surface that it shows as a widget.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// The type that the layout stores (`host:terminal`).
    pub type_id: SharedString,
    /// It scrolls by itself, so its frame has no scroll area.
    pub scrolls: bool,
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
}

impl Presentation {
    /// Whether this copy is the one that takes the input when nothing locks it.
    pub fn live(self) -> bool {
        match self {
            Self::Widget { live, .. } => live,
            Self::Picture { .. } => false,
            Self::Maximized => true,
        }
    }

    /// Whether the input is off while the layout is edited.
    pub fn locked(self) -> bool {
        match self {
            Self::Widget { locked, .. } => locked,
            Self::Picture { .. } => true,
            Self::Maximized => false,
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
        }
    }

    /// The same surface, which can be shown there too.
    pub fn with(mut self, offer: Offer) -> Self {
        self.declaration.offers.push(offer);
        self
    }

    /// Its title in the current language.
    pub fn title(&self) -> SharedString {
        crate::text::current().arg(&self.declaration.title)
    }

    /// What it is as a widget, when it can be one.
    pub fn widget(&self) -> Option<&Widget> {
        self.declaration
            .offers
            .iter()
            .find_map(|offer| match offer {
                Offer::Widget(widget) => Some(widget),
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
            )
        })
    }
}

/// Why a surface was refused. Nothing takes the place of what the registry has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another one has its id or its widget type.
    Taken {
        id: SurfaceId,
        /// Whose the one that stays is.
        by: Contributor,
    },
    /// It offers one kind of place twice.
    Twice { id: SurfaceId },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Taken { id, .. } => {
                let id = id.as_str();
                write!(f, "the surface `{id}` or its widget type is registered")
            }
            Self::Twice { id } => {
                let id = id.as_str();
                write!(f, "the surface `{id}` offers a kind of place twice")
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
        let own_type = surface.widget().map(|widget| &widget.type_id);
        let same = self.entries.iter().find(|entry| {
            let taken = entry.widget().map(|widget| &widget.type_id);
            entry.id == surface.id || (own_type.is_some() && taken == own_type)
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

    /// What draws the surface `id` shown so; `None` when no entry has the id or the entry does
    /// not offer the place. It is a handle of its own, so that the state which holds this
    /// registry can be given to it.
    pub fn factory(&self, id: &SurfaceId, at: Presentation) -> Option<Factory<W>> {
        let surface = self.get(id).filter(|surface| surface.offers(at))?;
        Some(surface.factory.clone())
    }
}
