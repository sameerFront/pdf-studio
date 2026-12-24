//! Pictures → text, Word, searchable PDF, Excel or a web page. The recognized words and
//! their positions become a page for the layout analysis that PDF → Word uses, so
//! paragraphs, columns and tables survive instead of one long text.

use std::path::{Path, PathBuf};

use image::DynamicImage;
use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::convert::{self, FitMode, ImagePageSize, ImagesToPdfOptions, Orientation};
use crate::ops::ocr::{self, Recognized};
use crate::ops::ocr_arabic as arabic;
use crate::ops::reconstruct::extract::{PageData, RChar, Rect};
use crate::ops::reconstruct::layout::{self, Align, Block, Layout, Line, Para};
use crate::ops::reconstruct::ooxml::{self, esc};
use crate::ops::reconstruct::{docx, sheets_of, table_rows, xlsx, ExcelContent, ReconstructReport, SheetMode};
use crate::ops::OpOutput;
use crate::qpdf::{PageRef, Qpdf, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextFormat {
    #[default]
    Txt,
    Docx,
    /// The picture with invisible, selectable text on top.
    Pdf,
    Xlsx,
    Html,
}

impl TextFormat {
    pub fn extension(self) -> &'static str {
        match self {
            TextFormat::Txt => "txt",
            TextFormat::Docx => "docx",
            TextFormat::Pdf => "pdf",
            TextFormat::Xlsx => "xlsx",
            TextFormat::Html => "html",
        }
    }
}

const A4: (f32, f32) = (595.28, 841.89);

/// Points per pixel: the picture fills an A4 page, but small pictures are not enlarged
/// beyond their size at 96 DPI.
fn points_per_pixel((w, h): (u32, u32)) -> f32 {
    let (pw, ph) = if w > h { (A4.1, A4.0) } else { A4 };
    (pw / w.max(1) as f32).min(ph / h.max(1) as f32).min(0.75)
}

#[allow(clippy::too_many_arguments)]
pub fn images_to_text(
    q: &Qpdf,
    exe: &Path,
    tessdata: Option<&Path>,
    images: &[PathBuf],
    languages: &str,
    format: TextFormat,
    out: &Path,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let langs = ocr::validate_languages(languages, tessdata)?;
    let mut warnings: Vec<String> = ocr::missing_recognizer_warning(&langs).into_iter().collect();
    let mut text = String::new();
    let mut pages: Vec<(PageData, Layout)> = Vec::new();
    let mut numbers = Vec::new();
    let mut searchable: Vec<Source> = Vec::new();
    for (i, path) in images.iter().enumerate() {
        ctx.check_cancelled()?;
        let img = convert::decode_image(&std::fs::read(path)?)?;
        let rec = match ocr::recognize(exe, tessdata, &img, &langs, &format!("img-{i}"), ctx) {
            Ok(r) => r,
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => {
                warnings.push(format!("image {}: recognition failed ({e})", i + 1));
                Recognized { size: (img.width(), img.height()), lines: vec![], text: Some(String::new()) }
            }
        };
        if images.len() > 1 {
            let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            text.push_str(&format!("----- {} -----\n", crate::process::redact(&name)));
        }
        match &rec.text {
            Some(t) => {
                text.push_str(t.trim_end());
                text.push_str("\n\n");
            }
            None => ocr::push_arabic(&rec.lines, i + 1, "image", &mut text, &mut warnings),
        }
        if rec.lines.is_empty() && format != TextFormat::Txt {
            warnings.push(format!("no text was found in image {}", i + 1));
        }
        match format {
            TextFormat::Txt => {}
            TextFormat::Pdf => searchable.push(searchable_page(q, path, &rec, i, ctx)?),
            _ if rec.lines.is_empty() => {}
            _ => {
                let data = page_data(&rec, &img);
                let mut lay = layout::analyze(&data, &layout::Options { aligned_tables: true, manual: None });
                lay.blocks = lay.blocks.into_iter().flat_map(separate_lines).collect();
                pages.push((data, lay));
                numbers.push(i as u32 + 1);
            }
        }
        ctx.progress(i as u64 + 1, images.len() as u64 + 1);
    }
    if !matches!(format, TextFormat::Txt | TextFormat::Pdf) {
        if pages.is_empty() {
            return Err(EngineError::InvalidInput("no text was found in the selected images".into()));
        }
        warnings.push("the layout is reconstructed approximately; check the result before relying on it".into());
    }
    match format {
        TextFormat::Txt => std::fs::write(out, text.as_bytes())?,
        TextFormat::Html => std::fs::write(out, html(&pages))?,
        TextFormat::Docx => {
            docx::write(&pages, out)?;
            ooxml::check_package(out, &["[Content_Types].xml", "word/document.xml", "word/styles.xml"])?;
        }
        TextFormat::Xlsx => {
            let mode = (ExcelContent::TablesAndText, SheetMode::PerPage);
            let sheets = sheets_of(&pages, &numbers, "Image", mode, &mut ReconstructReport::default());
            if sheets.len() > 255 {
                return Err(EngineError::ResourceLimit("more than 255 sheets; convert fewer images".into()));
            }
            xlsx::write(&sheets, out)?;
            ooxml::check_package(out, &["[Content_Types].xml", "xl/workbook.xml", "xl/worksheets/sheet1.xml"])?;
        }
        TextFormat::Pdf => {
            let plan: Vec<PageRef> = (0..searchable.len()).map(|i| PageRef { source: i, page: 1, rotate: 0 }).collect();
            q.assemble(&searchable, &plan, None, out, ctx)?;
        }
    }
    let count = if format == TextFormat::Pdf { images.len() as u32 } else { 0 };
    Ok(OpOutput::single(out, warnings, count))
}

