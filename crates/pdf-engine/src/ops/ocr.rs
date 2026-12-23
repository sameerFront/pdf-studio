//! OCR with Tesseract (optional engine). Pages are rendered by PDFium to bounded PNGs;
//! Tesseract produces a *text-only* PDF layer per page (`textonly_pdf=1`) that QPDF
//! overlays onto the original page, so original vector content, links and forms are kept.
//! Arabic pages are read by the Windows recognizer and Tesseract together
//! (`ocr_arabic`). Pages that already contain text are skipped by default (no duplicate text).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::ocr_arabic as arabic;
use crate::ops::OpOutput;
use crate::process::{self, ProcessSpec};
use crate::qpdf::{PageRef, Qpdf, Secret, Source};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrOptions {
    /// Tesseract language list, e.g. "eng+ara".
    pub languages: String,
    #[serde(default = "default_dpi")]
    pub dpi: f32,
    #[serde(default)]
    pub pages: String,
    /// Skip pages that already contain extractable text (default true).
    #[serde(default = "yes")]
    pub skip_text_pages: bool,
}

fn default_dpi() -> f32 {
    300.0
}
fn yes() -> bool {
    true
}

pub fn validate_languages(langs: &str, tessdata: Option<&Path>) -> Result<Vec<String>> {
    let list: Vec<String> = langs.split('+').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if list.is_empty() || list.len() > 6 {
        return Err(EngineError::InvalidInput("choose between one and six OCR languages".into()));
    }
    for l in &list {
        if !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || l.len() > 16 {
            return Err(EngineError::InvalidInput("invalid OCR language code".into()));
        }
        if let Some(d) = tessdata {
            if !d.join(format!("{l}.traineddata")).is_file() {
                return Err(EngineError::EngineMissing(format!("Tesseract language data '{l}' is not installed")));
            }
        }
    }
    Ok(list)
}

const TEXT_ONLY_PDF: [&str; 3] = ["-c", "textonly_pdf=1", "pdf"];

