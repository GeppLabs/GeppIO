//! The rules of a window's toast: the latest message, for a moment, and what stays in it while
//! its reason holds. The window that draws it owns one [`Toasts`], says when a gesture hides it,
//! and says aloud what it gives as news, each time once.
//!
//! The rules read no clock: `now` is the motion clock's time in milliseconds ([`geppui::now`]),
//! which the caller gives. A message that only shows asks for no frame: the one timer of
//! [`Toasts::end_on_time`] draws the window again when it ends.
use std::time::Duration;

use gpui::{Context, Task};

use crate::text::Text;

/// How long a message shows, in milliseconds.
pub const TOAST_MS: f64 = 3200.0;

/// What stays in the toast, in the order that it shows.
const STANDING: usize = 3;

/// The messages of one window's toast.
#[derive(Default)]
pub struct Toasts {
    /// The latest message and since when, without words once it was cleared; `None` until the
    /// first.
    latest: Option<(Option<Text>, f64)>,
    /// The latest message, until it was said.
    news: Option<Text>,
    /// What stays, as the last frame had it, and whether it is still to be said.
    standing: [(Option<Text>, bool); STANDING],
    /// The wait for the end of what shows.
    end: Option<Task<()>>,
}

impl Toasts {
    /// Shows `message`. The same message again does not restart it (the toast follows changes of
    /// the message), and is said again once the toast is gone.
    pub fn show(&mut self, message: &Text, now: f64) {
        let shown = self.latest.as_ref();
        let since = shown.filter(|(shown, _)| shown.as_ref() == Some(message));
        let since = since.map(|(_, at)| *at);
        if since.is_none() {
            self.latest = Some((Some(message.clone()), now));
        }
        if since.is_none_or(|at| now - at >= TOAST_MS) {
            self.news = Some(message.clone());
        }
    }

    /// Shows and says `message` from `now`, the same one as before too: what the end of a gesture
    /// did, or why something does not open.
    pub fn show_again(&mut self, message: &Text, now: f64) {
        self.latest = Some((Some(message.clone()), now));
        self.news = Some(message.clone());
    }

    /// Shows the latest message again from `now`: a gesture that hid it just ended. It is not
    /// said again.
    pub fn rearm(&mut self, now: f64) {
        if let Some((Some(_), since)) = &mut self.latest {
            *since = now;
        }
    }

    /// Takes the message away: nothing shows, and the next one shows even when it repeats the
    /// last.
    pub fn clear(&mut self, now: f64) {
        self.latest = Some((None, now));
        self.news = None;
        self.end = None;
    }

    /// The latest message, however long ago, and since when; without words once it was cleared,
    /// and `None` until the first.
    pub fn latest(&self) -> Option<(Option<&Text>, f64)> {
        let (message, since) = self.latest.as_ref()?;
        Some((message.as_ref(), *since))
    }

    /// The message that shows at `now`: none while it is `hidden` by a gesture.
    pub fn text(&self, now: f64, hidden: bool) -> Option<&Text> {
        self.latest
            .as_ref()
            .filter(|_| !hidden && self.lives(now))
            .and_then(|(message, _)| message.as_ref())
    }

    /// Whether the time of the latest message is not over at `now`, hidden by a gesture or not.
    pub fn lives(&self, now: f64) -> bool {
        self.left(now).is_some()
    }

    /// How long the latest message still has at `now`, in whole milliseconds, rounded up.
    fn left(&self, now: f64) -> Option<Duration> {
        let (_, since) = self.latest().filter(|(message, _)| message.is_some())?;
        let left = TOAST_MS - (now - since);
        (left > 0.0).then(|| Duration::from_millis(left.ceil() as u64))
    }

    /// What stays in the toast, as the frame that is drawn has it: what comes is news.
    pub fn stand(&mut self, standing: [Option<Text>; STANDING]) {
        for (before, now) in self.standing.iter_mut().zip(standing) {
            if before.0 != now {
                *before = (now.clone(), now.is_some());
            }
        }
    }

    /// What there is to say, the first time it is asked: what came to stay, and the latest
    /// message, once no gesture has it `hidden`.
    pub fn news(&mut self, hidden: bool) -> [Option<Text>; STANDING + 1] {
        let message = self.news.take_if(|_| !hidden);
        let [first, second, third] = self.standing.each_mut().map(|(text, news)| {
            let text = text.as_ref().filter(|_| std::mem::take(news));
            text.cloned()
        });
        [first, second, third, message]
    }

    /// Draws `V` again when what shows ends. Whoever draws the toast calls it in each frame, with
    /// where the view keeps these: there is one wait at a time, and it goes on for a message that
    /// came meanwhile. It goes with the view, which it holds weakly.
    pub fn end_on_time<V: 'static>(
        &mut self,
        now: f64,
        of: fn(&mut V) -> &mut Self,
        cx: &mut Context<V>,
    ) {
        if self.end.is_some() {
            return;
        }
        let Some(mut left) = self.left(now) else {
            return;
        };
        self.end = Some(cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(left).await;
                let more = view.update(cx, |view, cx| {
                    let toasts = of(view);
                    let more = toasts.left(geppui::now(cx));
                    if more.is_none() {
                        toasts.end = None;
                        cx.notify();
                    }
                    more
                });
                match more {
                    Ok(Some(more)) => left = more,
                    _ => return,
                }
            }
        }));
    }
}

#[cfg(test)]
mod tests;
