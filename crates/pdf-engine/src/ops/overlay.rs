//! Vector overlays on existing pages and the edit tools built on them:
//! edit-pdf objects, watermark, page numbers, header/footer, visual signature, crop.
//!
//! Canonical editor coordinate system ("display space"): points, origin at the top-left
//! corner of the page *as displayed* (CropBox, after /Rotate), x to the right, y down.
//! [`PageGeom::display_matrix`] maps display-up space (y up) to PDF user space for each of
//! the four right-angle rotations; round-trips are unit tested.
//! Existing page content is never rasterized: it is wrapped in `q … Q` and the overlay is
//! appended as a separate content stream.

use std::collections::BTreeMap;
use std::path::Path;

use image::GenericImageView;
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use serde::Deserialize;

use crate::error::{EngineError, Result};
use crate::ops::info::encode_pdf_string;
use crate::text_layout::{self, fmt, Align, FontEmbedder};

/// Maximum decoded pixels for an image placed on a page.
pub const MAX_OVERLAY_IMAGE_PIXELS: u64 = 40_000_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageGeom {
    pub media: [f32; 4],
    pub crop: [f32; 4],
    pub rotate: i32,
}

impl PageGeom {
    pub fn crop_w(&self) -> f32 {
        self.crop[2] - self.crop[0]
    }
    pub fn crop_h(&self) -> f32 {
        self.crop[3] - self.crop[1]
    }
    /// Displayed (width, height).
    pub fn display_size(&self) -> (f32, f32) {
        if self.rotate % 180 == 0 {
            (self.crop_w(), self.crop_h())
        } else {
            (self.crop_h(), self.crop_w())
        }
    }
    /// Matrix [a b c d e f] mapping display-up coordinates to user space.
    pub fn display_matrix(&self) -> [f32; 6] {
        let [llx, lly, _, _] = self.crop;
        let (w, h) = (self.crop_w(), self.crop_h());
        match self.rotate.rem_euclid(360) {
            90 => [0.0, 1.0, -1.0, 0.0, llx + w, lly],
            180 => [-1.0, 0.0, 0.0, -1.0, llx + w, lly + h],
            270 => [0.0, -1.0, 1.0, 0.0, llx, lly + h],
            _ => [1.0, 0.0, 0.0, 1.0, llx, lly],
        }
    }
    /// Display (y-down) point to user space.
    pub fn display_to_user(&self, x: f32, y: f32) -> (f32, f32) {
        let (_, dh) = self.display_size();
        let (dx, dy) = (x, dh - y);
        let m = self.display_matrix();
        (m[0] * dx + m[2] * dy + m[4], m[1] * dx + m[3] * dy + m[5])
    }
    /// User-space point to display (y-down).
    pub fn user_to_display(&self, ux: f32, uy: f32) -> (f32, f32) {
        let m = self.display_matrix();
        // inverse of an orthonormal rotation + translation
        let (tx, ty) = (ux - m[4], uy - m[5]);
        let dx = m[0] * tx + m[1] * ty;
        let dy = m[2] * tx + m[3] * ty;
        let (_, dh) = self.display_size();
        (dx, dh - dy)
    }
    /// Display rectangle to user-space rectangle [llx lly urx ury].
    pub fn display_rect_to_user(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        let pts = [
            self.display_to_user(x, y),
            self.display_to_user(x + w, y),
            self.display_to_user(x, y + h),
            self.display_to_user(x + w, y + h),
        ];
        let xs = pts.iter().map(|p| p.0);
        let ys = pts.iter().map(|p| p.1);
        [xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max)]
    }
}

fn num(o: &Object) -> Option<f32> {
    match o {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r),
        _ => None,
    }
}

fn inherited<'a>(doc: &'a Document, page_id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut cur = doc.get_dictionary(page_id).ok()?;
    for _ in 0..32 {
        if let Ok(v) = cur.get(key) {
            return doc.dereference(v).ok().map(|(_, o)| o);
        }
        let parent = cur.get(b"Parent").ok()?.as_reference().ok()?;
        cur = doc.get_dictionary(parent).ok()?;
    }
    None
}

