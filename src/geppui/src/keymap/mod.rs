//! Keys as data. Every keyboard command of a GeppUI component is a GPUI action; the
//! component declares its actions and the key context it sets on its element, and handles
//! the actions that reach it. Which keys send which action is a [`Keymap`]: the defaults of
//! every component ([`Keymap::defaults`]), which the host can extend, rebind or replace
//! before it installs them ([`Keymap::install`]).
//!
//! The submodules hold each component's actions, its key context and its default bindings.
//! A component that ignores a modifier for a key (an arrow moves the same with or without
//! Alt) binds every combination it accepts, so the defaults behave as the component did
//! before keys were data. Ctrl together with Alt is AltGr on many keyboards: it never counts
//! as Ctrl.
//!
//! Precedence follows GPUI: a binding whose context matches deeper in the focused element's
//! ancestry wins, and among bindings of the same depth the one added later wins. The
//! defaults list the find widget's bindings after the text field's, so the find widget's
//! Enter wins inside its inputs.
pub mod controls;
pub mod editor;
pub mod find;
pub mod layout;
pub mod lists;
pub mod text_field;

use std::fmt;
use std::rc::Rc;

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, SharedString};

/// One key binding: the keystrokes (GPUI syntax, such as `ctrl-shift-z`), the action they
/// send and the key context they apply in (`None`: everywhere).
pub struct Binding {
    keystrokes: SharedString,
    action: Box<dyn Action>,
    context: Option<SharedString>,
}

impl Binding {
    /// `keystrokes` send `action` while the focus is inside an element of `context`.
    pub fn new(
        keystrokes: impl Into<SharedString>,
        action: impl Action,
        context: Option<&str>,
    ) -> Self {
        Self {
            keystrokes: keystrokes.into(),
            action: Box::new(action),
            context: context.map(|context| SharedString::from(context.to_owned())),
        }
    }

    /// The keystrokes, in GPUI syntax.
    pub fn keystrokes(&self) -> &str {
        &self.keystrokes
    }

    /// The action the keystrokes send.
    pub fn action(&self) -> &dyn Action {
        self.action.as_ref()
    }

    /// The key context the binding applies in; `None` is everywhere.
    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }
}

impl Clone for Binding {
    fn clone(&self) -> Self {
        Self {
            keystrokes: self.keystrokes.clone(),
            action: self.action.boxed_clone(),
            context: self.context.clone(),
        }
    }
}

impl fmt::Debug for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Binding")
            .field("keystrokes", &self.keystrokes)
            .field("action", &self.action.name())
            .field("context", &self.context)
            .finish()
    }
}

/// A binding that could not be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeymapError {
    /// The keystrokes are not valid GPUI keystrokes.
    Keystrokes {
        /// The keystrokes as written.
        keystrokes: SharedString,
    },
    /// The context is not a valid key context expression.
    Context {
        /// The context as written.
        context: SharedString,
    },
}

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Keystrokes { keystrokes } => write!(f, "invalid keystrokes `{keystrokes}`"),
            Self::Context { context } => write!(f, "invalid key context `{context}`"),
        }
    }
}

impl std::error::Error for KeymapError {}

/// A list of bindings, in precedence order (a later binding wins over an earlier one of the
/// same context depth).
#[derive(Clone, Debug, Default)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

impl Keymap {
    /// An empty keymap.
    pub fn new() -> Self {
        Self::default()
    }

    /// The default bindings of every GeppUI component.
    pub fn defaults() -> Self {
        let mut keymap = text_field::bindings();
        keymap
            .extend(editor::bindings())
            .extend(find::bindings())
            .extend(controls::bindings())
            .extend(lists::bindings())
            .extend(layout::bindings());
        keymap
    }

    /// Adds a binding; it wins over the earlier bindings of the same context depth.
    pub fn bind(
        &mut self,
        keystrokes: impl Into<SharedString>,
        action: impl Action,
        context: Option<&str>,
    ) -> &mut Self {
        self.bindings
            .push(Binding::new(keystrokes, action, context));
        self
    }

    /// Adds every binding of `other` after these.
    pub fn extend(&mut self, other: Keymap) -> &mut Self {
        self.bindings.extend(other.bindings);
        self
    }

    /// Removes every binding of exactly `keystrokes` in `context`; returns how many there
    /// were.
    pub fn unbind(&mut self, keystrokes: &str, context: Option<&str>) -> usize {
        let before = self.bindings.len();
        self.bindings
            .retain(|b| !(b.keystrokes.as_ref() == keystrokes && b.context() == context));
        before - self.bindings.len()
    }

    /// Makes `keystrokes` the only keys of `action`: every binding of it is removed and one
    /// binding of `keystrokes` takes its place in each context it had. Returns how many
    /// bindings were replaced (none when `action` had no binding).
    pub fn rebind(&mut self, action: &dyn Action, keystrokes: &str) -> usize {
        let mut contexts: Vec<Option<SharedString>> = Vec::new();
        let mut at = None;
        let mut index = 0;
        let mut replaced = 0;
        self.bindings.retain(|b| {
            let same = b.action.partial_eq(action);
            if same {
                replaced += 1;
                at.get_or_insert(index);
                if !contexts.contains(&b.context) {
                    contexts.push(b.context.clone());
                }
            } else {
                index += 1;
            }
            !same
        });
        let at = at.unwrap_or(self.bindings.len());
        let fresh = contexts.into_iter().map(|context| Binding {
            keystrokes: SharedString::from(keystrokes.to_owned()),
            action: action.boxed_clone(),
            context,
        });
        let tail = self.bindings.split_off(at);
        self.bindings.extend(fresh);
        self.bindings.extend(tail);
        replaced
    }

    /// The bindings, in precedence order.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// Adds the bindings to the application's keymap. Nothing is added when one of them is
    /// not valid.
    pub fn install(&self, cx: &mut App) -> Result<(), KeymapError> {
        let mut loaded = Vec::with_capacity(self.bindings.len());
        for binding in &self.bindings {
            let predicate = match &binding.context {
                Some(context) => Some(Rc::new(
                    KeyBindingContextPredicate::parse(context).map_err(|_| {
                        KeymapError::Context {
                            context: context.clone(),
                        }
                    })?,
                )),
                None => None,
            };
            let key = KeyBinding::load(
                &binding.keystrokes,
                binding.action.boxed_clone(),
                predicate,
                false,
                None,
                cx,
            )
            .map_err(|_| KeymapError::Keystrokes {
                keystrokes: binding.keystrokes.clone(),
            })?;
            loaded.push(key);
        }
        cx.bind_keys(loaded);
        Ok(())
    }
}

/// The eight combinations of Shift, Ctrl and Alt, as keystroke prefixes: for a key whose
/// component ignores its modifiers.
pub(crate) const ANY: [&str; 8] = [
    "",
    "shift-",
    "ctrl-",
    "alt-",
    "ctrl-shift-",
    "alt-shift-",
    "ctrl-alt-",
    "ctrl-alt-shift-",
];

/// Binds `key` with each of `prefixes` to `action` in `context`.
pub(crate) fn bind_each<A: Action + Clone>(
    keymap: &mut Keymap,
    prefixes: &[&str],
    key: &str,
    action: A,
    context: &str,
) {
    for prefix in prefixes {
        keymap.bind(format!("{prefix}{key}"), action.clone(), Some(context));
    }
}

#[cfg(test)]
mod tests;