/// One page: the picture, with its words as invisible text at the same places.
fn searchable_page(q: &Qpdf, image: &Path, rec: &Recognized, i: usize, ctx: &JobContext) -> Result<Source> {
    // PDF pages are at least half an inch: very flat pictures are enlarged.
    let k = points_per_pixel(rec.size).max(36.5 / rec.size.0.min(rec.size.1).max(1) as f32);
    let work = ctx.work_dir();
    let picture = work.join(format!("img-{i}-picture.pdf"));
    let size = ImagePageSize::Custom { width_pt: rec.size.0 as f32 * k, height_pt: rec.size.1 as f32 * k };
    let options = ImagesToPdfOptions { page_size: size, orientation: Orientation::Auto, margin_pt: 0.0, fit: FitMode::Contain };
    // Progress is reported per picture by the caller.
    let quiet = JobContext::new(work);
    convert::images_to_pdf(&[image.to_path_buf()], &options, &picture, &quiet)?;
    if rec.lines.is_empty() {
        return Ok(Source::new(&picture));
    }
    let layer = work.join(format!("img-{i}-layer.pdf"));
    arabic::write_text_layer(&rec.lines, rec.size, 72.0 / k, &layer)?;
    let page = work.join(format!("img-{i}-page.pdf"));
    q.overlay(&Source::new(&picture), &layer, &[(1, 1)], &page, ctx)?;
    Ok(Source::new(&page))
}

fn is_rtl(c: char) -> bool {
    matches!(unicode_bidi::bidi_class(c), unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL)
}