fn rect_of(doc: &Document, o: &Object) -> Option<[f32; 4]> {
    let arr = o.as_array().ok()?;
    if arr.len() != 4 {
        return None;
    }
    let v: Vec<f32> = arr.iter().filter_map(|x| doc.dereference(x).ok().and_then(|(_, o)| num(o))).collect();
    if v.len() != 4 {
        return None;
    }
    Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

pub fn page_geom(doc: &Document, page_id: ObjectId) -> Result<PageGeom> {
    let media = inherited(doc, page_id, b"MediaBox").and_then(|o| rect_of(doc, o)).unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let crop = inherited(doc, page_id, b"CropBox").and_then(|o| rect_of(doc, o)).unwrap_or(media);
    // CropBox is clipped to the MediaBox.
    let crop = [crop[0].max(media[0]), crop[1].max(media[1]), crop[2].min(media[2]), crop[3].min(media[3])];
    let rotate = inherited(doc, page_id, b"Rotate").and_then(num).map(|r| r as i32).unwrap_or(0).rem_euclid(360);
    let rotate = (rotate / 90) * 90;
    Ok(PageGeom { media, crop, rotate })
}

/// Make the page's /Resources a direct dictionary owned by the page (copying inherited or
/// shared dictionaries), so additions do not leak to other pages.
pub(crate) fn own_resources(doc: &mut Document, page_id: ObjectId) -> Result<()> {
    let res = inherited(doc, page_id, b"Resources").and_then(|o| o.as_dict().ok().cloned()).unwrap_or_default();
    let mut res = res;
    for key in [b"Font".as_slice(), b"XObject", b"ExtGState"] {
        if let Ok(Object::Reference(r)) = res.get(key) {
            let d = doc.get_dictionary(*r).cloned().unwrap_or_default();
            res.set(key, Object::Dictionary(d));
        }
    }
    doc.get_dictionary_mut(page_id)?.set("Resources", Object::Dictionary(res));
    Ok(())
}

pub(crate) fn add_resource(doc: &mut Document, page_id: ObjectId, category: &[u8], name: &str, id: ObjectId) -> Result<()> {
    let page = doc.get_dictionary_mut(page_id)?;
    let res = page.get_mut(b"Resources")?.as_dict_mut()?;
    if !res.has(category) {
        res.set(category, Object::Dictionary(Dictionary::new()));
    }
    res.get_mut(category)?.as_dict_mut()?.set(name.as_bytes().to_vec(), Object::Reference(id));
    Ok(())
}

fn content_refs(doc: &Document, page_id: ObjectId) -> Vec<Object> {
    match doc.get_dictionary(page_id).ok().and_then(|p| p.get(b"Contents").ok()) {
        Some(Object::Reference(r)) => match doc.get_object(*r) {
            Ok(Object::Array(a)) => a.clone(),
            _ => vec![Object::Reference(*r)],
        },
        Some(Object::Array(a)) => a.clone(),
        _ => vec![],
    }
}

fn compressed_stream(bytes: Vec<u8>) -> Stream {
    let mut s = Stream::new(dictionary! {}, bytes);
    let _ = s.compress();
    s
}

/// Per-document builder that collects overlay content per page and writes it once.
pub struct OverlayWriter {
    fonts: FontEmbedder,
    pages: BTreeMap<ObjectId, PageOverlay>,
    gs_cache: BTreeMap<u32, ObjectId>,
    counter: u32,
}

#[derive(Default)]
struct PageOverlay {
    content: String,
    xobjects: Vec<(String, ObjectId)>,
    gstates: Vec<(String, ObjectId)>,
    annots: Vec<ObjectId>,
}

impl Default for OverlayWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl OverlayWriter {
    pub fn new() -> Self {
        OverlayWriter { fonts: FontEmbedder::new(), pages: BTreeMap::new(), gs_cache: BTreeMap::new(), counter: 0 }
    }

    fn page(&mut self, id: ObjectId) -> &mut PageOverlay {
        self.pages.entry(id).or_default()
    }

    fn gstate(&mut self, doc: &mut Document, page_id: ObjectId, opacity: f32) -> String {
        let key = (opacity.clamp(0.0, 1.0) * 1000.0).round() as u32;
        let id = *self.gs_cache.entry(key).or_insert_with(|| {
            doc.add_object(dictionary! { "Type" => "ExtGState", "ca" => key as f32 / 1000.0, "CA" => key as f32 / 1000.0 })
        });
        let name = format!("PSG{key}");
        let p = self.page(page_id);
        if !p.gstates.iter().any(|(n, _)| n == &name) {
            p.gstates.push((name.clone(), id));
        }
        name
    }

    /// Begin a display-space drawing block on a page: returns the `q … cm` prefix.
    fn begin(&self, geom: &PageGeom) -> String {
        let m = geom.display_matrix();
        format!("q {} {} {} {} {} {} cm\n", fmt(m[0]), fmt(m[1]), fmt(m[2]), fmt(m[3]), fmt(m[4]), fmt(m[5]))
    }

    /// Draw text whose top-left (display, y-down) is at (x, y), rotated `rotation_cw`
    /// degrees clockwise around that point. Multi-line text is supported.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        doc: &mut Document,
        page_id: ObjectId,
        geom: &PageGeom,
        x: f32,
        y: f32,
        text: &str,
        size: f32,
        color: [f32; 3],
        opacity: f32,
        rotation_cw: f32,
        align: Align,
        box_width: Option<f32>,
    ) -> Result<()> {
        validate_size(size)?;
        let (_, dh) = geom.display_size();
        let (asc, desc) = text_layout::line_metrics();
        let line_h = (asc - desc) * size * 1.15;
        let lines: Vec<String> = match box_width {
            Some(w) if w > 0.0 => text_layout::wrap(text, size, w),
            _ => text.split('\n').map(|s| s.trim_end_matches('\r').to_string()).collect(),
        };
        let gs = self.gstate(doc, page_id, opacity);
        let mut s = self.begin(geom);
        let (sin, cos) = (-rotation_cw.to_radians()).sin_cos();
        // translate to anchor, rotate (display-up space is y-up; clockwise == negative angle)
        s.push_str(&format!("1 0 0 1 {} {} cm {} {} {} {} 0 0 cm\n", fmt(x), fmt(dh - y), fmt(cos), fmt(sin), fmt(-sin), fmt(cos)));
        s.push_str(&format!("/{gs} gs {} {} {} rg\n", fmt(color[0]), fmt(color[1]), fmt(color[2])));
        for (i, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let shaped = text_layout::shape_line(line);
            self.fonts.record(&shaped);
            let baseline = -(asc * size) - i as f32 * line_h;
            let ax = match (align, box_width) {
                (Align::Left, _) => 0.0,
                (Align::Center, Some(w)) => w / 2.0,
                (Align::Right, Some(w)) => w,
                (_, None) => 0.0,
            };
            s.push_str(&text_layout::draw_line_ops(&shaped, ax, baseline, size, if box_width.is_some() { align } else { Align::Left }));
        }
        s.push_str("Q\n");
        self.page(page_id).content.push_str(&s);
        Ok(())
    }

    /// Write a word as invisible, selectable text filling the display rect [x, y, w, h].
    pub fn invisible_word(&mut self, page_id: ObjectId, geom: &PageGeom, r: [f32; 4], text: &str) {
        let shaped = text_layout::shape_line(text);
        if shaped.width <= 0.0 || r[2] <= 0.0 || r[3] <= 0.0 {
            return;
        }
        self.fonts.record(&shaped);
        let (_, dh) = geom.display_size();
        let (asc, desc) = text_layout::line_metrics();
        let size = r[3] / (asc - desc);
        let stretch = r[2] / (shaped.width * size);
        let mut s = self.begin(geom);
        s.push_str(&format!("{} 0 0 1 {} {} cm 3 Tr\n", fmt(stretch), fmt(r[0]), fmt(dh - r[1] - asc * size)));
        s.push_str(&text_layout::draw_line_ops(&shaped, 0.0, 0.0, size, Align::Left));
        s.push_str("Q\n");
        self.page(page_id).content.push_str(&s);
    }

    /// Draw a single text line centred on display point (cx, cy) rotated `angle_ccw` degrees
    /// counter-clockwise (watermark convention).
    #[allow(clippy::too_many_arguments)]
    pub fn centered_text(
        &mut self,
        doc: &mut Document,
        page_id: ObjectId,
        geom: &PageGeom,
        cx: f32,
        cy: f32,
        text: &str,
        size: f32,
        color: [f32; 3],
        opacity: f32,
        angle_ccw: f32,
    ) -> Result<()> {
        validate_size(size)?;
        let (_, dh) = geom.display_size();
        let (asc, desc) = text_layout::line_metrics();
        let shaped = text_layout::shape_line(text);
        self.fonts.record(&shaped);
        let gs = self.gstate(doc, page_id, opacity);
        let (sin, cos) = angle_ccw.to_radians().sin_cos();
        let mut s = self.begin(geom);
        s.push_str(&format!("1 0 0 1 {} {} cm {} {} {} {} 0 0 cm\n", fmt(cx), fmt(dh - cy), fmt(cos), fmt(sin), fmt(-sin), fmt(cos)));
        s.push_str(&format!("/{gs} gs {} {} {} rg\n", fmt(color[0]), fmt(color[1]), fmt(color[2])));
        let baseline = -((asc + desc) / 2.0) * size;
        s.push_str(&text_layout::draw_line_ops(&shaped, 0.0, baseline, size, Align::Center));
        s.push_str("Q\n");
        self.page(page_id).content.push_str(&s);
        Ok(())
    }

    /// Embed an image once and return its object id.
    pub fn embed_image(&mut self, doc: &mut Document, bytes: &[u8]) -> Result<(ObjectId, u32, u32)> {
        let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
        let (w, h) = reader.into_dimensions()?;
        if w as u64 * h as u64 > MAX_OVERLAY_IMAGE_PIXELS {
            return Err(EngineError::ResourceLimit("image is too large".into()));
        }
        let img = image::load_from_memory(bytes)?;
        Ok((embed_dynamic_image(doc, &img)?, w, h))
    }

    /// Place an embedded image in display rect (x, y, w, h) rotated clockwise around its centre.
    #[allow(clippy::too_many_arguments)]
    pub fn image(
        &mut self,
        doc: &mut Document,
        page_id: ObjectId,
        geom: &PageGeom,
        image_id: ObjectId,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        opacity: f32,
        rotation_cw: f32,
    ) -> Result<()> {
        if w <= 0.0 || h <= 0.0 {
            return Err(EngineError::InvalidInput("image size must be positive".into()));
        }
        self.counter += 1;
        let name = format!("PSI{}", self.counter);
        let gs = self.gstate(doc, page_id, opacity);
        let (_, dh) = geom.display_size();
        let (cx, cy) = (x + w / 2.0, dh - (y + h / 2.0));
        let (sin, cos) = (-rotation_cw.to_radians()).sin_cos();
        let mut s = self.begin(geom);
        s.push_str(&format!("1 0 0 1 {} {} cm {} {} {} {} 0 0 cm\n", fmt(cx), fmt(cy), fmt(cos), fmt(sin), fmt(-sin), fmt(cos)));
        s.push_str(&format!("/{gs} gs {} 0 0 {} {} {} cm /{name} Do Q\n", fmt(w), fmt(h), fmt(-w / 2.0), fmt(-h / 2.0)));
        self.page(page_id).xobjects.push((name, image_id));
        self.page(page_id).content.push_str(&s);
        Ok(())
    }

    /// Generic vector shape in display coordinates.
    #[allow(clippy::too_many_arguments)]
    pub fn shape(
        &mut self,
        doc: &mut Document,
        page_id: ObjectId,
        geom: &PageGeom,
        shape: &Shape,
        stroke: Option<[f32; 3]>,
        fill: Option<[f32; 3]>,
        stroke_width: f32,
        opacity: f32,
    ) -> Result<()> {
        if stroke.is_none() && fill.is_none() {
            return Err(EngineError::InvalidInput("a shape needs a stroke or a fill".into()));
        }
        let (_, dh) = geom.display_size();
        let gs = self.gstate(doc, page_id, opacity);
        let mut s = self.begin(geom);
        s.push_str(&format!("/{gs} gs 1 J 1 j {} w\n", fmt(stroke_width.clamp(0.1, 100.0))));
        if let Some(c) = stroke {
            s.push_str(&format!("{} {} {} RG\n", fmt(c[0]), fmt(c[1]), fmt(c[2])));
        }
        if let Some(c) = fill {
            s.push_str(&format!("{} {} {} rg\n", fmt(c[0]), fmt(c[1]), fmt(c[2])));
        }
        let p = |x: f32, y: f32| format!("{} {}", fmt(x), fmt(dh - y));
        match shape {
            Shape::Rect { x, y, width, height } => {
                s.push_str(&format!("{} {} {} {} re\n", fmt(*x), fmt(dh - y - height), fmt(*width), fmt(*height)));
            }
            Shape::Ellipse { x, y, width, height } => {
                let (rx, ry) = (width / 2.0, height / 2.0);
                let (cx, cy) = (x + rx, y + ry);
                let k = 0.552_284_8;
                s.push_str(&format!("{} m\n", p(cx + rx, cy)));
                s.push_str(&format!("{} {} {} c\n", p(cx + rx, cy + k * ry), p(cx + k * rx, cy + ry), p(cx, cy + ry)));
                s.push_str(&format!("{} {} {} c\n", p(cx - k * rx, cy + ry), p(cx - rx, cy + k * ry), p(cx - rx, cy)));
                s.push_str(&format!("{} {} {} c\n", p(cx - rx, cy - k * ry), p(cx - k * rx, cy - ry), p(cx, cy - ry)));
                s.push_str(&format!("{} {} {} c h\n", p(cx + k * rx, cy - ry), p(cx + rx, cy - k * ry), p(cx + rx, cy)));
            }
            Shape::Line { x1, y1, x2, y2 } => {
                s.push_str(&format!("{} m {} l\n", p(*x1, *y1), p(*x2, *y2)));
            }
            Shape::Ink { points } => {
                if points.len() < 2 {
                    return Err(EngineError::InvalidInput("a freehand stroke needs at least two points".into()));
                }
                s.push_str(&format!("{} m\n", p(points[0][0], points[0][1])));
                for pt in &points[1..] {
                    s.push_str(&format!("{} l\n", p(pt[0], pt[1])));
                }
            }
        }
        let open = matches!(shape, Shape::Line { .. } | Shape::Ink { .. });
        s.push_str(match (stroke.is_some(), fill.is_some() && !open) {
            (true, true) => "B\n",
            (true, false) => "S\n",
            (false, _) => "f\n",
        });
        s.push_str("Q\n");
        self.page(page_id).content.push_str(&s);
        Ok(())
    }

    /// Real /Highlight annotation (with appearance stream) over a display rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn highlight(
        &mut self,
        doc: &mut Document,
        page_id: ObjectId,
        geom: &PageGeom,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: [f32; 3],
        opacity: f32,
    ) -> Result<()> {
        let r = geom.display_rect_to_user(x, y, w, h);
        let tl = geom.display_to_user(x, y);
        let tr = geom.display_to_user(x + w, y);
        let bl = geom.display_to_user(x, y + h);
        let br = geom.display_to_user(x + w, y + h);
        let gs = doc.add_object(dictionary! { "Type" => "ExtGState", "BM" => "Multiply", "ca" => opacity, "CA" => opacity });
        let ap = format!(
            "q /G0 gs {} {} {} rg {} {} {} {} re f Q",
            fmt(color[0]),
            fmt(color[1]),
            fmt(color[2]),
            fmt(r[0]),
            fmt(r[1]),
            fmt(r[2] - r[0]),
            fmt(r[3] - r[1])
        );
        let ap_id = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "BBox" => vec![r[0].into(), r[1].into(), r[2].into(), r[3].into()],
                "Resources" => dictionary! { "ExtGState" => dictionary! { "G0" => gs } },
            },
            ap.into_bytes(),
        ));
        let quad: Vec<Object> = [tl, tr, bl, br].iter().flat_map(|p| [Object::Real(p.0), Object::Real(p.1)]).collect();
        let annot = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Highlight",
            "Rect" => vec![r[0].into(), r[1].into(), r[2].into(), r[3].into()],
            "QuadPoints" => quad,
            "C" => vec![color[0].into(), color[1].into(), color[2].into()],
            "CA" => opacity,
            "F" => 4,
            "P" => page_id,
            "AP" => dictionary! { "N" => ap_id },
        });
        self.page(page_id).annots.push(annot);
        Ok(())
    }

    /// Sticky-note comment (/Text annotation) at display point (x, y).
    #[allow(clippy::too_many_arguments)]
    pub fn note(
        &mut self,
        doc: &mut Document,
        page_id: ObjectId,
        geom: &PageGeom,
        x: f32,
        y: f32,
        text: &str,
        color: [f32; 3],
    ) -> Result<()> {
        let r = geom.display_rect_to_user(x, y, 20.0, 20.0);
        let ap = format!(
            "q {} {} {} rg 0 0 0 RG 0.5 w 0.5 0.5 19 19 re B 0 0 0 rg 4 13 m 16 13 l 4 9 m 16 9 l 4 5 m 12 5 l S Q",
            fmt(color[0]),
            fmt(color[1]),
            fmt(color[2])
        );
        let ap_id = doc.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 20.into(), 20.into()] },
            ap.into_bytes(),
        ));
        let annot = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Text",
            "Rect" => vec![r[0].into(), r[1].into(), (r[0] + 20.0).into(), (r[1] + 20.0).into()],
            "Contents" => encode_pdf_string(text),
            "Name" => "Comment",
            "C" => vec![color[0].into(), color[1].into(), color[2].into()],
            "F" => 4 | 8 | 16,
            "P" => page_id,
            "AP" => dictionary! { "N" => ap_id },
        });
        self.page(page_id).annots.push(annot);
        Ok(())
    }

    /// Write fonts, resources and content streams into the document.
    pub fn finish(mut self, doc: &mut Document) -> Result<()> {
        let fonts = self.fonts.embed(doc)?;
        let pages = std::mem::take(&mut self.pages);
        for (page_id, ov) in pages {
            own_resources(doc, page_id)?;
            if !ov.content.is_empty() {
                for (name, id) in &fonts {
                    add_resource(doc, page_id, b"Font", name, *id)?;
                }
                for (name, id) in &ov.xobjects {
                    add_resource(doc, page_id, b"XObject", name, *id)?;
                }
                for (name, id) in &ov.gstates {
                    add_resource(doc, page_id, b"ExtGState", name, *id)?;
                }
                let mut refs = content_refs(doc, page_id);
                let q_open = doc.add_object(Stream::new(dictionary! {}, b"q\n".to_vec()));
                let q_close = doc.add_object(Stream::new(dictionary! {}, b"\nQ\n".to_vec()));
                let overlay = doc.add_object(compressed_stream(ov.content.into_bytes()));
                refs.insert(0, Object::Reference(q_open));
                refs.push(Object::Reference(q_close));
                refs.push(Object::Reference(overlay));
                doc.get_dictionary_mut(page_id)?.set("Contents", Object::Array(refs));
            }
            if !ov.annots.is_empty() {
                let existing = {
                    let page = doc.get_dictionary(page_id)?;
                    match page.get(b"Annots") {
                        Ok(Object::Array(a)) => a.clone(),
                        Ok(Object::Reference(r)) => doc.get_object(*r).ok().and_then(|o| o.as_array().ok().cloned()).unwrap_or_default(),
                        _ => vec![],
                    }
                };
                let mut all = existing;
                all.extend(ov.annots.iter().map(|id| Object::Reference(*id)));
                doc.get_dictionary_mut(page_id)?.set("Annots", Object::Array(all));
            }
        }
        Ok(())
    }
}

