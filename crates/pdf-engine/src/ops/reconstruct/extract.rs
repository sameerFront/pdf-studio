//! Page content extraction for reconstruction, in *display space*: points, origin at the
//! top-left of the page as displayed (after /Rotate), y down.

use std::io::Cursor;

use image::{DynamicImage, GenericImageView};
use pdfium_render::prelude::*;

use crate::ops::overlay::PageGeom;
use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect { x0: x0.min(x1), y0: y0.min(y1), x1: x0.max(x1), y1: y0.max(y1) }
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn cx(&self) -> f32 {
        (self.x0 + self.x1) / 2.0
    }
    pub fn cy(&self) -> f32 {
        (self.y0 + self.y1) / 2.0
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    pub fn contains_point(&self, x: f32, y: f32, tol: f32) -> bool {
        x >= self.x0 - tol && x <= self.x1 + tol && y >= self.y0 - tol && y <= self.y1 + tol
    }
    pub fn area(&self) -> f32 {
        self.w().max(0.0) * self.h().max(0.0)
    }
}

/// One character as PDFium extracted it.
#[derive(Debug, Clone)]
pub struct RChar {
    pub ch: char,
    pub r: Rect,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub font: String,
    pub color: [u8; 3],
    /// PDFium index (content order); keeps ligature clusters in logical order.
    pub idx: usize,
    /// Whitespace (real or inserted by PDFium) — a word separator.
    pub space: bool,
}

#[derive(Debug, Clone)]
pub struct RImage {
    pub r: Rect,
    /// Encoded bytes and whether they are JPEG (otherwise PNG).
    pub bytes: Vec<u8>,
    pub jpeg: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PageData {
    pub w: f32,
    pub h: f32,
    pub chars: Vec<RChar>,
    pub images: Vec<RImage>,
    /// Horizontal rules: (y, x0, x1). Vertical rules: (x, y0, y1).
    pub hrules: Vec<(f32, f32, f32)>,
    pub vrules: Vec<(f32, f32, f32)>,
    /// Path objects that are neither table rules nor plain backgrounds.
    pub vector_objects: usize,
    pub invisible_chars: usize,
    pub rotated_chars: usize,
}

fn geom(page: &PdfPage<'_>) -> PageGeom {
    let b = page.boundaries();
    let r = |bb: std::result::Result<PdfPageBoundaryBox, PdfiumError>| {
        bb.ok().map(|b| [b.bounds.left().value, b.bounds.bottom().value, b.bounds.right().value, b.bounds.top().value])
    };
    let media = r(b.media()).unwrap_or([0.0, 0.0, page.width().value, page.height().value]);
    let crop = r(b.crop()).unwrap_or(media);
    let rotate = match page.rotation().unwrap_or(PdfPageRenderRotation::None) {
        PdfPageRenderRotation::None => 0,
        PdfPageRenderRotation::Degrees90 => 90,
        PdfPageRenderRotation::Degrees180 => 180,
        PdfPageRenderRotation::Degrees270 => 270,
    };
    PageGeom { media, crop, rotate }
}

fn to_display(g: &PageGeom, r: &PdfRect) -> Rect {
    let (ax, ay) = g.user_to_display(r.left().value, r.bottom().value);
    let (bx, by) = g.user_to_display(r.right().value, r.top().value);
    Rect::new(ax, ay, bx, by)
}

const MAX_IMAGE_PIXELS: u64 = 40_000_000;

fn encode_image(img: &DynamicImage) -> Option<(Vec<u8>, bool)> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || (w as u64) * (h as u64) > MAX_IMAGE_PIXELS {
        return None;
    }
    let has_alpha = img.color().has_alpha();
    let mut buf = Cursor::new(Vec::new());
    // Photos without transparency as JPEG (much smaller), everything else as PNG.
    if !has_alpha && (w as u64) * (h as u64) > 160_000 {
        let rgb = img.to_rgb8();
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88);
        rgb.write_with_encoder(enc).ok()?;
        Some((buf.into_inner(), true))
    } else {
        img.write_to(&mut buf, image::ImageFormat::Png).ok()?;
        Some((buf.into_inner(), false))
    }
}

struct Walk<'a, 'd> {
    g: &'a PageGeom,
    doc: &'a PdfDocument<'d>,
    want_images: bool,
    out: &'a mut PageData,
}