/// Recognize an Arabic page with both engines. `None` when the page is not mostly Arabic,
/// Arabic was not requested, or Windows has no Arabic recognizer: the caller then uses
/// Tesseract alone. Word boxes are in pixels of `img`.
fn arabic_page(
    exe: &Path,
    tessdata: Option<&Path>,
    img: &image::DynamicImage,
    langs: &[String],
    tag: &str,
    ctx: &JobContext,
) -> Result<Option<Vec<arabic::Line>>> {
    if !langs.iter().any(|l| l == "ara") {
        return Ok(None);
    }
    let (page, scale) = arabic::normalize(img);
    let original = page;
    let page = arabic::remove_strokes(&original);
    let base = match crate::winocr::recognize(&page, "ar") {
        Ok(Some(w)) if arabic::mostly_arabic(&w) => w,
        Ok(_) => return Ok(None),
        Err(e) => {
            tracing::warn!("Windows OCR failed: {e}");
            return Ok(None);
        }
    };
    ctx.check_cancelled()?;
    let small = arabic::half(&page);
    let raw = arabic::half(&original);
    let strong = arabic::stretch(&original);
    let files = [("page", &page), ("small", &small), ("raw", &raw), ("strong", &strong)]
        .map(|(n, i)| (ctx.work_dir().join(format!("{tag}-{n}.png")), i));
    for (p, i) in &files {
        i.save(p)?;
    }
    // Different sizes and layout modes make different mistakes; agreement is trusted.
    let runs = [(0, "6"), (1, "6"), (1, "11"), (2, "6"), (2, "11"), (3, "6")];
    let passes: Vec<Result<Vec<arabic::Candidate>>> = std::thread::scope(|s| {
        let jobs: Vec<_> = runs
            .iter()
            .enumerate()
            .map(|(k, (f, psm))| {
                let (path, out) = (&files[*f].0, ctx.work_dir().join(format!("{tag}-pass-{k}")));
                s.spawn(move || {
                    let (dpi, sc) = if *f == 0 || *f == 3 { (300.0, 1.0) } else { (150.0, 2.0) };
                    tesseract(exe, tessdata, path, &out, "ara", dpi, &["--psm", psm, "tsv"], ctx)?;
                    Ok(arabic::parse_tsv(&std::fs::read_to_string(out.with_extension("tsv"))?, sc))
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(EngineError::failed("tesseract", "recognition thread failed")))).collect()
    });
    let mut ok = Vec::new();
    for p in passes {
        ok.push(p?);
    }
    // The same recognizer at half size makes different mistakes, so it gets a vote too.
    if let Some(w) = crate::winocr::recognize(&small, "ar")? {
        ok.push(arabic::as_candidates(w, 2.0));
    }
    let mut lines = arabic::merge(base, &ok, |w| {
        let (x1, y1) = ((w.x1 as u32).min(page.width()), (w.y1 as u32).min(page.height()));
        (w.y0 as u32..y1).any(|y| (w.x0 as u32..x1).any(|x| page.get_pixel(x, y) != original.get_pixel(x, y)))
    });
    for w in lines.iter_mut().flat_map(|l| &mut l.words) {
        (w.x0, w.y0, w.x1, w.y1) = (w.x0 / scale, w.y0 / scale, w.x1 / scale, w.y1 / scale);
    }
    Ok(Some(lines))
}

#[allow(clippy::too_many_arguments)]
fn tesseract(
    exe: &Path,
    tessdata: Option<&Path>,
    image: &Path,
    outbase: &Path,
    langs: &str,
    dpi: f32,
    config: &[&str],
    ctx: &JobContext,
) -> Result<process::ProcessOutput> {
    let mut args: Vec<OsString> = vec![
        image.as_os_str().to_owned(),
        outbase.as_os_str().to_owned(),
        "-l".into(),
        langs.into(),
        "--dpi".into(),
        format!("{}", dpi.round() as u32).into(),
    ];
    args.extend(config.iter().map(OsString::from));
    let mut env = vec![("OMP_THREAD_LIMIT".into(), "1".into())];
    if let Some(d) = tessdata {
        env.push(("TESSDATA_PREFIX".into(), d.as_os_str().to_owned()));
    }
    let out = process::run(
        ProcessSpec { engine: "tesseract", exe, args, cwd: Some(ctx.work_dir()), timeout: Duration::from_secs(300), env },
        ctx,
    )?;
    if out.code != Some(0) {
        return Err(EngineError::failed("tesseract", process::redact(&out.stderr_str())));
    }
    Ok(out)
}

/// Searchable PDF: overlay invisible OCR text on image pages.
pub fn ocr_pdf(
    q: &Qpdf,
    exe: &Path,
    tessdata: Option<&Path>,
    src: &Source,
    o: &OcrOptions,
    out: &Path,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let list = validate_languages(&o.languages, tessdata)?;
    let langs = list.join("+");
    if !(150.0..=600.0).contains(&o.dpi) {
        return Err(EngineError::InvalidInput("OCR resolution must be between 150 and 600 DPI".into()));
    }
    // Render pages that need OCR.
    let work = ctx.work_dir().to_path_buf();
    let (count, todo): (u32, Vec<(u32, PathBuf)>) = crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, &src.path, src.password.as_ref())?;
        let count = crate::pdfium::page_count(&doc);
        let sel = crate::range::parse_page_set(&o.pages, count)?;
        let mut todo = Vec::new();
        for n in sel {
            ctx.check_cancelled()?;
            let page = doc.pages().get((n - 1) as i32)?;
            if o.skip_text_pages && crate::pdfium::page_text(&page)?.trim().chars().count() > 3 {
                continue;
            }
            let img = crate::pdfium::render_page(
                &doc,
                (n - 1) as i32,
                crate::pdfium::RenderOptions { dpi: o.dpi, transparent: false, render_forms: true },
            )?;
            let path = work.join(format!("ocr-{n}.png"));
            img.to_rgb8().save(&path)?;
            todo.push((n, path));
        }
        Ok((count, todo))
    })?;
    let mut warnings: Vec<String> = missing_recognizer_warning(&list).into_iter().collect();
    if todo.is_empty() {
        return Err(EngineError::InvalidInput("every selected page already contains text; nothing to recognize".into()));
    }
    let mut layers = Vec::new();
    for (i, (n, img)) in todo.iter().enumerate() {
        ctx.check_cancelled()?;
        let base = work.join(format!("ocr-layer-{n}"));
        let pdf = base.with_extension("pdf");
        let page = image::open(img)?;
        match arabic_page(exe, tessdata, &page, &list, &format!("ocr-{n}"), ctx)? {
            Some(lines) => arabic::write_text_layer(&lines, (page.width(), page.height()), o.dpi, &pdf)?,
            None => {
                tesseract(exe, tessdata, img, &base, &langs, o.dpi, &TEXT_ONLY_PDF, ctx)?;
            }
        }
        if !pdf.is_file() {
            return Err(EngineError::failed("tesseract", "no PDF layer was produced"));
        }
        layers.push((*n, pdf));
        ctx.progress(i as u64 + 1, todo.len() as u64 + 1);
    }
    // Combine layers into one document, then overlay page-by-page.
    let layer_sources: Vec<Source> = layers.iter().map(|(_, p)| Source::new(p)).collect();
    let plan: Vec<PageRef> = (0..layers.len()).map(|i| PageRef { source: i, page: 1, rotate: 0 }).collect();
    let combined = work.join("ocr-layers.pdf");
    q.assemble(&layer_sources, &plan, None, &combined, ctx)?;
    let mapping: Vec<(u32, u32)> = layers.iter().enumerate().map(|(i, (n, _))| (*n, i as u32 + 1)).collect();
    warnings.extend(q.overlay(src, &combined, &mapping, out, ctx)?);
    if count as usize > layers.len() {
        warnings.push(format!("{} page(s) already contained text and were left unchanged", count as usize - layers.len()));
    }
    warnings.push("OCR accuracy depends on scan quality; review the recognized text".into());
    Ok(OpOutput::single(out, warnings, count))
}