fn validate_size(size: f32) -> Result<()> {
    if (1.0..=1000.0).contains(&size) {
        Ok(())
    } else {
        Err(EngineError::InvalidInput("font size must be between 1 and 1000 pt".into()))
    }
}

/// Embed an image as an XObject (Flate RGB + SMask when it has transparency).
pub fn embed_dynamic_image(doc: &mut Document, img: &image::DynamicImage) -> Result<ObjectId> {
    let (w, h) = img.dimensions();
    let rgba = img.to_rgba8();
    let has_alpha = rgba.pixels().any(|p| p.0[3] != 255);
    let rgb: Vec<u8> = rgba.pixels().flat_map(|p| [p.0[0], p.0[1], p.0[2]]).collect();
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image",
        "Width" => w as i64, "Height" => h as i64,
        "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
    };
    if has_alpha {
        let alpha: Vec<u8> = rgba.pixels().map(|p| p.0[3]).collect();
        let mut sm = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
                "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
            },
            alpha,
        );
        let _ = sm.compress();
        let sm_id = doc.add_object(sm);
        dict.set("SMask", sm_id);
    }
    let mut s = Stream::new(dict, rgb);
    s.compress().map_err(|e| EngineError::Internal(format!("image compression: {e}")))?;
    Ok(doc.add_object(s))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "shape", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Shape {
    Rect { x: f32, y: f32, width: f32, height: f32 },
    Ellipse { x: f32, y: f32, width: f32, height: f32 },
    Line { x1: f32, y1: f32, x2: f32, y2: f32 },
    Ink { points: Vec<[f32; 2]> },
}

