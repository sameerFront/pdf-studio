//! PDF → Word / Excel / PowerPoint reconstruction (P2).
//!
//! Deterministic heuristics over PDFium's character, image and path data
//! ([`extract`]), layout analysis ([`layout`]) and hand-written OOXML ([`docx`],
//! [`xlsx`], [`pptx`]). The result is an *editable approximation*: it is never
//! advertised as pixel-perfect, and every limitation found on a page is reported.
//! Pages without a text layer are never passed off as editable text.

pub mod docx;
pub mod extract;
pub mod layout;
pub mod ooxml;
pub mod pptx;
pub mod xlsx;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::ops::OpOutput;
use crate::qpdf::Secret;
use crate::{EngineError, JobContext, Result};
use extract::PageData;
use layout::{Block, Layout};

/// What was produced and what could not be reconstructed (shown to the user).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconstructReport {
    pub pages: u32,
    pub paragraphs: usize,
    pub headings: usize,
    pub tables: usize,
    pub images: usize,
    pub sheets: usize,
    pub slides: usize,
    /// Pages without any text layer (kept only as pictures, or skipped).
    pub image_only_pages: Vec<u32>,
    /// Pages whose text comes from an invisible OCR layer.
    pub ocr_pages: Vec<u32>,
    /// Pages with vector drawings (charts, shapes) that are not converted.
    pub vector_graphics_pages: Vec<u32>,
    /// Pages with rotated text that was left out.
    pub rotated_text_pages: Vec<u32>,
}

impl ReconstructReport {
    fn warnings(&self, vector_note: bool, slides: bool) -> Vec<String> {
        let list = |v: &[u32]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
        let mut w = vec!["the layout is reconstructed approximately; check the result before relying on it".to_string()];
        if !self.image_only_pages.is_empty() {
            w.push(format!(
                "pages without a text layer were not converted to editable text (pages {}); run OCR PDF first",
                list(&self.image_only_pages)
            ));
            if slides {
                w.push("those pages are kept as pictures".into());
            }
        }
        if !self.ocr_pages.is_empty() {
            w.push(if slides {
                format!("scanned pages {} are kept as pictures (their text is not editable)", list(&self.ocr_pages))
            } else {
                format!("text on pages {} comes from an OCR layer and may contain recognition errors", list(&self.ocr_pages))
            });
        }
        if vector_note && !self.vector_graphics_pages.is_empty() {
            w.push(format!("vector drawings (charts, shapes) on pages {} were not converted", list(&self.vector_graphics_pages)));
        }
        if !self.rotated_text_pages.is_empty() {
            w.push(format!("rotated text on pages {} was left out", list(&self.rotated_text_pages)));
        }
        w
    }
}

struct Analysed {
    pages: Vec<(PageData, Layout)>,
    numbers: Vec<u32>,
    report: ReconstructReport,
}

fn analyse(
    input: &Path,
    password: Option<&Secret>,
    pages: &str,
    images: bool,
    (tables, manual_pages): (&[ManualTable], &[u32]),
    ctx: &JobContext,
) -> Result<Analysed> {
    crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        let count = crate::pdfium::page_count(&doc);
        let sel = crate::range::parse_page_set(pages, count)?;
        if sel.len() > 2000 {
            return Err(EngineError::ResourceLimit("convert at most 2000 pages at a time".into()));
        }
        let mut out = Vec::new();
        let mut report = ReconstructReport { pages: sel.len() as u32, ..Default::default() };
        for n in &sel {
            ctx.check_cancelled()?;
            ctx.progress(out.len() as u64, sel.len() as u64 + 1);
            let data = extract::extract_page(&doc, (*n - 1) as i32, images)?;
            let glyphs = data.chars.iter().filter(|c| !c.space).count();
            if glyphs == 0 {
                report.image_only_pages.push(*n);
            } else if data.invisible_chars * 2 > glyphs {
                report.ocr_pages.push(*n);
            }
            if data.vector_objects > 12 {
                report.vector_graphics_pages.push(*n);
            }
            if data.rotated_chars > 0 {
                report.rotated_text_pages.push(*n);
            }
            let manual = Some(manual_grids(tables, *n)?).filter(|m| !m.is_empty() || manual_pages.contains(n));
            let lay = layout::analyze(&data, &layout::Options { aligned_tables: true, manual });
            out.push((data, lay));
        }
        if report.image_only_pages.len() == sel.len() {
            return Err(EngineError::InvalidInput(
                "the selected pages have no text layer (scanned images); run OCR PDF first to make them searchable".into(),
            ));
        }
        Ok(Analysed { pages: out, numbers: sel, report })
    })
}

