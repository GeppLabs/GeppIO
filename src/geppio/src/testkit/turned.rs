//! The texts that a view test's application lays out with a character that changes their order
//! without being seen, or with the mark that stands for one ([`Turned`]). Every text that is drawn
//! is laid out by the platform's text system, whatever element holds it, so none is missed.
use std::{
    borrow::Cow,
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use geppui::editor::words::{blank, turns, unseen};
use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, Hsla, LineLayout,
    MissingGlyphSink, NoopTextSystem, Pixels, PlatformTextSystem, RenderGlyphParams, Result, Size,
    TestAppContext, TextRenderingMode,
};

/// Whether `c` is to be shown as a mark in a text from outside. A tab and a line break stay where
/// the text may have them. The blank letters of the tests are beside right-to-left ones.
pub(super) fn raw(c: char) -> bool {
    (unseen(c) || blank(c)) && !matches!(c, '\t' | '\n')
}

/// Whether `text`, as the application shows it, has a [`raw`] character. Its own letter after a
/// name is none: a right-to-left letter is before that one, and a sign, a space or the end after
/// it. One that a name of the tests brings has a letter after it, or no such letter before it.
pub(super) fn turned(text: &str) -> bool {
    let own = |at: usize| {
        let mut rest = text[at..].chars();
        rest.next() == Some('\u{200e}')
            && !rest.next().is_some_and(char::is_alphabetic)
            && text[..at].contains(turns)
    };
    text.char_indices().any(|(at, c)| raw(c) && !own(at))
}

/// The texts laid out so far that hold such a character or its mark.
#[derive(Clone, Default)]
pub(super) struct Turned(Arc<Mutex<BTreeSet<String>>>);

impl Turned {
    /// A test application on the executor of `cx`, and what is laid out in it.
    pub(super) fn listen(cx: &TestAppContext) -> (TestAppContext, Self) {
        let turned = Self::default();
        let text_system = Arc::new(Listening {
            inner: NoopTextSystem,
            turned: turned.clone(),
        });
        let app = TestAppContext::build_with_text_system(
            cx.dispatcher.clone(),
            cx.test_function_name(),
            text_system,
        );
        (app, turned)
    }

    /// The texts, which are forgotten.
    pub(super) fn take(&self) -> BTreeSet<String> {
        std::mem::take(&mut *self.0.lock().expect("the texts"))
    }
}

/// The test platform's text system, listened to.
struct Listening {
    inner: NoopTextSystem,
    turned: Turned,
}

impl PlatformTextSystem for Listening {
    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        // The width of each letter of a text is asked too, and so that of the application's own.
        let own = text == "\u{200e}";
        if !own && text.contains(|c| raw(c) || c == char::REPLACEMENT_CHARACTER) {
            let mut turned = self.turned.0.lock().expect("the texts");
            turned.insert(text.to_owned());
        }
        self.inner.layout_line(text, font_size, runs)
    }

    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.inner.add_fonts(fonts)
    }

    fn set_missing_glyph_sink(&self, sink: Option<Arc<dyn MissingGlyphSink>>) {
        self.inner.set_missing_glyph_sink(sink);
    }

    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        self.inner.font_id(descriptor)
    }

    fn prewarm_fonts(&self, font_ids: &[FontId]) {
        self.inner.prewarm_fonts(font_ids);
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.inner.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        self.inner.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.inner.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.inner.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.inner.rasterize_glyph(params, raster_bounds)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.inner.recommended_rendering_mode(font_id, font_size)
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.inner.glyph_dilation_for_color(color)
    }
}
