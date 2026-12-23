//! PDFium adapter (rendering, text extraction, page geometry, flattening, forms).
//!
//! The PDFium library is loaded once from an absolute, trusted path. PDFium is not safe for
//! unrestricted concurrent use, so every operation runs while holding a process-wide
//! mutex: PDFium work is serialized. This is the documented thread-safety model
//! (see docs/DECISIONS.md, D-007).

use std::path::Path;
use std::sync::{Mutex, OnceLock};

use image::DynamicImage;
use pdfium_render::prelude::*;

use crate::error::{EngineError, Result};
use crate::qpdf::Secret;

/// Upper bound for one rendered bitmap (width * height). Protects against hostile page
/// sizes / DPI combinations exhausting memory.
pub const MAX_RENDER_PIXELS: u64 = 120_000_000;

static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
static GUARD: Mutex<()> = Mutex::new(());

/// Bind the PDFium DLL. Subsequent calls are no-ops and return the first result.
pub fn init(dll_path: &Path) -> Result<()> {
    let r = PDFIUM.get_or_init(|| {
        if !dll_path.is_absolute() || !dll_path.is_file() {
            return Err("pdfium library not found".to_string());
        }
        Pdfium::bind_to_library(dll_path).map(Pdfium::new).map_err(|e| format!("{e:?}"))
    });
    r.as_ref().map(|_| ()).map_err(|e| EngineError::EngineMissing(format!("pdfium: {e}")))
}

pub fn is_available() -> bool {
    matches!(PDFIUM.get(), Some(Ok(_)))
}

/// Run `f` with exclusive access to PDFium.
pub fn with<R>(f: impl FnOnce(&Pdfium) -> Result<R>) -> Result<R> {
    let p = match PDFIUM.get() {
        Some(Ok(p)) => p,
        _ => return Err(EngineError::EngineMissing("pdfium".into())),
    };
    let _g = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    f(p)
}

pub fn open<'a>(p: &'a Pdfium, path: &Path, password: Option<&Secret>) -> Result<PdfDocument<'a>> {
    match p.load_pdf_from_file(path, password.map(|s| s.expose())) {
        Ok(d) => Ok(d),
        Err(PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)) => {
            if password.is_some() {
                Err(EngineError::InvalidPassword)
            } else {
                Err(EngineError::PasswordRequired)
            }
        }
        Err(e) => Err(e.into()),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    pub dpi: f32,
    pub transparent: bool,
    pub render_forms: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions { dpi: 150.0, transparent: false, render_forms: true }
    }
}

/// Render one page (0-based index) to an RGBA image.
pub fn render_page(doc: &PdfDocument<'_>, index: i32, opts: RenderOptions) -> Result<DynamicImage> {
    if !(18.0..=1200.0).contains(&opts.dpi) {
        return Err(EngineError::InvalidInput("DPI must be between 18 and 1200".into()));
    }
    let page = doc.pages().get(index)?;
    let w_pt = page.width().value as f64;
    let h_pt = page.height().value as f64;
    let w_px = (w_pt / 72.0 * opts.dpi as f64).round().max(1.0);
    let h_px = (h_pt / 72.0 * opts.dpi as f64).round().max(1.0);
    if (w_px * h_px) as u64 > MAX_RENDER_PIXELS {
        return Err(EngineError::ResourceLimit(format!("page {} would render to {}x{} pixels; lower the DPI", index + 1, w_px, h_px)));
    }
    let clear = if opts.transparent { PdfColor::new(255, 255, 255, 0) } else { PdfColor::WHITE };
    let cfg =
        PdfRenderConfig::new().set_target_size(w_px as Pixels, h_px as Pixels).set_clear_color(clear).render_form_data(opts.render_forms);
    let bmp = page.render_with_config(&cfg)?;
    Ok(bmp.as_image()?)
}

/// Render a thumbnail with the longest side limited to `max_px`.
pub fn render_thumbnail(doc: &PdfDocument<'_>, index: i32, max_px: u16) -> Result<DynamicImage> {
    let page = doc.pages().get(index)?;
    let cfg = PdfRenderConfig::new()
        .set_maximum_width(max_px as Pixels)
        .set_maximum_height(max_px as Pixels)
        .set_clear_color(PdfColor::WHITE)
        .render_form_data(true);
    let bmp = page.render_with_config(&cfg)?;
    let img = bmp.as_image()?;
    Ok(img)
}

pub fn page_count(doc: &PdfDocument<'_>) -> u32 {
    doc.pages().len() as u32
}

/// Full text of one page in PDFium's extraction order. Uses the character stream
/// rather than a bounding rectangle so rotated pages are handled correctly.
pub fn page_text(page: &PdfPage<'_>) -> Result<String> {
    let text = page.text()?;
    let mut s = String::new();
    for c in text.chars().iter() {
        if let Some(ch) = c.unicode_char() {
            if ch != '\0' {
                s.push(ch);
            }
        }
    }
    Ok(s.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Text of each page, in PDFium's extraction order.
pub fn page_texts(doc: &PdfDocument<'_>) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for page in doc.pages().iter() {
        out.push(page_text(&page)?);
    }
    Ok(out)
}

/// Page sizes in points, as displayed (after /Rotate).
pub fn page_sizes(doc: &PdfDocument<'_>) -> Vec<(f32, f32)> {
    doc.pages().iter().map(|p| (p.width().value, p.height().value)).collect()
}

/// Convenience: open a file and return its page texts.
pub fn extract_texts(path: &Path, password: Option<&Secret>) -> Result<Vec<String>> {
    with(|p| {
        let doc = open(p, path, password)?;
        page_texts(&doc)
    })
}

pub fn version_probe() -> Result<String> {
    with(|p| {
        // Functional smoke test: create a document with one page in memory.
        let mut doc = p.create_new_pdf()?;
        doc.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        let bytes = doc.save_to_bytes()?;
        if bytes.starts_with(b"%PDF") {
            Ok("chromium/8179".to_string())
        } else {
            Err(EngineError::failed("pdfium", "smoke test produced invalid output"))
        }
    })
}
