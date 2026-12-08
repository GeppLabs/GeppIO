//! A counter a view bumps where it does work, for a test to read.
use std::{cell::Cell, rc::Rc};

/// A counter a view bumps in `render`, or a row closure for the rows it builds, and a test
/// reads: views rendered, rows built. Clones share one count.
///
/// ```text
/// impl Render for Rows {
///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
///         self.renders.bump();
///         …
///     }
/// }
///
/// view.click("rows-next");
/// assert_eq!(renders.take(), 1, "one input, one render");
/// ```
///
/// A view of a shipped build holds no probe: the field and the call that bumps it compile
/// under `cfg(any(test, feature = "test-support"))`, as this type does.
#[derive(Clone, Debug, Default)]
pub struct RenderProbe(Rc<Cell<usize>>);

impl RenderProbe {
    /// A probe at zero.
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts one: a render, a row built.
    pub fn bump(&self) {
        self.add(1);
    }

    /// Counts `n`: the rows of a range built in one call.
    pub fn add(&self, n: usize) {
        self.0.set(self.0.get() + n);
    }

    /// The count so far.
    pub fn count(&self) -> usize {
        self.0.get()
    }

    /// The count so far, and starts again from zero: the work of the step just driven.
    pub fn take(&self) -> usize {
        self.0.take()
    }
}
