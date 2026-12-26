//! Waiting for the grant to come back.
//!
//! Who waits is woken when the grant is here again, and looks for itself: it is not handed a
//! grant, because by then another operation may have it, or another folder may be open. Nothing
//! asks at intervals, and a wait has at most one timer, the one that ends it.
use std::sync::{Arc, Weak};
use std::time::Duration;

use gpui::{AsyncApp, Context, FutureExt, WeakEntity};

use super::Project;
use crate::signal::Signal;

/// Who waits. One that gave up leaves its place when the next one begins to wait.
#[derive(Default)]
pub(super) struct Waiting(Vec<Weak<Signal>>);

impl Waiting {
    fn one_more(&mut self) -> Arc<Signal> {
        self.0.retain(|who| who.strong_count() > 0);
        let signal = Arc::default();
        self.0.push(Arc::downgrade(&signal));
        signal
    }

    pub(super) fn wake(&self) {
        for who in self.0.iter().filter_map(Weak::upgrade) {
            who.notify();
        }
    }

    #[cfg(test)]
    pub(super) fn places(&self) -> usize {
        self.0.len()
    }
}

/// Nobody waits for a window that is gone.
impl Drop for Waiting {
    fn drop(&mut self) {
        self.wake();
    }
}

/// What `look` finds in `window`: now, or as soon as it finds something when who waits is woken.
/// `None`: there was nothing within `limit`, if there is one, or the window is gone.
pub async fn wait<W, T>(
    window: &WeakEntity<W>,
    limit: Option<Duration>,
    cx: &mut AsyncApp,
    mut look: impl FnMut(&mut W, &mut Context<W>) -> Option<T>,
) -> Option<T>
where
    W: AsMut<Project> + 'static,
{
    // What is here already takes no place and arms no timer.
    let now = window.update(cx, |it, cx| {
        look(it, cx).ok_or_else(|| it.as_mut().waiting.one_more())
    });
    let woken = match now.ok()? {
        Ok(found) => return Some(found),
        Err(woken) => woken,
    };
    let executor = cx.background_executor().clone();
    let looks = async {
        loop {
            woken.wait().await;
            if let Some(found) = window.update(cx, &mut look).ok()? {
                return Some(found);
            }
        }
    };
    match limit {
        Some(limit) => looks.with_timeout(limit, &executor).await.ok()?,
        None => looks.await,
    }
}

#[cfg(test)]
mod tests;