// ───────────── Word

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WordOptions {
    #[serde(default)]
    pub pages: String,
    #[serde(default = "yes")]
    pub include_images: bool,
}

fn yes() -> bool {
    true
}

pub fn pdf_to_word(
    input: &Path,
    password: Option<&Secret>,
    o: &WordOptions,
    out: &Path,
    ctx: &JobContext,
) -> Result<(OpOutput, ReconstructReport)> {
    let a = analyse(input, password, &o.pages, o.include_images, (&[], &[]), ctx)?;
    let stats = docx::write(&a.pages, out)?;
    ooxml::check_package(out, &["[Content_Types].xml", "word/document.xml", "word/styles.xml"])?;
    let mut report = a.report;
    report.paragraphs = stats.paragraphs;
    report.headings = stats.headings;
    report.tables = stats.tables;
    report.images = stats.images;
    let warnings = report.warnings(true, false);
    Ok((OpOutput { files: vec![(out.to_path_buf(), 0)], warnings }, report))
}

// ───────────── Excel

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExcelContent {
    /// Only detected tables.
    Tables,
    /// Detected tables plus every other text line (one cell per line).
    TablesAndText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SheetMode {
    PerPage,
    PerTable,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExcelOptions {
    #[serde(default)]
    pub pages: String,
    pub content: ExcelContent,
    pub sheets: SheetMode,
    /// Tables marked by the user; pages that have one are not detected automatically.
    #[serde(default)]
    pub tables: Vec<ManualTable>,
    /// Pages the user checked; without a marked table they have none.
    #[serde(default)]
    pub manual_pages: Vec<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ManualTable {
    pub page: u32,
    /// Area in display points (origin top-left).
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Inner column boundaries (x in display points).
    #[serde(default)]
    pub columns: Vec<f32>,
}

/// A table as detected, for the user to check and correct.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedTable {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub columns: Vec<f32>,
    pub rows: Vec<Vec<String>>,
}

/// Tables of one page, detected or cut with the given user-defined areas.
pub fn list_tables(input: &Path, password: Option<&Secret>, page: u32, manual: Option<Vec<ManualTable>>) -> Result<Vec<DetectedTable>> {
    let manual = manual.map(|m| manual_grids(&m, page)).transpose()?;
    crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        if page == 0 || page > crate::pdfium::page_count(&doc) {
            return Err(EngineError::InvalidPageRange(format!("page {page} does not exist")));
        }
        let data = extract::extract_page(&doc, (page - 1) as i32, false)?;
        let lay = layout::analyze(&data, &layout::Options { aligned_tables: true, manual });
        Ok(lay
            .blocks
            .iter()
            .filter_map(|b| if let Block::Table(t) = b { Some(t) } else { None })
            .map(|t| {
                let mut x = t.r.x0;
                let columns = t.col_widths[..t.col_widths.len() - 1].iter().map(|w| {
                    x += w;
                    x
                });
                DetectedTable {
                    columns: columns.collect(),
                    x: t.r.x0,
                    y: t.r.y0,
                    width: t.r.w(),
                    height: t.r.h(),
                    rows: table_rows(t).into_iter().take(200).collect(),
                }
            })
            .collect())
    })
}

fn manual_grids(tables: &[ManualTable], page: u32) -> Result<Vec<layout::ManualGrid>> {
    tables
        .iter()
        .filter(|t| t.page == page)
        .map(|t| {
            let ok = [t.x, t.y, t.width, t.height].iter().chain(&t.columns).all(|v| v.is_finite());
            if !ok || t.width < 5.0 || t.height < 5.0 || t.columns.len() > 200 {
                return Err(EngineError::InvalidInput("the marked table area is not valid".into()));
            }
            Ok(layout::ManualGrid { r: extract::Rect::new(t.x, t.y, t.x + t.width, t.y + t.height), columns: t.columns.clone() })
        })
        .collect()
}

pub(super) fn table_rows(t: &layout::Table) -> Vec<Vec<String>> {
    t.cells
        .iter()
        .map(|row| {
            let mut r: Vec<String> = row.iter().map(|c| c.iter().map(|l| l.text()).collect::<Vec<_>>().join("\n")).collect();
            if t.rtl {
                r.reverse(); // first column = rightmost, shown right-to-left
            }
            r
        })
        .collect()
}