/// The recognized words as an A4 page of characters for the layout analysis.
fn page_data(rec: &Recognized, img: &DynamicImage) -> PageData {
    let k = points_per_pixel(rec.size);
    let (w, h) = if rec.size.0 > rec.size.1 { (A4.1, A4.0) } else { A4 };
    // Small pictures start at a normal page margin.
    let dx = ((w - rec.size.0 as f32 * k) / 2.0).min(56.0);
    let dy = ((h - rec.size.1 as f32 * k) / 2.0).min(56.0);

    let boxes: Vec<(f32, f32)> = rec
        .lines
        .iter()
        .map(|l| {
            let y0 = l.words.iter().map(|w| w.y0).fold(f32::MAX, f32::min);
            let y1 = l.words.iter().map(|w| w.y1).fold(0.0, f32::max);
            (y0 * k + dy, y1 * k + dy)
        })
        .collect();
    let mut heights: Vec<f32> = boxes.iter().map(|b| b.1 - b.0).collect();
    heights.sort_by(f32::total_cmp);
    let body = heights.get(heights.len() / 2).copied().unwrap_or(10.0);

    let mut chars = Vec::new();
    for (line, (y0, y1)) in rec.lines.iter().zip(boxes) {
        // The height of a line depends on its letters: only clear differences are another size.
        let ratio = (y1 - y0) / body;
        let height = if (0.5..1.45).contains(&ratio) { body } else { y1 - y0 };
        let size = (height * 0.95 * 2.0).round() / 2.0;
        let mut words: Vec<_> = line.words.iter().collect();
        words.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut end = f32::MIN;
        for word in words {
            let mut letters: Vec<char> = word.text.chars().collect();
            let rtl = letters.iter().filter(|c| is_rtl(**c)).count();
            if rtl > letters.iter().filter(|c| c.is_alphabetic() && !is_rtl(**c)).count() {
                letters.reverse(); // the analysis expects characters as drawn, left to right
            }
            let x0 = (word.x0 * k + dx).max(end + 0.2);
            let step = ((word.x1 * k + dx - x0) / letters.len().max(1) as f32).max(0.2);
            let mut push = |ch: char, x0: f32, x1: f32, space: bool| {
                chars.push(RChar {
                    ch,
                    r: Rect::new(x0, y0, x1, y1.max(y0 + 1.0)),
                    size: size.max(4.0),
                    bold: false,
                    italic: false,
                    font: "Arial".into(),
                    color: [0; 3],
                    idx: chars.len(),
                    space,
                })
            };
            if end > f32::MIN {
                push(' ', end + 0.05, end + 0.1, true);
            }
            for (n, ch) in letters.iter().enumerate() {
                push(*ch, x0 + n as f32 * step, x0 + (n as f32 + 0.98) * step, false);
            }
            end = x0 + letters.len() as f32 * step;
        }
    }
    let (hrules, vrules) = rules(img, k, dx, dy);
    PageData { w, h, chars, hrules, vrules, ..Default::default() }
}

/// Lists, addresses and letterheads: when the next word would still have fitted on a line,
/// its end was intended, so the lines stay apart instead of flowing into one paragraph.
fn separate_lines(b: Block) -> Vec<Block> {
    let Block::Para(p) = b else { return vec![b] };
    let width = p.lines.iter().map(|l| l.r.w()).fold(0.0, f32::max);
    let intended = p.lines.windows(2).any(|l| l[1].words.first().is_some_and(|next| l[0].r.w() + next.r.w() + 0.3 * p.size < width));
    if !intended {
        return vec![Block::Para(p)];
    }
    let last = p.lines.len() - 1;
    let after = p.space_after;
    p.lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let space_after = if i == last { after } else { 0.0 };
            Block::Para(Para { lines: vec![l.clone()], r: l.r, first_indent: 0.0, space_after, ..p.clone() })
        })
        .collect()
}

type Rules = Vec<(f32, f32, f32)>;

