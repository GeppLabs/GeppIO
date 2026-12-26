//! What a view test drew as text, read where the UI framework hands a line to the platform's text
//! system: for a text that is no element of its own.
use std::borrow::Cow;
use std::sync::{Arc, Mutex, PoisonError};

use gpui::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, NoopTextSystem,
    Pixels, PlatformTextSystem, RenderGlyphParams, Result, Size, TestAppContext, TextRenderingMode,
};

/// Every line drawn since the last [`Drawn::take`]. One that was drawn before and did not change is
/// not there again.
#[derive(Clone, Default)]
pub(super) struct Drawn(Arc<Mutex<Vec<String>>>);

impl Drawn {
    pub(super) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The text system of the test platform, which keeps what it is asked to lay out.
struct Kept {
    inner: NoopTextSystem,
    drawn: Drawn,
}

impl PlatformTextSystem for Kept {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.inner.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> Result<FontId> {
        self.inner.font_id(descriptor)
    }

    fn font_metrics(&self, font: FontId) -> FontMetrics {
        self.inner.font_metrics(font)
    }

    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> Result<Bounds<f32>> {
        self.inner.typographic_bounds(font, glyph)
    }

    fn advance(&self, font: FontId, glyph: GlyphId) -> Result<Size<f32>> {
        self.inner.advance(font, glyph)
    }

    fn glyph_for_char(&self, font: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(font, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.inner.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.inner.rasterize_glyph(params, bounds)
    }

    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut drawn = self.drawn.0.lock().unwrap_or_else(PoisonError::into_inner);
        drawn.push(text.to_owned());
        self.inner.layout_line(text, size, runs)
    }

    fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
        self.inner.recommended_rendering_mode(font, size)
    }
}

/// An application of its own on the executor of `cx`, with what it draws as text.
pub(super) fn application(cx: &TestAppContext) -> (TestAppContext, Drawn) {
    let drawn = Drawn::default();
    let kept = Kept {
        inner: NoopTextSystem,
        drawn: drawn.clone(),
    };
    let name = cx.test_function_name();
    let own = TestAppContext::build_with_text_system(cx.dispatcher.clone(), name, Arc::new(kept));
    (own, drawn)
}