/// Tesseract alone is unreliable on Arabic-Indic digits: say so when Windows cannot help.
fn missing_recognizer_warning(langs: &[String]) -> Option<String> {
    (langs.iter().any(|l| l == "ara") && !crate::winocr::is_available("ar")).then(|| {
        "Arabic text recognition is not installed in Windows, so numbers and dates on Arabic pages may be wrong; add Arabic in Windows Settings > Time & language > Language & region".into()
    })
}

fn push_arabic(lines: &[arabic::Line], n: usize, kind: &str, text: &mut String, warnings: &mut Vec<String>) {
    text.push_str(arabic::to_text(lines).trim_end());
    text.push_str("\n\n");
    let note = "handwriting, stamps and text under a signature can be missing; compare names and numbers with the original";
    if !warnings.iter().any(|w| w == note) {
        warnings.push(note.into());
    }
    if lines.iter().flat_map(|l| &l.words).any(|w| w.text == arabic::UNREADABLE) {
        warnings.push(format!("{kind} {n}: some writing (usually handwriting) could not be read and is marked {}", arabic::UNREADABLE));
    }
}

pub fn scanned_pdf_to_text(
    exe: &Path,
    tessdata: Option<&Path>,
    input: &Path,
    password: Option<&Secret>,
    o: &OcrOptions,
    out: &Path,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let list = validate_languages(&o.languages, tessdata)?;
    let langs = list.join("+");
    let work = ctx.work_dir().to_path_buf();
    let images: Vec<(u32, PathBuf)> = crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        let count = crate::pdfium::page_count(&doc);
        let sel = crate::range::parse_page_set(&o.pages, count)?;
        let mut v = Vec::new();
        for n in sel {
            ctx.check_cancelled()?;
            let img = crate::pdfium::render_page(
                &doc,
                (n - 1) as i32,
                crate::pdfium::RenderOptions { dpi: o.dpi, transparent: false, render_forms: true },
            )?;
            let path = work.join(format!("scan-{n}.png"));
            img.to_rgb8().save(&path)?;
            v.push((n, path));
        }
        Ok(v)
    })?;
    let mut text = String::new();
    let mut warnings: Vec<String> = missing_recognizer_warning(&list).into_iter().collect();
    for (i, (n, img)) in images.iter().enumerate() {
        ctx.check_cancelled()?;
        text.push_str(&format!("----- Page {n} -----\n"));
        if let Some(lines) = arabic_page(exe, tessdata, &image::open(img)?, &list, &format!("scan-{n}"), ctx)? {
            push_arabic(&lines, *n as usize, "page", &mut text, &mut warnings);
            ctx.progress(i as u64 + 1, images.len() as u64);
            continue;
        }
        let base = work.join(format!("scan-text-{n}"));
        match tesseract(exe, tessdata, img, &base, &langs, o.dpi, &[], ctx) {
            Ok(_) => {
                let t = std::fs::read_to_string(base.with_extension("txt")).unwrap_or_default();
                text.push_str(t.replace('\u{c}', "").trim_end());
            }
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => warnings.push(format!("page {n}: recognition failed ({e})")),
        }
        text.push_str("\n\n");
        ctx.progress(i as u64 + 1, images.len() as u64);
    }
    std::fs::write(out, text.as_bytes())?;
    Ok(OpOutput { files: vec![(out.to_path_buf(), 0)], warnings })
}

pub fn images_to_text(
    exe: &Path,
    tessdata: Option<&Path>,
    images: &[PathBuf],
    languages: &str,
    out: &Path,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let list = validate_languages(languages, tessdata)?;
    let langs = list.join("+");
    let mut text = String::new();
    let mut warnings: Vec<String> = missing_recognizer_warning(&list).into_iter().collect();
    for (i, p) in images.iter().enumerate() {
        ctx.check_cancelled()?;
        let img = crate::ops::convert::decode_image(&std::fs::read(p)?)?;
        if images.len() > 1 {
            text.push_str(&format!(
                "----- {} -----\n",
                crate::process::redact(&p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
            ));
        }
        if let Some(lines) = arabic_page(exe, tessdata, &img, &list, &format!("img-{i}"), ctx)? {
            push_arabic(&lines, i + 1, "image", &mut text, &mut warnings);
            ctx.progress(i as u64 + 1, images.len() as u64);
            continue;
        }
        let png = ctx.work_dir().join(format!("img-{i}.png"));
        img.to_rgb8().save(&png)?;
        let base = ctx.work_dir().join(format!("img-text-{i}"));
        match tesseract(exe, tessdata, &png, &base, &langs, 300.0, &[], ctx) {
            Ok(_) => text.push_str(std::fs::read_to_string(base.with_extension("txt")).unwrap_or_default().replace('\u{c}', "").trim_end()),
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => warnings.push(format!("image {}: recognition failed ({e})", i + 1)),
        }
        text.push_str("\n\n");
        ctx.progress(i as u64 + 1, images.len() as u64);
    }
    std::fs::write(out, text.as_bytes())?;
    Ok(OpOutput { files: vec![(out.to_path_buf(), 0)], warnings })
}
