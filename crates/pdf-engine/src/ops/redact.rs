//! Permanent redaction by destructive rasterized rebuild.
//!
//! Content-aware removal of text/vector objects is not yet proven safe, so this tool
//! renders every page to pixels, burns opaque redaction boxes into the pixels and builds a
//! brand-new PDF that contains only those images: no original text, fonts, vector
//! objects, metadata, attachments, outlines, forms, JavaScript or hidden layers survive.
//! The result is verified: PDFium text extraction must be empty and no search term may
//! appear in any (decompressed) stream of the output. Trade-off (shown to the user):
//! vector quality is lost, and without `keep_text` the output is not searchable.
//!
//! `keep_text` adds a *newly written* invisible text layer over the pictures, like OCR
//! does. It contains only words that do not touch a redaction box and that are really
//! visible on the page: text hidden behind a cover or in the background colour is dropped.

use std::path::Path;

use image::{Rgb, RgbImage};
use lopdf::{dictionary, Document, Object, Stream};
use pdfium_render::prelude::PdfSearchOptions;
use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::overlay::OverlayWriter;
use crate::ops::reconstruct::extract::extract_page;
use crate::ops::reconstruct::layout::{words_of, Word};
use crate::ops::OpOutput;
use crate::qpdf::Secret;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactArea {
    /// 1-based page.
    pub page: u32,
    /// Display coordinates (points, top-left origin).
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactOptions {
    #[serde(default)]
    pub areas: Vec<RedactArea>,
    /// Case-insensitive text to find and redact on every page.
    #[serde(default)]
    pub terms: Vec<String>,
    #[serde(default = "default_dpi")]
    pub dpi: f32,
    /// Keep the remaining visible text selectable (new invisible text layer).
    #[serde(default)]
    pub keep_text: bool,
}

fn default_dpi() -> f32 {
    200.0
}

pub fn redact(input: &Path, password: Option<&Secret>, o: &RedactOptions, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let terms: Vec<String> = o.terms.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    if o.areas.is_empty() && terms.is_empty() {
        return Err(EngineError::InvalidInput("mark at least one area or enter text to redact".into()));
    }
    if !(72.0..=400.0).contains(&o.dpi) {
        return Err(EngineError::InvalidInput("redaction resolution must be between 72 and 400 DPI".into()));
    }
    let geo_doc = crate::ops::info::load_lopdf(input, password)?;
    let geo_pages = geo_doc.get_pages();
    let scale = o.dpi / 72.0;
    let mut found_terms = 0usize;
    let pages: Vec<(RgbImage, f32, f32, Vec<Word>)> = crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        let n = crate::pdfium::page_count(&doc);
        for a in &o.areas {
            if a.page == 0 || a.page > n {
                return Err(EngineError::InvalidPageRange(format!("page {} does not exist", a.page)));
            }
        }
        let mut out = Vec::new();
        for i in 0..n {
            ctx.check_cancelled()?;
            let pid = *geo_pages.get(&(i + 1)).ok_or_else(|| EngineError::Internal("page mismatch".into()))?;
            let geom = crate::ops::overlay::page_geom(&geo_doc, pid)?;
            let (dw, dh) = geom.display_size();
            let mut rects: Vec<[f32; 4]> = o.areas.iter().filter(|a| a.page == i + 1).map(|a| [a.x, a.y, a.width, a.height]).collect();
            let page = doc.pages().get(i as i32)?;
            if !terms.is_empty() {
                let text = page.text()?;
                for t in &terms {
                    let search = text.search(t, &PdfSearchOptions::new().match_case(false))?;
                    while let Some(segs) = search.find_next() {
                        found_terms += 1;
                        for seg in segs.iter() {
                            let b = seg.bounds();
                            let corners = [
                                geom.user_to_display(b.left().value, b.top().value),
                                geom.user_to_display(b.right().value, b.bottom().value),
                                geom.user_to_display(b.left().value, b.bottom().value),
                                geom.user_to_display(b.right().value, b.top().value),
                            ];
                            let minx = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min);
                            let maxx = corners.iter().map(|c| c.0).fold(f32::MIN, f32::max);
                            let miny = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min);
                            let maxy = corners.iter().map(|c| c.1).fold(f32::MIN, f32::max);
                            // pad by 1.5pt to cover anti-aliasing and accents
                            rects.push([minx - 1.5, miny - 1.5, maxx - minx + 3.0, maxy - miny + 3.0]);
                        }
                    }
                }
            }
            let img = crate::pdfium::render_page(
                &doc,
                i as i32,
                crate::pdfium::RenderOptions { dpi: o.dpi, transparent: false, render_forms: true },
            )?;
            let mut rgb = img.to_rgb8();
            let words = if o.keep_text {
                let data = extract_page(&doc, i as i32, false)?;
                let touches =
                    |w: &Word| rects.iter().any(|r| w.r.x0 < r[0] + r[2] && w.r.x1 > r[0] && w.r.y0 < r[1] + r[3] && w.r.y1 > r[1]);
                words_of(&data).into_iter().filter(|w| !touches(w) && is_visible(&rgb, w, scale)).collect()
            } else {
                Vec::new()
            };
            for r in &rects {
                burn(&mut rgb, *r, scale);
            }
            out.push((rgb, dw, dh, words));
            ctx.progress(i as u64 + 1, n as u64 * 2);
        }
        Ok(out)
    })?;
    if !terms.is_empty() && found_terms == 0 && o.areas.is_empty() {
        return Err(EngineError::InvalidInput("none of the search terms were found in the document text".into()));
    }
    // Build a new document from images only.
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for (img, w, h, _) in &pages {
        let (iw, ih) = img.dimensions();
        let mut st = Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => iw as i64, "Height" => ih as i64, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8 },
            img.as_raw().clone(),
        );
        st.compress().map_err(|e| EngineError::Internal(e.to_string()))?;
        let im = doc.add_object(st);
        let content = format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q");
        let c = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), (*w).into(), (*h).into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => im } },
            "Contents" => c,
        });
        kids.push(Object::Reference(page));
    }
    let n = kids.len() as u32;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n as i64 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    if o.keep_text {
        let ids: Vec<_> = doc.get_pages().into_values().collect();
        let mut layer = OverlayWriter::new();
        for (id, (_, _, _, words)) in ids.into_iter().zip(&pages) {
            let geom = crate::ops::overlay::page_geom(&doc, id)?;
            for w in words {
                layer.invisible_word(id, &geom, [w.r.x0, w.r.y0, w.r.w(), w.r.h()], &w.text);
            }
        }
        layer.finish(&mut doc)?;
    }
    doc.save(out).map_err(|e| EngineError::failed("lopdf", e))?;
    verify_redacted(out, &terms, o.keep_text)?;
    ctx.progress(1, 1);
    Ok(OpOutput::single(
        out,
        vec![if o.keep_text {
            "Pages were converted to images with a new text layer for the words that were not redacted; links, forms, bookmarks and metadata were removed.".into()
        } else {
            "Redacted pages were converted to images: text is no longer selectable or searchable, and links, forms, bookmarks and metadata were removed.".into()
        }],
        n,
    ))
}