/// Editor object (display coordinates, points). Images refer to an index in the
/// `images` byte list supplied alongside the items.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EditItem {
    Text {
        page: u32,
        x: f32,
        y: f32,
        text: String,
        size: f32,
        color: [f32; 3],
        #[serde(default = "one")]
        opacity: f32,
        #[serde(default)]
        rotation: f32,
        #[serde(default)]
        width: Option<f32>,
        #[serde(default)]
        align: Align,
    },
    Image {
        page: u32,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        image: usize,
        #[serde(default = "one")]
        opacity: f32,
        #[serde(default)]
        rotation: f32,
    },
    Shape {
        page: u32,
        #[serde(flatten)]
        shape: Shape,
        stroke: Option<[f32; 3]>,
        fill: Option<[f32; 3]>,
        #[serde(default = "one")]
        stroke_width: f32,
        #[serde(default = "one")]
        opacity: f32,
    },
    Highlight {
        page: u32,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [f32; 3],
        #[serde(default = "half")]
        opacity: f32,
    },
    Note {
        page: u32,
        x: f32,
        y: f32,
        text: String,
        color: [f32; 3],
    },
}

fn one() -> f32 {
    1.0
}
fn half() -> f32 {
    0.4
}

fn page_id_of(pages: &BTreeMap<u32, ObjectId>, n: u32) -> Result<ObjectId> {
    pages.get(&n).copied().ok_or_else(|| EngineError::InvalidPageRange(format!("page {n} does not exist")))
}