/// Sheets for analysed pages, named "`label` n".
pub(super) fn sheets_of(
    pages: &[(PageData, Layout)],
    numbers: &[u32],
    label: &str,
    (content, mode): (ExcelContent, SheetMode),
    report: &mut ReconstructReport,
) -> Vec<xlsx::Sheet> {
    let mut sheets: Vec<xlsx::Sheet> = Vec::new();
    for ((_, lay), n) in pages.iter().zip(numbers) {
        let mut page_rows: Vec<Vec<String>> = Vec::new();
        let mut page_rtl = lay.rtl;
        let mut page_merges: Vec<layout::Span> = Vec::new();
        let mut t_index = 0;
        for b in &lay.blocks {
            match b {
                Block::Table(t) => {
                    report.tables += 1;
                    t_index += 1;
                    let rows = table_rows(t);
                    match mode {
                        SheetMode::PerTable => sheets.push(xlsx::Sheet {
                            name: format!("{label} {n} table {t_index}"),
                            rows,
                            rtl: t.rtl,
                            merges: t.logical_spans(),
                        }),
                        SheetMode::PerPage => {
                            if !page_rows.is_empty() {
                                page_rows.push(vec![]);
                            }
                            let top = page_rows.len();
                            page_merges.extend(t.logical_spans().into_iter().map(|s| layout::Span { row: s.row + top, ..s }));
                            page_rows.extend(rows);
                            page_rtl = page_rtl || t.rtl;
                        }
                    }
                }
                Block::Para(p) if content == ExcelContent::TablesAndText => {
                    report.paragraphs += 1;
                    for l in &p.lines {
                        page_rows.push(vec![l.text()]);
                    }
                }
                _ => {}
            }
        }
        if mode == SheetMode::PerPage && !page_rows.is_empty() {
            sheets.push(xlsx::Sheet { name: format!("{label} {n}"), rows: page_rows, rtl: page_rtl, merges: page_merges });
        } else if mode == SheetMode::PerTable && content == ExcelContent::TablesAndText && !page_rows.is_empty() {
            sheets.push(xlsx::Sheet { name: format!("{label} {n} text"), rows: page_rows, rtl: page_rtl, merges: vec![] });
        }
    }
    sheets
}

pub fn pdf_to_excel(
    input: &Path,
    password: Option<&Secret>,
    o: &ExcelOptions,
    out: &Path,
    ctx: &JobContext,
) -> Result<(OpOutput, ReconstructReport)> {
    let a = analyse(input, password, &o.pages, false, (&o.tables, &o.manual_pages), ctx)?;
    let mut report = a.report;
    let sheets = sheets_of(&a.pages, &a.numbers, "Page", (o.content, o.sheets), &mut report);
    if sheets.is_empty() {
        return Err(EngineError::InvalidInput(
            "no tables were detected on the selected pages; choose \"Tables and text\" to export every text line".into(),
        ));
    }
    if sheets.len() > 255 {
        return Err(EngineError::ResourceLimit("more than 255 sheets; convert fewer pages".into()));
    }
    xlsx::write(&sheets, out)?;
    ooxml::check_package(out, &["[Content_Types].xml", "xl/workbook.xml", "xl/worksheets/sheet1.xml"])?;
    report.sheets = sheets.len();
    let mut warnings = report.warnings(false, false);
    warnings.push("tables are detected from ruling lines and text alignment; check merged cells and rows with several lines".into());
    Ok((OpOutput { files: vec![(out.to_path_buf(), 0)], warnings }, report))
}

// ───────────── PowerPoint

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PptMode {
    /// Background picture without text + editable text boxes.
    Editable,
    /// Each slide is a picture of the page (explicitly not editable).
    ImageOnly,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PptOptions {
    #[serde(default)]
    pub pages: String,
    pub mode: PptMode,
}

fn encode_jpeg(img: &image::DynamicImage) -> Result<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88);
    img.to_rgb8().write_with_encoder(enc)?;
    Ok(buf.into_inner())
}

fn is_blank(img: &image::DynamicImage) -> bool {
    img.to_rgb8().pixels().all(|p| p.0.iter().all(|&c| c >= 250))
}