/// Whether the page picture shows anything at the word's place (before redaction).
fn is_visible(img: &RgbImage, w: &Word, scale: f32) -> bool {
    let (iw, ih) = img.dimensions();
    let px = |v: f32, max: u32| ((v * scale).max(0.0) as u32).min(max);
    let (mut lo, mut hi) = ([255u8; 3], [0u8; 3]);
    for y in px(w.r.y0, ih)..px(w.r.y1, ih) {
        for x in px(w.r.x0, iw)..px(w.r.x1, iw) {
            for (c, v) in img.get_pixel(x, y).0.into_iter().enumerate() {
                lo[c] = lo[c].min(v);
                hi[c] = hi[c].max(v);
            }
        }
    }
    (0..3).any(|c| hi[c].saturating_sub(lo[c]) >= 40)
}

fn burn(img: &mut RgbImage, r: [f32; 4], scale: f32) {
    let (w, h) = img.dimensions();
    let x0 = ((r[0] * scale).floor().max(0.0) as u32).min(w);
    let y0 = ((r[1] * scale).floor().max(0.0) as u32).min(h);
    let x1 = (((r[0] + r[2]) * scale).ceil().max(0.0) as u32).min(w);
    let y1 = (((r[1] + r[3]) * scale).ceil().max(0.0) as u32).min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, Rgb([0, 0, 0]));
        }
    }
}

/// Independent verification: no term can be extracted or found in any stream and, without
/// a new text layer, no text can be extracted at all.
pub fn verify_redacted(out: &Path, terms: &[String], text_layer: bool) -> Result<()> {
    let texts = crate::pdfium::extract_texts(out, None)?;
    let squash = |s: &str| s.to_lowercase().split_whitespace().collect::<String>();
    if terms.iter().any(|t| texts.iter().any(|page| squash(page).contains(&squash(t)))) {
        return Err(EngineError::OutputInvalid("a redaction term can still be extracted from the output".into()));
    }
    if !text_layer && texts.iter().any(|t| !t.trim().is_empty()) {
        return Err(EngineError::OutputInvalid("redacted output still contains extractable text".into()));
    }
    let doc = Document::load(out)?;
    let raw = std::fs::read(out)?;
    for t in terms {
        let needle = t.to_lowercase();
        let hay = String::from_utf8_lossy(&raw).to_lowercase();
        if hay.contains(&needle) {
            return Err(EngineError::OutputInvalid("a redaction term is still present in the file".into()));
        }
        for obj in doc.objects.values() {
            if let Object::Stream(s) = obj {
                if s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"Image".as_slice()) {
                    continue; // pixel data
                }
                let data = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
                if String::from_utf8_lossy(&data).to_lowercase().contains(&needle) {
                    return Err(EngineError::OutputInvalid("a redaction term is still present in a content stream".into()));
                }
            }
        }
    }
    if doc.trailer.has(b"Info") || doc.catalog().map(|c| c.has(b"Names") || c.has(b"Metadata") || c.has(b"AcroForm")).unwrap_or(true) {
        return Err(EngineError::OutputInvalid("redacted output carries document-level data".into()));
    }
    Ok(())
}