pub fn apply_edit_items(doc: &mut Document, items: &[EditItem], images: &[Vec<u8>]) -> Result<()> {
    let pages = doc.get_pages();
    let mut w = OverlayWriter::new();
    let mut image_ids: BTreeMap<usize, ObjectId> = BTreeMap::new();
    for item in items {
        match item {
            EditItem::Text { page, x, y, text, size, color, opacity, rotation, width, align } => {
                let pid = page_id_of(&pages, *page)?;
                let g = page_geom(doc, pid)?;
                w.text(doc, pid, &g, *x, *y, text, *size, *color, *opacity, *rotation, *align, *width)?;
            }
            EditItem::Image { page, x, y, width, height, image, opacity, rotation } => {
                let pid = page_id_of(&pages, *page)?;
                let g = page_geom(doc, pid)?;
                let id = match image_ids.get(image) {
                    Some(id) => *id,
                    None => {
                        let bytes = images.get(*image).ok_or_else(|| EngineError::InvalidInput("missing image".into()))?;
                        let (id, _, _) = w.embed_image(doc, bytes)?;
                        image_ids.insert(*image, id);
                        id
                    }
                };
                w.image(doc, pid, &g, id, *x, *y, *width, *height, *opacity, *rotation)?;
            }
            EditItem::Shape { page, shape, stroke, fill, stroke_width, opacity } => {
                let pid = page_id_of(&pages, *page)?;
                let g = page_geom(doc, pid)?;
                w.shape(doc, pid, &g, shape, *stroke, *fill, *stroke_width, *opacity)?;
            }
            EditItem::Highlight { page, x, y, width, height, color, opacity } => {
                let pid = page_id_of(&pages, *page)?;
                let g = page_geom(doc, pid)?;
                w.highlight(doc, pid, &g, *x, *y, *width, *height, *color, *opacity)?;
            }
            EditItem::Note { page, x, y, text, color } => {
                let pid = page_id_of(&pages, *page)?;
                let g = page_geom(doc, pid)?;
                w.note(doc, pid, &g, *x, *y, text, *color)?;
            }
        }
    }
    w.finish(doc)
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Placement {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Placement {
    /// Anchor point for content of size (w, h) on a display page with margin.
    fn anchor(&self, dw: f32, dh: f32, w: f32, h: f32, margin: f32) -> (f32, f32) {
        let x = match self {
            Placement::TopLeft | Placement::MiddleLeft | Placement::BottomLeft => margin,
            Placement::TopCenter | Placement::Center | Placement::BottomCenter => (dw - w) / 2.0,
            _ => dw - margin - w,
        };
        let y = match self {
            Placement::TopLeft | Placement::TopCenter | Placement::TopRight => margin,
            Placement::MiddleLeft | Placement::Center | Placement::MiddleRight => (dh - h) / 2.0,
            _ => dh - margin - h,
        };
        (x, y)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum WatermarkContent {
    Text {
        text: String,
        size: f32,
        color: [f32; 3],
    },
    /// Image bytes are supplied separately; `scale` is relative to page width.
    Image {
        scale: f32,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatermarkOptions {
    pub content: WatermarkContent,
    pub opacity: f32,
    /// Counter-clockwise degrees.
    pub angle: f32,
    pub placement: Placement,
    #[serde(default)]
    pub pages: String,
}

pub fn watermark(doc: &mut Document, opts: &WatermarkOptions, image: Option<&[u8]>) -> Result<()> {
    let pages = doc.get_pages();
    let sel = crate::range::parse_page_set(&opts.pages, pages.len() as u32)?;
    let mut w = OverlayWriter::new();
    let img = match (&opts.content, image) {
        (WatermarkContent::Image { .. }, Some(b)) => Some(w.embed_image(doc, b)?),
        (WatermarkContent::Image { .. }, None) => return Err(EngineError::InvalidInput("choose a watermark image".into())),
        _ => None,
    };
    for n in sel {
        let pid = page_id_of(&pages, n)?;
        let g = page_geom(doc, pid)?;
        let (dw, dh) = g.display_size();
        match &opts.content {
            WatermarkContent::Text { text, size, color } => {
                if text.trim().is_empty() {
                    return Err(EngineError::InvalidInput("watermark text is empty".into()));
                }
                let tw = text_layout::measure(text, *size);
                let (ax, ay) = opts.placement.anchor(dw, dh, tw, *size, 36.0);
                w.centered_text(doc, pid, &g, ax + tw / 2.0, ay + size / 2.0, text, *size, *color, opts.opacity, opts.angle)?;
            }
            WatermarkContent::Image { scale } => {
                let (id, iw, ih) = img.expect("image");
                let width = dw * scale.clamp(0.01, 1.0);
                let height = width * ih as f32 / iw as f32;
                let (ax, ay) = opts.placement.anchor(dw, dh, width, height, 36.0);
                w.image(doc, pid, &g, id, ax, ay, width, height, opts.opacity, -opts.angle)?;
            }
        }
    }
    w.finish(doc)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageNumberOptions {
    /// Format with `{n}` (number) and `{total}` placeholders, e.g. "Page {n} of {total}".
    pub format: String,
    pub start: i64,
    pub placement: Placement,
    pub margin: f32,
    pub size: f32,
    pub color: [f32; 3],
    #[serde(default)]
    pub pages: String,
}

pub fn page_numbers(doc: &mut Document, opts: &PageNumberOptions) -> Result<()> {
    if !opts.format.contains("{n}") {
        return Err(EngineError::InvalidInput("the format must contain {n}".into()));
    }
    let pages = doc.get_pages();
    let total = pages.len() as u32;
    let sel = crate::range::parse_page_set(&opts.pages, total)?;
    let count = sel.len() as i64;
    let mut w = OverlayWriter::new();
    for (i, n) in sel.iter().enumerate() {
        let pid = page_id_of(&pages, *n)?;
        let g = page_geom(doc, pid)?;
        let (dw, dh) = g.display_size();
        let label =
            opts.format.replace("{n}", &(opts.start + i as i64).to_string()).replace("{total}", &(opts.start + count - 1).to_string());
        let tw = text_layout::measure(&label, opts.size);
        let (x, y) = opts.placement.anchor(dw, dh, tw, opts.size, opts.margin);
        w.text(doc, pid, &g, x, y, &label, opts.size, opts.color, 1.0, 0.0, Align::Left, None)?;
    }
    w.finish(doc)
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HeaderFooterOptions {
    pub header_left: String,
    pub header_center: String,
    pub header_right: String,
    pub footer_left: String,
    pub footer_center: String,
    pub footer_right: String,
    pub margin: f32,
    pub size: f32,
    pub color: [f32; 3],
    #[serde(default)]
    pub pages: String,
    /// Substituted for {date}; supplied by the caller (local date).
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub file_name: String,
}

pub fn substitute(template: &str, n: u32, total: u32, date: &str, file: &str) -> String {
    template.replace("{page}", &n.to_string()).replace("{total}", &total.to_string()).replace("{date}", date).replace("{file}", file)
}

pub fn header_footer(doc: &mut Document, o: &HeaderFooterOptions) -> Result<()> {
    let pages = doc.get_pages();
    let total = pages.len() as u32;
    let sel = crate::range::parse_page_set(&o.pages, total)?;
    let slots = [
        (&o.header_left, Placement::TopLeft),
        (&o.header_center, Placement::TopCenter),
        (&o.header_right, Placement::TopRight),
        (&o.footer_left, Placement::BottomLeft),
        (&o.footer_center, Placement::BottomCenter),
        (&o.footer_right, Placement::BottomRight),
    ];
    if slots.iter().all(|(t, _)| t.trim().is_empty()) {
        return Err(EngineError::InvalidInput("enter text for at least one header or footer position".into()));
    }
    let mut w = OverlayWriter::new();
    for n in sel {
        let pid = page_id_of(&pages, n)?;
        let g = page_geom(doc, pid)?;
        let (dw, dh) = g.display_size();
        for (tpl, placement) in slots {
            if tpl.trim().is_empty() {
                continue;
            }
            let text = substitute(tpl, n, total, &o.date, &o.file_name);
            let tw = text_layout::measure(&text, o.size);
            let (x, y) = placement.anchor(dw, dh, tw, o.size, o.margin);
            w.text(doc, pid, &g, x, y, &text, o.size, o.color, 1.0, 0.0, Align::Left, None)?;
        }
    }
    w.finish(doc)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CropOptions {
    /// Display rectangle (points) on a reference page; `None` resets the crop.
    pub rect: Option<[f32; 4]>,
    #[serde(default)]
    pub pages: String,
}

/// Set (or reset) the CropBox. Cropping hides content; it does not remove it.
pub fn crop(doc: &mut Document, o: &CropOptions) -> Result<()> {
    let pages = doc.get_pages();
    let sel = crate::range::parse_page_set(&o.pages, pages.len() as u32)?;
    for n in sel {
        let pid = page_id_of(&pages, n)?;
        let g = page_geom(doc, pid)?;
        let page = doc.get_dictionary_mut(pid)?;
        match o.rect {
            None => {
                page.set("CropBox", vec![g.media[0].into(), g.media[1].into(), g.media[2].into(), g.media[3].into()]);
            }
            Some([x, y, w, h]) => {
                if w < 10.0 || h < 10.0 {
                    return Err(EngineError::InvalidInput("crop area is too small".into()));
                }
                let r = g.display_rect_to_user(x, y, w, h);
                let r = [r[0].max(g.crop[0]), r[1].max(g.crop[1]), r[2].min(g.crop[2]), r[3].min(g.crop[3])];
                if r[2] - r[0] < 10.0 || r[3] - r[1] < 10.0 {
                    return Err(EngineError::InvalidInput(format!("crop area is outside page {n}")));
                }
                page.set("CropBox", vec![r[0].into(), r[1].into(), r[2].into(), r[3].into()]);
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SignatureMark {
    /// Drawn or imported image (bytes supplied separately).
    Image,
    Typed {
        text: String,
        color: [f32; 3],
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualSignatureOptions {
    pub mark: SignatureMark,
    pub page: u32,
    /// Display rect [x, y, w, h].
    pub rect: [f32; 4],
}

/// Visual (non-cryptographic) signature: an image or typed name placed on a page.
pub fn visual_signature(doc: &mut Document, o: &VisualSignatureOptions, image: Option<&[u8]>) -> Result<()> {
    let pages = doc.get_pages();
    let pid = page_id_of(&pages, o.page)?;
    let g = page_geom(doc, pid)?;
    let [x, y, w, h] = o.rect;
    let mut wr = OverlayWriter::new();
    match &o.mark {
        SignatureMark::Image => {
            let bytes = image.ok_or_else(|| EngineError::InvalidInput("draw or import a signature first".into()))?;
            let (id, iw, ih) = wr.embed_image(doc, bytes)?;
            // fit inside the rect preserving aspect ratio
            let s = (w / iw as f32).min(h / ih as f32);
            let (fw, fh) = (iw as f32 * s, ih as f32 * s);
            wr.image(doc, pid, &g, id, x + (w - fw) / 2.0, y + (h - fh) / 2.0, fw, fh, 1.0, 0.0)?;
        }
        SignatureMark::Typed { text, color } => {
            if text.trim().is_empty() {
                return Err(EngineError::InvalidInput("type a name first".into()));
            }
            let base = text_layout::measure(text, 10.0).max(0.1);
            let size = (w / base * 10.0).min(h * 0.8).clamp(4.0, 300.0);
            wr.centered_text(doc, pid, &g, x + w / 2.0, y + h / 2.0, text, size, *color, 1.0, 0.0)?;
        }
    }
    wr.finish(doc)
}

/// Load a PDF for editing (decrypted in memory when a password is given).
pub fn load_for_edit(path: &Path, password: Option<&crate::qpdf::Secret>) -> Result<Document> {
    let mut doc = crate::ops::info::load_lopdf(path, password)?;
    if doc.is_encrypted() {
        // lopdf decrypts on load with the password; drop the encryption dictionary so the
        // saved copy is consistent (caller warns that protection is removed).
        doc.trailer.remove(b"Encrypt");
    }
    Ok(doc)
}

pub fn save(doc: &mut Document, out: &Path) -> Result<()> {
    doc.save(out).map_err(|e| EngineError::failed("lopdf", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geom(rot: i32) -> PageGeom {
        PageGeom { media: [0.0, 0.0, 600.0, 800.0], crop: [10.0, 20.0, 410.0, 720.0], rotate: rot }
    }

    #[test]
    fn display_mapping_round_trips_for_all_rotations() {
        for rot in [0, 90, 180, 270] {
            let g = geom(rot);
            let (dw, dh) = g.display_size();
            for (x, y) in [(0.0, 0.0), (dw, 0.0), (0.0, dh), (dw, dh), (123.0, 45.0)] {
                let (ux, uy) = g.display_to_user(x, y);
                assert!((9.99..=410.01).contains(&ux) && (19.99..=720.01).contains(&uy), "rot {rot}: ({ux},{uy}) outside crop");
                let (bx, by) = g.user_to_display(ux, uy);
                assert!((bx - x).abs() < 0.01 && (by - y).abs() < 0.01, "rot {rot}: ({x},{y}) -> ({bx},{by})");
            }
        }
    }

    #[test]
    fn display_corners_match_rotation_semantics() {
        // /Rotate 90 turns the page clockwise: the unrotated top-left (llx, ury) is shown
        // at the displayed top-right.
        let g = geom(90);
        let (dw, _) = g.display_size();
        let (ux, uy) = g.display_to_user(dw, 0.0);
        assert!((ux - 10.0).abs() < 0.01 && (uy - 720.0).abs() < 0.01);
        let g = geom(0);
        let (ux, uy) = g.display_to_user(0.0, 0.0);
        assert!((ux - 10.0).abs() < 0.01 && (uy - 720.0).abs() < 0.01);
        let g = geom(180);
        let (ux, uy) = g.display_to_user(0.0, 0.0);
        assert!((ux - 410.0).abs() < 0.01 && (uy - 20.0).abs() < 0.01);
        let g = geom(270);
        let (ux, uy) = g.display_to_user(0.0, 0.0);
        assert!((ux - 410.0).abs() < 0.01 && (uy - 720.0).abs() < 0.01, "got {ux},{uy}");
    }

    #[test]
    fn substitutes_variables() {
        assert_eq!(substitute("{page}/{total} {date} {file}", 2, 9, "2026-01-01", "a.pdf"), "2/9 2026-01-01 a.pdf");
    }
}