/// Long thin dark lines of the picture (table borders), in page points.
fn rules(img: &DynamicImage, k: f32, dx: f32, dy: f32) -> (Rules, Rules) {
    let g = img.to_luma8();
    let (w, h) = (g.width() as usize, g.height() as usize);
    let dark: Vec<bool> = g.as_raw().iter().map(|p| *p < 140).collect();
    // A dark background would be one big "line".
    if dark.iter().filter(|d| **d).count() * 3 > w * h {
        return (vec![], vec![]);
    }
    let find = |along: usize, across: usize, at: &dyn Fn(usize, usize) -> bool| {
        let min = (along / 40).max(24);
        let thick = (across / 150).max(6);
        // (first row, last row, start, end)
        let mut open: Vec<(usize, usize, usize, usize)> = Vec::new();
        for c in 0..across {
            let mut start = None;
            for a in 0..=along {
                let on = a < along && at(a, c);
                match (on, start) {
                    (true, None) => start = Some(a),
                    (false, Some(s)) => {
                        start = None;
                        if a - s < min {
                            continue;
                        }
                        match open.iter_mut().find(|o| o.1 + 2 >= c && o.2 < a && s < o.3) {
                            Some(o) => *o = (o.0, c, o.2.min(s), o.3.max(a)),
                            None => open.push((c, c, s, a)),
                        }
                    }
                    _ => {}
                }
            }
        }
        open.retain(|o| o.1 - o.0 < thick);
        open
    };
    let place = |v: Vec<(usize, usize, usize, usize)>, across: f32, along: f32| {
        let p = |x: usize, d: f32| x as f32 * k + d;
        v.into_iter().map(|(c0, c1, s, e)| ((p(c0, across) + p(c1, across)) / 2.0, p(s, along), p(e, along))).collect()
    };
    let horizontal = find(w, h, &|a, c| dark[c * w + a]);
    let vertical = find(h, w, &|a, c| dark[a * w + c]);
    (place(horizontal, dy, dx), place(vertical, dx, dy))
}

fn html(pages: &[(PageData, Layout)]) -> String {
    let words = |lines: &[Line]| esc(&lines.iter().map(|l| l.text()).collect::<Vec<_>>().join(" "));
    let mut body = String::new();
    for (_, lay) in pages {
        body.push_str("<section>\n");
        for b in &lay.blocks {
            match b {
                Block::Para(p) => {
                    let tag = ["p", "h1", "h2"][usize::from(p.heading.min(2))];
                    let dir = if p.rtl { "rtl" } else { "ltr" };
                    let center = if p.align == Align::Center { " style=\"text-align:center\"" } else { "" };
                    body.push_str(&format!("<{tag} dir=\"{dir}\"{center}>{}</{tag}>\n", words(&p.lines)));
                }
                Block::Table(t) => {
                    body.push_str(&format!("<table dir=\"{}\">\n", if t.rtl { "rtl" } else { "ltr" }));
                    let spans = t.logical_spans();
                    for (r, row) in table_rows(t).iter().enumerate() {
                        body.push_str("<tr>");
                        for (c, cell) in row.iter().enumerate() {
                            let span = spans.iter().find(|s| (s.row..s.row + s.rows).contains(&r) && (s.col..s.col + s.cols).contains(&c));
                            let size = match span {
                                Some(s) if (s.row, s.col) != (r, c) => continue,
                                Some(s) => format!(" rowspan=\"{}\" colspan=\"{}\"", s.rows, s.cols),
                                None => String::new(),
                            };
                            body.push_str(&format!("<td{size}>{}</td>", esc(cell).replace('\n', "<br>")));
                        }
                        body.push_str("</tr>\n");
                    }
                    body.push_str("</table>\n");
                }
                Block::Image(_) => {}
            }
        }
        body.push_str("</section>\n");
    }
    let rtl = pages.iter().filter(|p| p.1.rtl).count() * 2 > pages.len();
    let (lang, dir) = if rtl { ("ar", "rtl") } else { ("en", "ltr") };
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\" dir=\"{dir}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Recognized text</title>\n<style>body{{font-family:Arial,sans-serif;line-height:1.6;max-width:50rem;margin:2rem auto;padding:0 1rem}}h1{{font-size:1.5rem}}h2{{font-size:1.2rem}}table{{border-collapse:collapse;margin:1rem 0}}td{{border:1px solid #888;padding:.3rem .6rem;vertical-align:top}}section+section{{border-top:1px solid #ccc;margin-top:2rem}}</style>\n</head>\n<body>\n{body}</body>\n</html>\n"
    )
}