pub fn pdf_to_powerpoint(
    input: &Path,
    password: Option<&Secret>,
    o: &PptOptions,
    out: &Path,
    ctx: &JobContext,
) -> Result<(OpOutput, ReconstructReport)> {
    const DPI: f32 = 150.0;
    let (slides, report) = crate::pdfium::with(|p| {
        let doc = crate::pdfium::open(p, input, password)?;
        let count = crate::pdfium::page_count(&doc);
        let sel = crate::range::parse_page_set(&o.pages, count)?;
        if sel.len() > 500 {
            return Err(EngineError::ResourceLimit("convert at most 500 pages to slides at a time".into()));
        }
        let mut report = ReconstructReport { pages: sel.len() as u32, ..Default::default() };
        let mut slides = Vec::new();
        for (k, n) in sel.iter().enumerate() {
            ctx.check_cancelled()?;
            ctx.progress(k as u64, sel.len() as u64 + 1);
            let idx = (*n - 1) as i32;
            let data = extract::extract_page(&doc, idx, false)?;
            let glyphs = data.chars.iter().filter(|c| !c.space).count();
            if o.mode == PptMode::ImageOnly {
                let img = crate::pdfium::render_page(&doc, idx, crate::pdfium::RenderOptions { dpi: DPI, ..Default::default() })?;
                slides.push(pptx::Slide { page_w: data.w, page_h: data.h, background: Some((encode_jpeg(&img)?, true)), boxes: vec![] });
                continue;
            }
            if glyphs == 0 || data.invisible_chars * 2 > glyphs {
                // No visible text: a scan (with or without an OCR layer). Editable text
                // boxes would duplicate the text drawn in the scan, so the page stays a
                // picture and is reported.
                if glyphs == 0 {
                    report.image_only_pages.push(*n);
                } else {
                    report.ocr_pages.push(*n);
                }
                let img = crate::pdfium::render_page(&doc, idx, crate::pdfium::RenderOptions { dpi: DPI, ..Default::default() })?;
                slides.push(pptx::Slide { page_w: data.w, page_h: data.h, background: Some((encode_jpeg(&img)?, true)), boxes: vec![] });
                continue;
            }
            if data.rotated_chars > 0 {
                report.rotated_text_pages.push(*n);
            }
            let lay = layout::analyze(&data, &layout::Options::default());
            let mut boxes = Vec::new();
            for b in &lay.blocks {
                match b {
                    Block::Para(p) => {
                        report.paragraphs += 1;
                        boxes.push(pptx::TextBox { r: p.r, lines: p.lines.clone(), align: p.align, rtl: p.rtl });
                    }
                    Block::Table(t) => {
                        report.tables += 1;
                        for l in t.cells.iter().flatten().flatten() {
                            boxes.push(pptx::TextBox { r: l.r, lines: vec![l.clone()], align: layout::Align::Start, rtl: l.rtl });
                        }
                    }
                    Block::Image(_) => {}
                }
            }
            let bg = extract::render_background(&doc, idx, DPI)?;
            let background = if is_blank(&bg) { None } else { Some((encode_jpeg(&bg)?, true)) };
            slides.push(pptx::Slide { page_w: data.w, page_h: data.h, background, boxes });
        }
        if o.mode == PptMode::Editable && report.image_only_pages.len() + report.ocr_pages.len() == sel.len() {
            return Err(EngineError::InvalidInput(
                "the selected pages have no text layer; run OCR PDF first, or choose the image-only mode".into(),
            ));
        }
        report.slides = slides.len();
        Ok((slides, report))
    })?;
    pptx::write(&slides, out)?;
    ooxml::check_package(out, &["[Content_Types].xml", "ppt/presentation.xml", "ppt/slides/slide1.xml"])?;
    let mut warnings = if o.mode == PptMode::ImageOnly {
        vec!["image-only mode: every slide is a picture of the page; the text is not editable".to_string()]
    } else {
        let mut w = report.warnings(false, true);
        w.push("shapes and charts are kept as part of the slide background picture; only text is editable".into());
        w
    };
    if slides.iter().any(|s| (s.page_w - slides[0].page_w).abs() > 1.0 || (s.page_h - slides[0].page_h).abs() > 1.0) {
        warnings.push("pages have different sizes; they are scaled to fit the first page's slide size".into());
    }
    Ok((OpOutput { files: vec![(out.to_path_buf(), 0)], warnings }, report))
}
