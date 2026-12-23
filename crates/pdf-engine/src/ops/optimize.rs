//! Optimize & repair: lossless structural compression (QPDF), optional lossy image
//! recompression (lopdf + image-rs; no Ghostscript), structural repair, flattening.

use std::path::Path;

use image::GenericImageView;
use lopdf::{dictionary, Object, Stream};
use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::OpOutput;
use crate::qpdf::{Qpdf, Secret, Source};

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CompressionLevel {
    /// Structural only: content is unchanged.
    Lossless,
    /// Recompress images: ~200 DPI cap, JPEG quality 85.
    Balanced,
    /// ~150 DPI cap, JPEG quality 70.
    Strong,
    /// ~100 DPI cap, JPEG quality 55.
    Maximum,
}

impl CompressionLevel {
    fn params(&self) -> Option<(f32, u8)> {
        match self {
            CompressionLevel::Lossless => None,
            CompressionLevel::Balanced => Some((200.0, 85)),
            CompressionLevel::Strong => Some((150.0, 70)),
            CompressionLevel::Maximum => Some((100.0, 55)),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressionReport {
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub images_recompressed: u32,
}

/// Compress. Reports real sizes; warns when the result is not smaller.
pub fn compress(q: &Qpdf, src: &Source, level: CompressionLevel, out: &Path, ctx: &JobContext) -> Result<(OpOutput, CompressionReport)> {
    let input_bytes = std::fs::metadata(&src.path)?.len();
    let mut recompressed = 0;
    let mut warnings = Vec::new();
    let lossless_src = if let Some((dpi, quality)) = level.params() {
        let mut doc = crate::ops::overlay::load_for_edit(&src.path, src.password.as_ref())?;
        let max_side_pt = doc
            .get_pages()
            .values()
            .filter_map(|id| crate::ops::overlay::page_geom(&doc, *id).ok())
            .map(|g| g.media[2].max(g.media[3]))
            .fold(0.0f32, f32::max)
            .max(842.0);
        let max_px = (max_side_pt / 72.0 * dpi).round() as u32;
        let ids: Vec<_> = doc.objects.keys().copied().collect();
        for (i, id) in ids.iter().enumerate() {
            ctx.check_cancelled()?;
            if let Some(new) = recompress_image(&doc, *id, max_px, quality)? {
                doc.objects.insert(*id, Object::Stream(new));
                recompressed += 1;
            }
            if i % 64 == 0 {
                ctx.progress(i as u64, ids.len() as u64 * 2);
            }
        }
        let tmp = ctx.temp_path("lossy", "pdf");
        doc.save(&tmp).map_err(|e| EngineError::failed("lopdf", e))?;
        if src.password.is_some() {
            warnings.push("the compressed copy is not password protected".into());
        }
        Source::new(tmp)
    } else {
        src.clone()
    };
    warnings.extend(q.optimize_lossless(&lossless_src, out, ctx)?);
    let output_bytes = std::fs::metadata(out)?.len();
    if output_bytes >= input_bytes {
        warnings.push("the optimized file is not smaller than the original; keeping the original may be better".into());
    }
    let pages = q.page_count(&Source::new(out), ctx)?;
    ctx.progress(1, 1);
    Ok((OpOutput::single(out, warnings, pages), CompressionReport { input_bytes, output_bytes, images_recompressed: recompressed }))
}

/// Re-encode an image XObject as JPEG if it is a simple 8-bit RGB/Gray image and the
/// result is smaller. Images with masks used as stencil, alpha masks, or unusual color
/// spaces are left unchanged (fidelity first).
fn recompress_image(doc: &lopdf::Document, id: lopdf::ObjectId, max_px: u32, quality: u8) -> Result<Option<Stream>> {
    let Ok(Object::Stream(s)) = doc.get_object(id) else { return Ok(None) };
    let d = &s.dict;
    if d.get(b"Subtype").and_then(|o| o.as_name()).ok() != Some(b"Image".as_slice()) {
        return Ok(None);
    }
    if d.has(b"ImageMask") || d.has(b"Mask") || d.has(b"Decode") || d.get(b"SMaskInData").is_ok() {
        return Ok(None);
    }
    // Is this stream itself used as an SMask? Then its grayscale must stay exact.
    let is_smask = doc.objects.values().any(|o| match o {
        Object::Stream(st) => st.dict.get(b"SMask").ok().and_then(|r| r.as_reference().ok()) == Some(id),
        _ => false,
    });
    if is_smask {
        return Ok(None);
    }
    let bpc = d.get(b"BitsPerComponent").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0);
    let cs = d.get(b"ColorSpace").ok().and_then(|o| o.as_name().ok());
    let comps = match cs {
        Some(b"DeviceRGB") => 3,
        Some(b"DeviceGray") => 1,
        _ => return Ok(None),
    };
    if bpc != 8 {
        return Ok(None);
    }
    let filters: Vec<Vec<u8>> = s.filters().map(|f| f.into_iter().map(|x| x.to_vec()).collect()).unwrap_or_default();
    let img = if filters.len() == 1 && filters[0] == b"DCTDecode" {
        match image::load_from_memory_with_format(&s.content, image::ImageFormat::Jpeg) {
            Ok(i) => i,
            Err(_) => return Ok(None),
        }
    } else {
        let w = d.get(b"Width").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0) as u32;
        let h = d.get(b"Height").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0) as u32;
        if w == 0 || h == 0 || (w as u64 * h as u64) > crate::ops::convert::MAX_IMAGE_PIXELS {
            return Ok(None);
        }
        let Ok(data) = s.decompressed_content_with_limit(512 * 1024 * 1024) else { return Ok(None) };
        if data.len() < (w * h * comps) as usize {
            return Ok(None);
        }
        let data = data[..(w * h * comps) as usize].to_vec();
        match comps {
            3 => image::RgbImage::from_raw(w, h, data).map(image::DynamicImage::ImageRgb8),
            _ => image::GrayImage::from_raw(w, h, data).map(image::DynamicImage::ImageLuma8),
        }
        .ok_or_else(|| EngineError::Internal("image buffer".into()))?
    };
    let (w, h) = img.dimensions();
    let img = if w.max(h) > max_px && max_px > 16 { img.resize(max_px, max_px, image::imageops::FilterType::Lanczos3) } else { img };
    let (nw, nh) = img.dimensions();
    let mut buf = std::io::Cursor::new(Vec::new());
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
    if comps == 1 {
        img.to_luma8().write_with_encoder(enc)?;
    } else {
        img.to_rgb8().write_with_encoder(enc)?;
    }
    let bytes = buf.into_inner();
    if bytes.len() >= s.content.len() {
        return Ok(None);
    }
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image",
        "Width" => nw as i64, "Height" => nh as i64,
        "ColorSpace" => if comps == 1 { "DeviceGray" } else { "DeviceRGB" },
        "BitsPerComponent" => 8, "Filter" => "DCTDecode",
    };
    for k in [b"SMask".as_slice(), b"Intent", b"Interpolate", b"OC", b"Metadata", b"Name"] {
        if let Ok(v) = d.get(k) {
            dict.set(k.to_vec(), v.clone());
        }
    }
    Ok(Some(Stream::new(dict, bytes).with_compression(false)))
}

pub fn repair(q: &Qpdf, src: &Source, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let warnings = q.repair(src, out, ctx).map_err(|e| match e {
        EngineError::EngineFailed { detail, .. } => EngineError::failed("qpdf", format!("the file could not be recovered: {detail}")),
        other => other,
    })?;
    let pages = q.page_count(&Source::new(out), ctx)?;
    let mut w = warnings;
    if w.is_empty() {
        w.push("no structural damage was detected; the file was rewritten".into());
    }
    Ok(OpOutput::single(out, w, pages))
}

/// Flatten form fields and annotations into page content (PDFium).
pub fn flatten(input: &Path, password: Option<&Secret>, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        let n = doc.pages().len();
        for i in 0..n {
            ctx.check_cancelled()?;
            let mut page = doc.pages().get(i)?;
            page.flatten()?;
            ctx.progress(i as u64 + 1, n as u64);
        }
        doc.save_to_file(out)?;
        let mut warnings = vec!["form fields and annotations are no longer interactive".to_string()];
        if password.is_some() {
            warnings.push("the flattened copy is not password protected".into());
        }
        Ok(OpOutput::single(out, warnings, n as u32))
    })
}
