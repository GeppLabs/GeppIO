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

use geppio_core::layout::{Region, Size};
use geppio_core::workbench::registry::{
    LEAST_SIZE, PLUGIN_TYPE, Registry, WidgetType, plugin_may_declare,
};
use geppio_i18n::{Msg, Text, TextArg};
use geppio_plugin_api::SurfaceName;
use geppui::automation::well_formed;
use geppui::{Metrics, Theme};
use gpui::{AnyElement, Context, SharedString, Window};

use crate::contributor::{Contributor, Owner};

#[cfg(test)]
mod tests;

/// What a surface is called, whoever shows it and wherever it is: whose it is, and the name that
/// its contributor gives it. The two stay side by side: one text of both could be taken for a
/// surface of somebody else.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceId {
    contributor: Contributor,
    name: SharedString,
}

impl SurfaceId {
    /// One of GeppIO's own.
    pub const fn new_static(name: &'static str) -> Self {
        Self {
            contributor: Contributor::BuiltIn,
            name: SharedString::new_static(name),
        }
    }

    /// One of GeppIO's own, with a name made while it runs.
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            contributor: Contributor::BuiltIn,
            name: name.into(),
        }
    }

    /// The one that a plugin calls `name`.
    pub fn of_plugin(owner: Owner, name: &SurfaceName) -> Self {
        Self {
            contributor: Contributor::Plugin(owner),
            name: name.as_str().to_owned().into(),
        }
    }

    pub fn contributor(&self) -> Contributor {
        self.contributor
    }

    /// Its name, which another contributor can give too.
    pub fn as_str(&self) -> &str {
        &self.name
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

/// A kind of place that a surface can be in, with what the host of that place asks of it. An
/// entry has each kind once at most.
#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    /// A frame of the Workbench.
    Widget(Box<Widget>),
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
    /// Its type, as the layout's model has it: [`Surfaces::widget_types`] gives it these.
    pub declared: WidgetType,
    /// It scrolls by itself, so its frame has no scroll area.
    pub scrolls: bool,
}

impl Widget {
    /// The widget that a plugin calls `name`. Whatever id `declared` has, the layout stores the
    /// one that its owner gives it. A plugin may ask for less than a widget needs to be seen and
    /// reached, and gets [`LEAST_SIZE`]. Its area scrolls by itself.
    pub fn of_plugin(owner: Owner, name: &SurfaceName, declared: WidgetType) -> Self {
        let id = owner.widget_type(name.as_str());
        let mut declared = WidgetType { id, ..declared };
        let c = &mut declared.constraint;
        let in_a_region = Region::ALL.map(|region| *c.region_min.get(region));
        for (region, least) in Region::ALL.into_iter().zip(in_a_region) {
            *c.region_min.get_mut(region) = least.map(at_least);
        }
        c.min = at_least(c.min);
        c.default = at_least(c.default);
        Self {
            declared,
            scrolls: true,
        }
    }

    /// The type that the layout stores (`host:terminal`).
    pub fn type_id(&self) -> &str {
        &self.declared.id
    }
}

/// `size`, or [`LEAST_SIZE`] where that is more.
fn at_least(size: Size) -> Size {
    Size::new(
        size.width.max(LEAST_SIZE.width),
        size.height.max(LEAST_SIZE.height),
    )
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
    /// What its contributor calls it, which for one of a plugin is never read alone
    /// ([`Surface::called`]).
    title: TextArg,
    /// Where it can be shown.
    pub offers: Vec<Offer>,
}

/// One entry of the registry.
pub struct Surface<W> {
    pub id: SurfaceId,
    /// What the person knows the plugin as, when it is one's.
    plugin: Option<SharedString>,
    pub declaration: Declaration,
    pub factory: Factory<W>,
    /// Whether a dialog of its own is open: the window that shows it then leaves Escape and the
    /// focus to the dialog.
    pub dialog: Rc<dyn Fn(&W) -> bool>,
}

impl<W> Clone for Surface<W> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            plugin: self.plugin.clone(),
            declaration: self.declaration.clone(),
            factory: self.factory.clone(),
            dialog: self.dialog.clone(),
        }
    }
}