impl Walk<'_, '_> {
    fn object(&mut self, o: &PdfPageObject<'_>, depth: u32) {
        if depth > 8 {
            return;
        }
        if let Some(form) = o.as_x_object_form_object() {
            for child in form.iter() {
                self.object(&child, depth + 1);
            }
            return;
        }
        let Ok(q) = o.bounds() else { return };
        let r = to_display(self.g, &q.to_rect());
        if let Some(img) = o.as_image_object() {
            if self.want_images && r.w() > 2.0 && r.h() > 2.0 {
                if let Some((bytes, jpeg)) = img.get_processed_image(self.doc).ok().as_ref().and_then(encode_image) {
                    self.out.images.push(RImage { r, bytes, jpeg });
                }
            }
            return;
        }
        if let Some(path) = o.as_path_object() {
            let stroked = path.is_stroked().unwrap_or(false);
            let (w, h) = (r.w(), r.h());
            if w >= 6.0 && h <= 2.5 {
                self.out.hrules.push((r.cy(), r.x0, r.x1));
            } else if h >= 6.0 && w <= 2.5 {
                self.out.vrules.push((r.cx(), r.y0, r.y1));
            } else if stroked && w >= 6.0 && h >= 6.0 && path.segments().len() <= 6 {
                // A stroked rectangle (cell border): its four edges are rules.
                self.out.hrules.push((r.y0, r.x0, r.x1));
                self.out.hrules.push((r.y1, r.x0, r.x1));
                self.out.vrules.push((r.x0, r.y0, r.y1));
                self.out.vrules.push((r.x1, r.y0, r.y1));
            } else if !(w > self.out.w * 0.9 && h > self.out.h * 0.9) {
                self.out.vector_objects += 1;
            }
        }
    }
}

/// Extract characters, images and ruling lines of one page (0-based).
pub fn extract_page(doc: &PdfDocument<'_>, index: i32, want_images: bool) -> Result<PageData> {
    let page = doc.pages().get(index)?;
    let g = geom(&page);
    let (w, h) = g.display_size();
    let mut out = PageData { w, h, ..Default::default() };
    let text = page.text()?;
    for (i, c) in text.chars().iter().enumerate() {
        let Some(ch) = c.unicode_char() else { continue };
        if ch == '\0' || ch == '\u{fffe}' || ch == '\u{feff}' {
            continue;
        }
        let space = ch.is_whitespace() || c.is_generated().unwrap_or(false);
        if ch.is_control() && !space {
            continue;
        }
        let angle = c.angle_degrees().unwrap_or(0.0).rem_euclid(360.0);
        let rotated = angle > 1.0 && angle < 359.0;
        if !space && rotated && (angle - g.rotate as f32).abs() > 1.0 {
            out.rotated_chars += 1;
            continue;
        }
        if matches!(c.render_mode(), Ok(PdfPageTextRenderMode::Invisible)) && !space {
            out.invisible_chars += 1;
        }
        let Ok(b) = c.loose_bounds() else { continue };
        let r = to_display(&g, &b);
        let font = c.font_name();
        let bold = matches!(
            c.font_weight(),
            Some(PdfFontWeight::Weight600 | PdfFontWeight::Weight700Bold | PdfFontWeight::Weight800 | PdfFontWeight::Weight900)
        ) || c.font_is_bold_reenforced()
            || font.to_ascii_lowercase().contains("bold");
        let italic = c.font_is_italic() || font.to_ascii_lowercase().contains("italic") || font.to_ascii_lowercase().contains("oblique");
        let color = c.fill_color().map(|k| [k.red(), k.green(), k.blue()]).unwrap_or([0, 0, 0]);
        out.chars.push(RChar { ch, r, size: c.scaled_font_size().value.max(1.0), bold, italic, font, color, idx: i, space });
    }
    let mut walk = Walk { g: &g, doc, want_images, out: &mut out };
    for o in page.objects().iter() {
        walk.object(&o, 0);
    }
    Ok(out)
}

/// Render a page with every top-level text object removed (in memory only): the
/// "background" of an editable slide, over which real text boxes are placed.
pub fn render_background(doc: &PdfDocument<'_>, index: i32, dpi: f32) -> Result<DynamicImage> {
    let mut page = doc.pages().get(index)?;
    let n = page.objects().len();
    for i in (0..n).rev() {
        let is_text = page.objects().get(i).map(|o| o.object_type() == PdfPageObjectType::Text).unwrap_or(false);
        if is_text {
            let _ = page.objects_mut().remove_object_at_index(i);
        }
    }
    let (w, h) = (page.width().value, page.height().value);
    let px = |v: f32| ((v / 72.0) * dpi).round().max(1.0) as Pixels;
    let cfg = PdfRenderConfig::new().set_target_size(px(w), px(h)).set_clear_color(PdfColor::WHITE).render_form_data(true);
    let bmp = page.render_with_config(&cfg)?;
    Ok(bmp.as_image()?)
}
