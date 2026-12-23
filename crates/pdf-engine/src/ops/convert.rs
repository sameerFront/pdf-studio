//! Conversions: images -> PDF (printpdf), text -> PDF (lopdf + shaping), PDF -> images
//! and text (PDFium), embedded image extraction (lopdf, original streams when safe).

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{DynamicImage, GenericImageView, ImageDecoder, ImageFormat};
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::organize::PageSize;
use crate::ops::OpOutput;
use crate::qpdf::Secret;
use crate::text_layout::{self, Align, FontEmbedder};

pub const MAX_IMAGE_DIMENSION: u32 = 30_000;
pub const MAX_IMAGE_PIXELS: u64 = 200_000_000;

fn limits() -> image::Limits {
    let mut l = image::Limits::default();
    l.max_image_width = Some(MAX_IMAGE_DIMENSION);
    l.max_image_height = Some(MAX_IMAGE_DIMENSION);
    l.max_alloc = Some(1024 * 1024 * 1024);
    l
}

/// Count TIFF image file directories (frames) by walking the IFD chain.
pub fn tiff_frame_count(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 8 {
        return None;
    }
    let le = match &bytes[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let r16 = |o: usize| -> Option<u16> {
        let b = bytes.get(o..o + 2)?;
        Some(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let r32 = |o: usize| -> Option<u32> {
        let b = bytes.get(o..o + 4)?;
        Some(if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
    };
    if r16(2)? != 42 {
        return None; // BigTIFF and others: let the decoder decide
    }
    let mut off = r32(4)? as usize;
    let mut n = 0;
    while off != 0 && n < 10_000 {
        let entries = r16(off)? as usize;
        n += 1;
        off = r32(off + 2 + entries * 12)? as usize;
    }
    Some(n)
}

/// Decode an image honouring EXIF orientation, with resource limits.
pub fn decode_image(bytes: &[u8]) -> Result<DynamicImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    match reader.format() {
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Tiff | ImageFormat::Bmp | ImageFormat::Gif) => {}
        _ => return Err(EngineError::UnsupportedFormat("supported images: JPG, PNG, WEBP, TIFF, BMP, GIF".into())),
    }
    if reader.format() == Some(ImageFormat::Tiff) && tiff_frame_count(bytes).unwrap_or(1) > 1 {
        return Err(EngineError::UnsupportedFormat("multi-page TIFF files are not supported; save each frame as its own image".into()));
    }
    reader.limits(limits());
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    if w as u64 * h as u64 > MAX_IMAGE_PIXELS {
        return Err(EngineError::ResourceLimit(format!("image is {w}x{h} pixels; the limit is {MAX_IMAGE_PIXELS} pixels")));
    }
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    Ok(img)
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Orientation {
    Auto,
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FitMode {
    /// Whole image visible, aspect preserved.
    Contain,
    /// Page filled, aspect preserved, overflow clipped.
    Cover,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ImagePageSize {
    /// Page equals the image size at 96 DPI (plus margins).
    Image,
    A4,
    Letter,
    Custom {
        width_pt: f32,
        height_pt: f32,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImagesToPdfOptions {
    pub page_size: ImagePageSize,
    pub orientation: Orientation,
    pub margin_pt: f32,
    pub fit: FitMode,
}

/// Images -> PDF using printpdf. Transparent pixels are composited on white
/// (documented alpha policy), so the result prints the same in every reader.
pub fn images_to_pdf(images: &[PathBuf], o: &ImagesToPdfOptions, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    use printpdf::{Mm, Op, PdfDocument, PdfPage, PdfSaveOptions, Pt, RawImage, XObjectTransform};
    if images.is_empty() {
        return Err(EngineError::InvalidInput("select at least one image".into()));
    }
    if !(0.0..=200.0).contains(&o.margin_pt) {
        return Err(EngineError::InvalidInput("margin must be between 0 and 200 pt".into()));
    }
    let mut doc = PdfDocument::new("Images");
    let mut pages = Vec::new();
    for (i, p) in images.iter().enumerate() {
        ctx.check_cancelled()?;
        let bytes = std::fs::read(p)?;
        let img = decode_image(&bytes)?;
        let (iw, ih) = img.dimensions();
        // composite on white
        let rgba = img.to_rgba8();
        let mut rgb = image::RgbImage::new(iw, ih);
        for (x, y, px) in rgba.enumerate_pixels() {
            let a = px.0[3] as u32;
            let blend = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            rgb.put_pixel(x, y, image::Rgb([blend(px.0[0]), blend(px.0[1]), blend(px.0[2])]));
        }
        let img_w_pt = iw as f32 * 72.0 / 96.0;
        let img_h_pt = ih as f32 * 72.0 / 96.0;
        let (mut pw, mut ph) = match o.page_size {
            ImagePageSize::Image => (img_w_pt + 2.0 * o.margin_pt, img_h_pt + 2.0 * o.margin_pt),
            ImagePageSize::A4 => (PageSize::A4.width_pt, PageSize::A4.height_pt),
            ImagePageSize::Letter => (PageSize::LETTER.width_pt, PageSize::LETTER.height_pt),
            ImagePageSize::Custom { width_pt, height_pt } => {
                PageSize { width_pt, height_pt }.validate()?;
                (width_pt, height_pt)
            }
        };
        if !matches!(o.page_size, ImagePageSize::Image) {
            let landscape = match o.orientation {
                Orientation::Auto => iw > ih,
                Orientation::Landscape => true,
                Orientation::Portrait => false,
            };
            if landscape != (pw > ph) {
                std::mem::swap(&mut pw, &mut ph);
            }
        }
        let (aw, ah) = (pw - 2.0 * o.margin_pt, ph - 2.0 * o.margin_pt);
        if aw <= 1.0 || ah <= 1.0 {
            return Err(EngineError::InvalidInput("margins leave no room for the image".into()));
        }
        let (sx, sy) = (aw / iw as f32, ah / ih as f32);
        let scale = match o.fit {
            FitMode::Contain => sx.min(sy),
            FitMode::Cover => sx.max(sy),
        };
        let (dw, dh) = (iw as f32 * scale, ih as f32 * scale);
        let (tx, ty) = (o.margin_pt + (aw - dw) / 2.0, o.margin_pt + (ah - dh) / 2.0);
        let raw = RawImage::from_dynamic_image(DynamicImage::ImageRgb8(rgb)).map_err(|e| EngineError::failed("printpdf", e))?;
        let id = doc.add_image(&raw);
        // Cover mode overflow is clipped afterwards (see below).
        let ops = vec![Op::UseXobject {
            id,
            transform: XObjectTransform {
                translate_x: Some(Pt(tx)),
                translate_y: Some(Pt(ty)),
                scale_x: Some(scale),
                scale_y: Some(scale),
                dpi: Some(72.0),
                ..Default::default()
            },
        }];
        pages.push(PdfPage::new(Mm::from(Pt(pw)), Mm::from(Pt(ph)), ops));
        ctx.progress(i as u64 + 1, images.len() as u64);
    }
    let n = pages.len() as u32;
    let mut warnings = Vec::new();
    let bytes = doc.with_pages(pages).save(&PdfSaveOptions { image_optimization: None, ..Default::default() }, &mut warnings);
    // printpdf cannot clip; for Cover mode crop the overflow with a CropBox-free clip by
    // post-processing with lopdf.
    let mut out_doc = Document::load_mem(&bytes)?;
    if o.fit == FitMode::Cover {
        for (_, pid) in out_doc.get_pages() {
            let g = crate::ops::overlay::page_geom(&out_doc, pid)?;
            let clip =
                format!("{} {} {} {} re W n\n", o.margin_pt, o.margin_pt, g.media[2] - 2.0 * o.margin_pt, g.media[3] - 2.0 * o.margin_pt);
            prepend_content(&mut out_doc, pid, clip.into_bytes())?;
        }
    }
    out_doc.save(out).map_err(|e| EngineError::failed("lopdf", e))?;
    Ok(OpOutput::single(out, vec![], n))
}

fn prepend_content(doc: &mut Document, page_id: ObjectId, bytes: Vec<u8>) -> Result<()> {
    let id = doc.add_object(Stream::new(dictionary! {}, bytes));
    let existing = doc.get_page_contents(page_id);
    let mut arr = vec![Object::Reference(id)];
    arr.extend(existing.into_iter().map(Object::Reference));
    doc.get_dictionary_mut(page_id)?.set("Contents", Object::Array(arr));
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextToPdfOptions {
    pub page_width_pt: f32,
    pub page_height_pt: f32,
    pub margin_pt: f32,
    pub font_size: f32,
    #[serde(default = "default_line_spacing")]
    pub line_spacing: f32,
}

fn default_line_spacing() -> f32 {
    1.3
}

pub const MAX_TEXT_BYTES: u64 = 20 * 1024 * 1024;

/// UTF-8 text -> PDF with wrapping, pagination, Arabic shaping and RTL alignment.
pub fn text_to_pdf(input: &Path, o: &TextToPdfOptions, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    if std::fs::metadata(input)?.len() > MAX_TEXT_BYTES {
        return Err(EngineError::ResourceLimit("text files larger than 20 MB are not supported".into()));
    }
    let raw = std::fs::read(input)?;
    let text = String::from_utf8(raw).map_err(|_| EngineError::UnsupportedFormat("the file is not valid UTF-8 text".into()))?;
    let text = text.trim_start_matches('\u{feff}');
    text_string_to_pdf(text, o, out, ctx)
}

pub fn text_string_to_pdf(text: &str, o: &TextToPdfOptions, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    PageSize { width_pt: o.page_width_pt, height_pt: o.page_height_pt }.validate()?;
    if !(4.0..=72.0).contains(&o.font_size) {
        return Err(EngineError::InvalidInput("font size must be between 4 and 72 pt".into()));
    }
    let usable_w = o.page_width_pt - 2.0 * o.margin_pt;
    let usable_h = o.page_height_pt - 2.0 * o.margin_pt;
    if usable_w < 72.0 || usable_h < 72.0 {
        return Err(EngineError::InvalidInput("margins are too large for the page".into()));
    }
    let (asc, _desc) = text_layout::line_metrics();
    let line_h = o.font_size * o.line_spacing.clamp(1.0, 3.0);
    let lines_per_page = ((usable_h - asc * o.font_size) / line_h).floor() as usize + 1;
    // Wrap per paragraph so each paragraph keeps its own base direction.
    let mut lines: Vec<(String, bool)> = Vec::new();
    for para in text.split('\n') {
        let para = para.trim_end_matches('\r');
        let rtl = text_layout::is_rtl_text(para);
        for l in text_layout::wrap(para, o.font_size, usable_w) {
            lines.push((l, rtl));
        }
        if lines.len() > 2_000_000 {
            return Err(EngineError::ResourceLimit("text is too long".into()));
        }
    }
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut fonts = FontEmbedder::new();
    let mut page_contents: Vec<String> = Vec::new();
    let chunks: Vec<&[(String, bool)]> = if lines.is_empty() { vec![&[]] } else { lines.chunks(lines_per_page.max(1)).collect() };
    for (pi, chunk) in chunks.iter().enumerate() {
        ctx.check_cancelled()?;
        let mut s = String::from("0 0 0 rg\n");
        for (li, (line, rtl)) in chunk.iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let shaped = text_layout::shape_line(line);
            fonts.record(&shaped);
            let y = o.page_height_pt - o.margin_pt - asc * o.font_size - li as f32 * line_h;
            let (x, align) = if *rtl { (o.page_width_pt - o.margin_pt, Align::Right) } else { (o.margin_pt, Align::Left) };
            s.push_str(&text_layout::draw_line_ops(&shaped, x, y, o.font_size, align));
        }
        page_contents.push(s);
        ctx.progress(pi as u64 + 1, chunks.len() as u64);
    }
    let font_refs = fonts.embed(&mut doc)?;
    let mut font_dict = lopdf::Dictionary::new();
    for (name, id) in &font_refs {
        font_dict.set(name.as_bytes().to_vec(), Object::Reference(*id));
    }
    let res_id = doc.add_object(dictionary! { "Font" => font_dict });
    let mut kids = Vec::new();
    for c in page_contents {
        let mut st = Stream::new(dictionary! {}, c.into_bytes());
        let _ = st.compress();
        let cid = doc.add_object(st);
        let pid = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), o.page_width_pt.into(), o.page_height_pt.into()],
            "Resources" => res_id, "Contents" => cid,
        });
        kids.push(Object::Reference(pid));
    }
    let n = kids.len() as u32;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => n as i64 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    doc.save(out).map_err(|e| EngineError::failed("lopdf", e))?;
    Ok(OpOutput::single(out, vec![], n))
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RasterFormat {
    Png,
    Jpeg,
    Webp,
    Tiff,
}

impl RasterFormat {
    pub fn ext(&self) -> &'static str {
        match self {
            RasterFormat::Png => "png",
            RasterFormat::Jpeg => "jpg",
            RasterFormat::Webp => "webp",
            RasterFormat::Tiff => "tiff",
        }
    }
    pub fn image_format(&self) -> ImageFormat {
        match self {
            RasterFormat::Png => ImageFormat::Png,
            RasterFormat::Jpeg => ImageFormat::Jpeg,
            RasterFormat::Webp => ImageFormat::WebP,
            RasterFormat::Tiff => ImageFormat::Tiff,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfToImagesOptions {
    pub format: RasterFormat,
    pub dpi: f32,
    #[serde(default = "default_quality")]
    pub jpeg_quality: u8,
    #[serde(default)]
    pub transparent: bool,
    #[serde(default)]
    pub pages: String,
}

fn default_quality() -> u8 {
    90
}

pub fn encode_image(img: &DynamicImage, fmt: RasterFormat, quality: u8, transparent: bool, out: &Path) -> Result<()> {
    let f = std::fs::File::create(out)?;
    let mut w = std::io::BufWriter::new(f);
    match fmt {
        RasterFormat::Jpeg => {
            let rgb = flatten_white(img);
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, quality.clamp(1, 100));
            rgb.write_with_encoder(enc)?;
        }
        RasterFormat::Png | RasterFormat::Webp | RasterFormat::Tiff => {
            let img =
                if transparent { DynamicImage::ImageRgba8(img.to_rgba8()) } else { DynamicImage::ImageRgb8(flatten_white(img).to_rgb8()) };
            img.write_to(&mut w, fmt.image_format())?;
        }
    }
    use std::io::Write;
    w.flush()?;
    Ok(())
}

fn flatten_white(img: &DynamicImage) -> DynamicImage {
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut out = image::RgbImage::new(w, h);
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = p.0[3] as u32;
        let b = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
        out.put_pixel(x, y, image::Rgb([b(p.0[0]), b(p.0[1]), b(p.0[2])]));
    }
    DynamicImage::ImageRgb8(out)
}

pub fn pdf_to_images(
    input: &Path,
    password: Option<&Secret>,
    o: &PdfToImagesOptions,
    out_dir: &Path,
    base: &str,
    ctx: &JobContext,
) -> Result<OpOutput> {
    if o.transparent && o.format == RasterFormat::Jpeg {
        return Err(EngineError::InvalidInput("JPEG does not support transparency".into()));
    }
    crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        let count = crate::pdfium::page_count(&doc);
        let sel = crate::range::parse_page_set(&o.pages, count)?;
        let width = count.to_string().len();
        let mut files = Vec::new();
        for (i, n) in sel.iter().enumerate() {
            ctx.check_cancelled()?;
            let img = crate::pdfium::render_page(
                &doc,
                (*n - 1) as i32,
                crate::pdfium::RenderOptions { dpi: o.dpi, transparent: o.transparent, render_forms: true },
            )?;
            let path = out_dir.join(format!("{base}-{:0width$}.{}", n, o.format.ext(), width = width));
            encode_image(&img, o.format, o.jpeg_quality, o.transparent, &path)?;
            files.push((path, 0));
            ctx.progress(i as u64 + 1, sel.len() as u64);
        }
        Ok(OpOutput { files, warnings: vec![] })
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfToTextOptions {
    #[serde(default)]
    pub pages: String,
    /// Separator template between pages; `{n}` is replaced by the page number.
    #[serde(default = "default_separator")]
    pub separator: String,
}

fn default_separator() -> String {
    "\n\n----- Page {n} -----\n\n".to_string()
}

pub fn pdf_to_text(input: &Path, password: Option<&Secret>, o: &PdfToTextOptions, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let (text, warnings) = crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        let count = crate::pdfium::page_count(&doc);
        let sel = crate::range::parse_page_set(&o.pages, count)?;
        let mut s = String::new();
        let mut empty = Vec::new();
        for (i, n) in sel.iter().enumerate() {
            ctx.check_cancelled()?;
            let page = doc.pages().get((*n - 1) as i32)?;
            let t = crate::pdfium::page_text(&page)?;
            if t.trim().is_empty() {
                empty.push(*n);
            }
            if i > 0 || sel.len() > 1 {
                s.push_str(&o.separator.replace("{n}", &n.to_string()));
            }
            s.push_str(t.replace("\r\n", "\n").replace('\r', "\n").trim_end());
            ctx.progress(i as u64 + 1, sel.len() as u64);
        }
        s.push('\n');
        let mut w = Vec::new();
        if !empty.is_empty() {
            w.push(format!(
                "{} page(s) contain no extractable text ({}); they may be scanned images — use OCR",
                empty.len(),
                crate::range::to_qpdf_ranges(&empty)
            ));
        }
        Ok((s, w))
    })?;
    std::fs::write(out, text.as_bytes())?;
    Ok(OpOutput { files: vec![(out.to_path_buf(), 0)], warnings })
}

/// Collect image XObjects reachable from the selected pages (including nested forms).
fn page_images(doc: &Document, page_id: ObjectId, out: &mut Vec<ObjectId>) {
    fn walk(doc: &Document, res: &lopdf::Dictionary, out: &mut Vec<ObjectId>, depth: u32) {
        if depth > 8 {
            return;
        }
        let xo = match res.get(b"XObject").and_then(|o| doc.dereference(o).map(|(_, o)| o)) {
            Ok(Object::Dictionary(d)) => d.clone(),
            _ => return,
        };
        for (_, v) in xo.iter() {
            let Ok(id) = v.as_reference() else { continue };
            let Ok(Object::Stream(s)) = doc.get_object(id) else { continue };
            match s.dict.get(b"Subtype").and_then(|o| o.as_name()) {
                Ok(b"Image") => {
                    if !out.contains(&id) {
                        out.push(id);
                    }
                }
                Ok(b"Form") => {
                    if let Ok(Object::Dictionary(r)) = s.dict.get(b"Resources").and_then(|o| doc.dereference(o).map(|(_, o)| o)) {
                        walk(doc, r, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
    if let Ok((Some(res), _)) = doc.get_page_resources(page_id) {
        walk(doc, res, out, 0);
    } else if let Ok((None, ids)) = doc.get_page_resources(page_id) {
        for id in ids {
            if let Ok(d) = doc.get_dictionary(id) {
                walk(doc, d, out, 0);
            }
        }
    }
}

/// Extract embedded images. DCT (JPEG) and JPX streams are written unchanged; other
/// 8-bit Gray/RGB/CMYK (and Indexed RGB) images are decoded and written as PNG.
/// Soft masks are not merged (the base image is exported).
pub fn extract_images(
    input: &Path,
    password: Option<&Secret>,
    pages: &str,
    out_dir: &Path,
    base: &str,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let doc = crate::ops::info::load_lopdf(input, password)?;
    let all = doc.get_pages();
    let sel = crate::range::parse_page_set(pages, all.len() as u32)?;
    let mut ids = Vec::new();
    for n in &sel {
        page_images(&doc, all[n], &mut ids);
    }
    let mut files = Vec::new();
    let mut skipped = 0;
    for (i, id) in ids.iter().enumerate() {
        ctx.check_cancelled()?;
        let Ok(Object::Stream(s)) = doc.get_object(*id) else { continue };
        let filters: Vec<Vec<u8>> = s.filters().map(|f| f.into_iter().map(|x| x.to_vec()).collect()).unwrap_or_default();
        let stem = out_dir.join(format!("{base}-image-{:03}", i + 1));
        let res = if filters.len() == 1 && filters[0] == b"DCTDecode" {
            let p = stem.with_extension("jpg");
            std::fs::write(&p, &s.content).map(|_| Some(p)).map_err(EngineError::from)
        } else if filters.len() == 1 && filters[0] == b"JPXDecode" {
            let p = stem.with_extension("jp2");
            std::fs::write(&p, &s.content).map(|_| Some(p)).map_err(EngineError::from)
        } else {
            decode_raw_image(&doc, s).and_then(|img| match img {
                Some(img) => {
                    let p = stem.with_extension("png");
                    img.save_with_format(&p, ImageFormat::Png)?;
                    Ok(Some(p))
                }
                None => Ok(None),
            })
        };
        match res {
            Ok(Some(p)) => files.push((p, 0)),
            Ok(None) | Err(_) => skipped += 1,
        }
        ctx.progress(i as u64 + 1, ids.len() as u64);
    }
    let mut warnings = Vec::new();
    if skipped > 0 {
        warnings.push(format!(
            "{skipped} image(s) use an encoding that cannot be exported losslessly (e.g. JBIG2, CCITT, 16-bit) and were skipped"
        ));
    }
    if files.is_empty() && skipped == 0 {
        warnings.push("no embedded images were found on the selected pages".into());
    }
    Ok(OpOutput { files, warnings })
}

fn decode_raw_image(doc: &Document, s: &Stream) -> Result<Option<DynamicImage>> {
    let d = &s.dict;
    let geti = |k: &[u8]| d.get(k).ok().and_then(|o| o.as_i64().ok());
    let (Some(w), Some(h)) = (geti(b"Width"), geti(b"Height")) else { return Ok(None) };
    if w <= 0 || h <= 0 || (w * h) as u64 > MAX_IMAGE_PIXELS {
        return Ok(None);
    }
    let bpc = geti(b"BitsPerComponent").unwrap_or(8);
    let data = match s.decompressed_content_with_limit(512 * 1024 * 1024) {
        Ok(v) => v,
        Err(_) if s.filters().map(|f| f.is_empty()).unwrap_or(true) => s.content.clone(),
        Err(_) => return Ok(None),
    };
    let cs = d.get(b"ColorSpace").ok().and_then(|o| doc.dereference(o).ok()).map(|(_, o)| o.clone());
    let (w, h) = (w as u32, h as u32);
    let comps = |cs: &Object| -> Option<(u32, bool)> {
        match cs {
            Object::Name(n) if n == b"DeviceGray" || n == b"CalGray" => Some((1, false)),
            Object::Name(n) if n == b"DeviceRGB" || n == b"CalRGB" => Some((3, false)),
            Object::Name(n) if n == b"DeviceCMYK" => Some((4, false)),
            Object::Array(a) if a.first().and_then(|o| o.as_name().ok()) == Some(b"ICCBased") => {
                let n = a
                    .get(1)
                    .and_then(|o| o.as_reference().ok())
                    .and_then(|r| doc.get_object(r).ok())
                    .and_then(|o| o.as_stream().ok())
                    .and_then(|s| s.dict.get(b"N").ok())
                    .and_then(|o| o.as_i64().ok())?;
                Some((n as u32, false))
            }
            Object::Array(a) if a.first().and_then(|o| o.as_name().ok()) == Some(b"Indexed") => Some((1, true)),
            _ => None,
        }
    };
    let Some(cs) = cs else { return Ok(None) };
    let Some((n, indexed)) = comps(&cs) else { return Ok(None) };
    if indexed {
        if bpc != 8 {
            return Ok(None);
        }
        let Object::Array(a) = &cs else { return Ok(None) };
        let base = a.get(1).and_then(|o| doc.dereference(o).ok()).map(|(_, o)| o.clone());
        let base_n = base.as_ref().and_then(comps).map(|c| c.0).unwrap_or(0);
        if base_n != 3 {
            return Ok(None);
        }
        let lookup = match a.get(3).and_then(|o| doc.dereference(o).ok()).map(|(_, o)| o) {
            Some(Object::String(b, _)) => b.clone(),
            Some(Object::Stream(st)) => st.decompressed_content().unwrap_or_else(|_| st.content.clone()),
            _ => return Ok(None),
        };
        let mut img = image::RgbImage::new(w, h);
        for (i, px) in img.pixels_mut().enumerate() {
            let idx = *data.get(i).unwrap_or(&0) as usize * 3;
            *px = image::Rgb([*lookup.get(idx).unwrap_or(&0), *lookup.get(idx + 1).unwrap_or(&0), *lookup.get(idx + 2).unwrap_or(&0)]);
        }
        return Ok(Some(DynamicImage::ImageRgb8(img)));
    }
    if bpc == 1 && n == 1 {
        let row = w.div_ceil(8) as usize;
        if data.len() < row * h as usize {
            return Ok(None);
        }
        let img = image::GrayImage::from_fn(w, h, |x, y| {
            let byte = data[y as usize * row + (x / 8) as usize];
            let bit = (byte >> (7 - (x % 8))) & 1;
            image::Luma([if bit == 1 { 255 } else { 0 }])
        });
        return Ok(Some(DynamicImage::ImageLuma8(img)));
    }
    if bpc != 8 {
        return Ok(None);
    }
    let need = (w * h * n) as usize;
    if data.len() < need {
        return Ok(None);
    }
    let data = &data[..need];
    Ok(match n {
        1 => image::GrayImage::from_raw(w, h, data.to_vec()).map(DynamicImage::ImageLuma8),
        3 => image::RgbImage::from_raw(w, h, data.to_vec()).map(DynamicImage::ImageRgb8),
        4 => {
            let rgb: Vec<u8> = data
                .chunks(4)
                .flat_map(|c| {
                    let k = c[3] as f32 / 255.0;
                    let f = |v: u8| ((1.0 - v as f32 / 255.0) * (1.0 - k) * 255.0).round() as u8;
                    [f(c[0]), f(c[1]), f(c[2])]
                })
                .collect();
            image::RgbImage::from_raw(w, h, rgb).map(DynamicImage::ImageRgb8)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_tiff_frames() {
        let img = DynamicImage::ImageRgb8(crate::fixtures::quadrant_image(8, 8));
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImageFormat::Tiff).unwrap();
        assert_eq!(tiff_frame_count(buf.get_ref()), Some(1));
        assert_eq!(tiff_frame_count(b"not a tiff"), None);
    }
}