impl<W> Surface<W> {
    /// A surface that has no place yet ([`Surface::with`]).
    pub fn new(
        id: SurfaceId,
        title: impl Into<TextArg>,
        factory: impl Fn(&mut W, &Showing, &mut Window, &mut Context<W>) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id,
            plugin: None,
            declaration: Declaration {
                title: title.into(),
                offers: Vec::new(),
            },
            factory: Rc::new(factory),
            dialog: Rc::new(|_| false),
        }
    }

    /// A widget of the Workbench as its type declares it: with the type's title, and over all of
    /// Main when the type can be maximized.
    pub fn of_widget(
        id: SurfaceId,
        widget: Widget,
        factory: impl Fn(&mut W, &Showing, &mut Window, &mut Context<W>) -> AnyElement + 'static,
    ) -> Self {
        let maximize = widget.declared.maximize;
        let title = widget.declared.title.clone();
        let surface = Self::new(id, title, factory).with(Offer::Widget(Box::new(widget)));
        if maximize {
            surface.with(Offer::Maximized)
        } else {
            surface
        }
    }

    /// The same surface, which can be shown there too.
    pub fn with(mut self, offer: Offer) -> Self {
        self.declaration.offers.push(offer);
        self
    }

    /// The same surface, of the plugin that the person knows as `plugin`. It is the name that GeppIO
    /// knows the plugin by, never what the surface says of itself, and the registry takes no surface
    /// of a plugin without it: a title alone could be that of one of GeppIO's.
    pub fn from_plugin(mut self, plugin: impl Into<SharedString>) -> Self {
        self.plugin = Some(plugin.into());
        self
    }

    /// The name of the plugin whose it is: it stands beside the title wherever that names it. None
    /// for one of GeppIO's.
    pub fn plugin(&self) -> Option<&SharedString> {
        let theirs = matches!(self.id.contributor, Contributor::Plugin(_));
        self.plugin.as_ref().filter(|_| theirs)
    }

    /// The same surface, with a dialog of its own ([`Surface::dialog`]).
    pub fn with_dialog(mut self, open: impl Fn(&W) -> bool + 'static) -> Self {
        self.dialog = Rc::new(open);
        self
    }

    /// What it is called: its title, and for one of a plugin first whose it is, since a plugin gives
    /// any title, also that of one of GeppIO's. It is an argument of the sentences that name it, and
    /// the title that its widget has in the layout's model.
    pub fn called(&self) -> TextArg {
        let title = self.declaration.title.clone();
        match self.plugin() {
            Some(plugin) => Text::new(Msg::WorkbenchPluginItem)
                .arg(plugin.as_ref())
                .arg(title)
                .into(),
            None => title,
        }
    }

    /// [`Surface::called`] in the current language.
    pub fn title(&self) -> SharedString {
        crate::text::current().arg(&self.called())
    }

    /// The title without whose it is, in the current language: only for a place that has the name
    /// of the plugin ([`Surface::plugin`]) beside it.
    pub fn bare_title(&self) -> SharedString {
        crate::text::current().arg(&self.declaration.title)
    }

    /// What it is as a widget, when it can be one.
    pub fn widget(&self) -> Option<&Widget> {
        let mut offers = self.declaration.offers.iter();
        offers.find_map(|offer| match offer {
            Offer::Widget(widget) => Some(widget.as_ref()),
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

/// The widget type of a surface that is one.
fn type_of<W>(surface: &Surface<W>) -> Option<&str> {
    surface.widget().map(Widget::type_id)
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
    /// It is a plugin's, and does not say which one's ([`Surface::from_plugin`]).
    Unnamed { id: SurfaceId },
    /// It offers one kind of place twice.
    Twice { id: SurfaceId },
    /// The key of its activity or of its window is no part of an element's id.
    Key { id: SurfaceId },
    /// The type of its widget is not the one that its contributor has for it.
    Type { id: SurfaceId },
    /// Its widget declares what a layout could not be read with while its plugin is away
    /// ([`plugin_may_declare`]).
    Wide { id: SurfaceId },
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
            Self::Unnamed { id } => {
                let id = id.as_str();
                write!(f, "the surface `{id}` does not name its plugin")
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
            Self::Type { id } => {
                let id = id.as_str();
                write!(f, "the widget type of the surface `{id}` is not its own")
            }
            Self::Wide { id } => {
                let id = id.as_str();
                write!(
                    f,
                    "the widget of the surface `{id}` declares more than a plugin's can"
                )
            }
        }
    }
}

impl std::error::Error for Refused {}

/// Refuses the widget of `surface` when its type is not the one that its contributor has for it,
/// or a plugin declares what a layout cannot be read without it.
fn check_widget<W>(surface: &Surface<W>) -> Result<(), Refused> {
    let Some(widget) = surface.widget() else {
        return Ok(());
    };
    let id = || surface.id.clone();
    match surface.id.contributor {
        Contributor::BuiltIn if widget.type_id().starts_with(PLUGIN_TYPE) => {
            Err(Refused::Type { id: id() })
        }
        Contributor::BuiltIn => Ok(()),
        Contributor::Plugin(owner)
            if widget.type_id() != owner.widget_type(surface.id.as_str()) =>
        {
            Err(Refused::Type { id: id() })
        }
        Contributor::Plugin(_) if !plugin_may_declare(&widget.declared) => {
            Err(Refused::Wide { id: id() })
        }
        Contributor::Plugin(_) => Ok(()),
    }
}

/// The surfaces of a window: GeppIO's in the order that they were registered, then the plugins'.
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
    /// Has `surface` here too. From then on a plugin's widget has whose it is in its title.
    pub fn register(&mut self, mut surface: Surface<W>) -> Result<(), Refused> {
        if surface.id.contributor != Contributor::BuiltIn && surface.plugin.is_none() {
            return Err(Refused::Unnamed { id: surface.id });
        }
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
        let activity = surface.activity().map(|own| &own.key);
        let window = surface.floating().map(|own| &own.key);
        if ![activity, window]
            .into_iter()
            .flatten()
            .all(|key| well_formed(key))
        {
            return Err(Refused::Key { id: surface.id });
        }
        check_widget(&surface)?;
        let same = self.entries.iter().find(|entry| {
            entry.id == surface.id
                || agree(type_of(entry), type_of(&surface))
                || agree(entry.activity().map(|own| &own.key), activity)
                || agree(entry.floating().map(|own| &own.key), window)
        });
        if let Some(same) = same {
            return Err(Refused::Taken {
                by: same.id.contributor,
                id: surface.id,
            });
        }
        if surface.plugin().is_some() {
            let called = surface.called();
            for offer in &mut surface.declaration.offers {
                if let Offer::Widget(widget) = offer {
                    widget.declared.title = called.clone();
                }
            }
        }
        self.entries.push(surface);
        Ok(())
    }

    /// GeppIO's surfaces of this list with `surfaces` in the place of all that the plugins have
    /// here, in the order given: that of the installed plugins, so that one which was updated keeps
    /// its place. With them, why each of the others was refused. This list stays as it is, so that
    /// a window can first ask its layout to take the types of the new one.
    pub fn with_plugins(
        &self,
        surfaces: impl IntoIterator<Item = Surface<W>>,
    ) -> (Self, Vec<Refused>) {
        let own = self.entries.iter();
        let own = own.filter(|entry| entry.id.contributor == Contributor::BuiltIn);
        let mut next = Self {
            entries: own.cloned().collect(),
        };
        let added = surfaces.into_iter().map(|surface| next.register(surface));
        let refused = added.filter_map(Result::err).collect();
        (next, refused)
    }

    /// The widget types that these surfaces show, in their order: what the layout's model is
    /// given.
    pub fn widget_types(&self) -> Registry {
        let (own, plugins): (Vec<_>, Vec<_>) = self
            .entries
            .iter()
            .partition(|entry| entry.id.contributor == Contributor::BuiltIn);
        let types = |entries: Vec<&Surface<W>>| {
            let widgets = entries.into_iter().filter_map(Surface::widget);
            widgets
                .map(|widget| widget.declared.clone())
                .collect::<Vec<_>>()
        };
        Registry::with_plugins(types(own), types(plugins))
    }

    pub fn get(&self, id: &SurfaceId) -> Option<&Surface<W>> {
        self.entries.iter().find(|entry| entry.id == *id)
    }

    /// The surface that shows the widget type `type_id` of the layout.
    pub fn of_type(&self, type_id: &str) -> Option<&Surface<W>> {
        self.entries
            .iter()
            .find(|entry| type_of(entry) == Some(type_id))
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
