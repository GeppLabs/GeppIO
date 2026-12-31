//! What a person sees of a view that changes while they look at it, frame by frame: in how many frames
//! something that was there is an empty place.

use std::collections::HashMap;
use std::sync::Arc;

use geppio_plugin_api::protocol::SourceValue;
use geppui::testing::ViewTest;
use gpui::{App, TestAppContext};

use super::filling::{HEBREW, HINDI};
use super::{Host, Surface, fill, give, listed, next_frame, one_frame, open, resize};
use crate::testkit::{a_text, prepared, row, set, text};
use crate::values::Values;

/// So many frames from a change to the next one: four changes in a second.
const BETWEEN: usize = 15;

/// How high the area is, in lines.
const ROWS: usize = 43;
const HIGH: f32 = 18.0 * ROWS as f32;

/// What is missing at the most after one of eight changes: that was there before it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Missing {
    /// The frames in which anything is.
    frames: usize,
    /// The texts of one of them that are not there, or shorter than they were.
    texts: usize,
    /// The most letters that one of them has less.
    letters: usize,
}

/// The texts on screen by their ids, each with how long it is without the sign that it is cut.
fn there(host: &mut ViewTest<Host>) -> HashMap<String, usize> {
    let all = host.elements().into_iter();
    all.map(|own| {
        let says = own.name.unwrap_or_default();
        let letters = says.trim_end_matches('\u{2026}').chars();
        (own.id.to_string(), letters.count())
    })
    .collect()
}

/// Changes it eight times, and looks at each frame until the next one.
fn watch(host: &mut ViewTest<Host>, change: impl Fn(&Surface, usize, &mut App)) -> Missing {
    let mut most = Missing::default();
    for moment in 1..=8 {
        let before = there(host);
        let mut frames = 0;
        for nth in 0..BETWEEN {
            if nth == 0 {
                one_frame(host, |surface, cx| change(surface, moment, cx));
            } else {
                next_frame(host);
            }
            let now = there(host);
            let less = before.iter().map(|(id, long)| {
                let own = now.get(id).copied().unwrap_or(0);
                long.saturating_sub(own)
            });
            let less: Vec<usize> = less.filter(|own| *own > 0).collect();
            frames += usize::from(!less.is_empty());
            most.texts = most.texts.max(less.len());
            most.letters = less.iter().copied().fold(most.letters, usize::max);
        }
        most.frames = most.frames.max(frames);
    }
    most
}

/// A table that fills the view: rows of so many texts of a value.
fn table(rows: usize, across: usize) -> String {
    let cell =
        |n: usize| format!(r#"{{"kind":"text","key":"t{n}","text":{{"bind":"status.v{n}"}}}}"#);
    let of = |line: usize| {
        let cells: Vec<String> = (0..across).map(|at| cell(across * line + at)).collect();
        row("", &cells.iter().map(String::as_str).collect::<Vec<_>>())
    };
    listed(&(0..rows).map(of).collect::<Vec<_>>())
}

/// The values of the table at one moment: those of every `every`th text change with it.
fn at(moment: usize, texts: usize, every: usize, letters: usize) -> Values {
    let own = |n: usize| {
        let now = if n.is_multiple_of(every) { moment } else { 0 };
        let number = format!("{n}.{now} ");
        let own = format!("{number:x<letters$}");
        (format!("v{n}"), own)
    };
    let all: Vec<(String, String)> = (0..texts).map(own).collect();
    let all: Vec<(&str, Option<SourceValue>)> = all
        .iter()
        .map(|(key, own)| (key.as_str(), a_text(own)))
        .collect();
    set(&Values::default(), &all)
}

/// A table that fills the view has no empty place while its values change, all of them at once. That
/// begins where so many of them change that they are more than one draw, and is one frame then.
#[gpui::test]
fn a_table_whose_values_change(cx: &mut TestAppContext) {
    for (across, letters, every, frames) in
        [(4, 24, 1, 0), (6, 12, 2, 0), (8, 12, 4, 0), (8, 12, 2, 1)]
    {
        let texts = across * ROWS;
        let mut host = open(cx, &table(ROWS, across));
        resize(&mut host, 640.0, HIGH);
        give(&mut host, &at(0, texts, every, letters));
        fill(&mut host);
        let most = watch(&mut host, |surface, moment, cx| {
            surface.set(Arc::new(at(moment, texts, every, letters)), cx);
        });
        assert_eq!(
            most.frames, frames,
            "{across}, {letters}, {every}: {most:?}"
        );
    }
}

/// Nothing of a conversation is missing while its last paragraph grows, however long that is, as long as
/// one draw pays for it.
#[gpui::test]
fn a_conversation_that_grows(cx: &mut TestAppContext) {
    for (from, letters) in [
        ('0', 3_800),
        (HEBREW, 2_000),
        (HINDI, 1_000),
        ('\u{4e00}', 500),
    ] {
        let said = |n: usize, words: usize| {
            // Words of four letters.
            let own = |at: usize| -> String {
                let number = format!("{:04}", (7 * at + 1_000 * n) % 10_000);
                let digits = number.chars().filter_map(|own| own.to_digit(10));
                digits
                    .filter_map(|own| char::from_u32(u32::from(from) + own))
                    .collect()
            };
            let all: Vec<String> = (0..words).map(own).collect();
            text(&format!("p{n}"), &all.join(" "), r#""wrap":true"#)
        };
        let view = |words: usize| {
            let mut all: Vec<String> = (0..3).map(|n| said(n, 40)).collect();
            all.push(said(3, words));
            listed(&all)
        };
        let words = letters / 5;
        let mut host = open(cx, &view(words));
        resize(&mut host, 640.0, HIGH);
        fill(&mut host);
        let most = watch(&mut host, |surface, moment, cx| {
            surface.show(Some(prepared(&view(words + 4 * moment))), cx);
        });
        assert_eq!(most, Missing::default(), "{from:?}");
    }
}
