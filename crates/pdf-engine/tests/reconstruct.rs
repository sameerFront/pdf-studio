//! PDF → Word / Excel / PowerPoint with real engines.
//!
//! Fixtures are real browser-made PDFs (Edge headless, the same renderer as the
//! HTML → PDF tool) and Arabic PDFs from the text → PDF tool. Every output is opened by
//! an **independent reader — LibreOffice** — and the text / cell values it reads are
//! compared with the source. When Edge or LibreOffice is missing the test prints
//! `SKIPPED (engine missing)` and the report must list it as NOT RUN.

mod common;
use common::*;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use pdf_engine::engines::EngineSet;
use pdf_engine::ops::convert::{self, TextToPdfOptions};
use pdf_engine::ops::html::{self, HtmlOptions};
use pdf_engine::ops::reconstruct::{self as rc, ExcelContent, ExcelOptions, PptMode, PptOptions, SheetMode, WordOptions};

fn engines() -> EngineSet {
    EngineSet::discover(engines_dir().parent().unwrap(), None, None)
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

const P1: &str = "Sales grew steadily during the third quarter as new regional partners joined the programme and existing customers renewed their annual contracts ahead of schedule.";
const P2: &str = "The operations team reduced delivery times by consolidating two warehouses into a single automated facility near the main distribution hub.";
const COL_A: &str = "Left column text explains the methodology used for every regional estimate in this report.";
const COL_B: &str = "Right column text lists the assumptions that were reviewed by the finance committee.";
const AR: &str = "يعرض هذا التقرير نتائج الربع الثالث بالتفصيل";

fn report_html() -> String {
    let mut png = std::io::Cursor::new(Vec::new());
    pdf_engine::fixtures::quadrant_image(160, 100).write_to(&mut png, image::ImageFormat::Png).unwrap();
    format!(
        r#"<html><head><style>body{{font-family:Arial;font-size:12pt}} td,th{{border:1px solid #000;padding:4px 10px}} table{{border-collapse:collapse}} .cols{{columns:2;column-gap:40px}}</style></head><body>
<h1>Quarterly Report</h1>
<p>{P1}</p>
<p>{P2}</p>
<table><tr><th>Region</th><th>Units</th><th>Share</th></tr><tr><td>North</td><td>1,250</td><td>12.5%</td></tr><tr><td>South</td><td>980</td><td>9.8%</td></tr><tr><td>West</td><td>(40)</td><td>0.4%</td></tr></table>
<p><img src="data:image/png;base64,{}" width="160" height="100"></p>
<div class="cols"><p>{COL_A}</p><p>{COL_B}</p></div>
<p dir="rtl" lang="ar" style="font-family:'Segoe UI'">{AR}</p>
</body></html>"#,
        b64(&png.into_inner())
    )
}

fn make_report(env: &Env, edge: &Path) -> PathBuf {
    let out = env.path("report.pdf");
    let o = HtmlOptions { page_width_mm: 210.0, page_height_mm: 297.0, margin_mm: 15.0, landscape: false };
    html::html_to_pdf(edge, &report_html(), &o, &out, &env.ctx).unwrap();
    out
}

/// Convert with LibreOffice (independent reader) into `format`; returns the produced file.
fn lo_convert(so: &Path, env: &Env, input: &Path, format: &str, ext: &str) -> PathBuf {
    let profile = env.path(&format!("lo-profile-{ext}"));
    std::fs::create_dir_all(&profile).unwrap();
    let url = format!("file:///{}", profile.display().to_string().replace('\\', "/"));
    let outdir = env.path(&format!("lo-{ext}"));
    std::fs::create_dir_all(&outdir).unwrap();
    let st = Command::new(so)
        .args([&format!("-env:UserInstallation={url}"), "--headless", "--norestore", "--nolockcheck", "--convert-to", format, "--outdir"])
        .arg(&outdir)
        .arg(input)
        .status()
        .unwrap();
    assert!(st.success(), "LibreOffice conversion failed");
    let p = outdir.join(format!("{}.{ext}", input.file_stem().unwrap().to_string_lossy()));
    assert!(p.is_file(), "LibreOffice produced no {ext}");
    p
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn part(path: &Path, name: &str) -> String {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn word_reconstruction_is_editable_and_read_back_by_libreoffice() {
    let set = engines();
    let (Some(edge), Some(so)) = (set.edge.clone(), set.soffice.clone()) else {
        eprintln!("SKIPPED (engine missing): Edge or LibreOffice");
        return;
    };
    let env = Env::new();
    let pdf = make_report(&env, &edge);
    let out = env.path("report.docx");
    let (o, rep) = rc::pdf_to_word(&pdf, None, &WordOptions { pages: String::new(), include_images: true }, &out, &env.ctx).unwrap();
    assert!(o.warnings.iter().any(|w| w.contains("approximately")));
    assert_eq!((rep.tables, rep.images), (1, 1), "{rep:?}");
    assert!(rep.headings >= 1, "{rep:?}");

    // Structure: real paragraphs (wrapped lines merged), a real table, a picture, RTL.
    let xml = part(&out, "word/document.xml");
    assert!(xml.contains(r#"<w:pStyle w:val="Heading1"/>"#));
    assert_eq!(xml.matches("<w:tbl>").count(), 1);
    assert_eq!(xml.matches("<w:tr>").count(), 4);
    assert!(xml.contains("<w:drawing>"));
    assert!(xml.contains("<w:bidi/>"), "Arabic paragraph is right-to-left");
    let p1_para = xml.split("</w:p>").find(|p| p.contains("third quarter")).unwrap();
    assert!(p1_para.contains("ahead of schedule"), "a wrapped PDF paragraph becomes one Word paragraph");

    // Independent read-back: LibreOffice opens the DOCX and exports plain text.
    let txt = std::fs::read_to_string(lo_convert(&so, &env, &out, "txt:Text (encoded):UTF8", "txt")).unwrap();
    let t = norm(&txt);
    for want in ["Quarterly Report", P1, P2, "Region", "North", "1,250", "12.5%", COL_A, COL_B, AR] {
        assert!(t.contains(&norm(want)), "LibreOffice text lacks {want:?}\n---\n{t}");
    }
    let pos = |s: &str| t.find(&norm(s)).unwrap();
    assert!(pos("Quarterly Report") < pos(P1) && pos(P1) < pos(P2) && pos(P2) < pos("Region"));
    assert!(pos(COL_A) < pos(COL_B), "two-column text keeps column order");
}

#[test]
fn excel_tables_have_typed_cells_read_back_by_libreoffice() {
    let set = engines();
    let (Some(edge), Some(so)) = (set.edge.clone(), set.soffice.clone()) else {
        eprintln!("SKIPPED (engine missing): Edge or LibreOffice");
        return;
    };
    let env = Env::new();
    let pdf = make_report(&env, &edge);
    let out = env.path("tables.xlsx");
    let (_, rep) = rc::pdf_to_excel(
        &pdf,
        None,
        &ExcelOptions {
            pages: String::new(),
            content: ExcelContent::Tables,
            sheets: SheetMode::PerTable,
            tables: vec![],
            manual_pages: vec![],
        },
        &out,
        &env.ctx,
    )
    .unwrap();
    assert_eq!((rep.tables, rep.sheets), (1, 1), "{rep:?}");
    let sheet = part(&out, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<v>1250</v>") && sheet.contains("<v>-40</v>"), "numbers are numeric cells");
    assert!(sheet.contains(r#"s="2"><v>0.125</v>"#), "percentages keep their meaning");
    assert!(!sheet.contains("<f>"), "never formulas");

    let csv = std::fs::read_to_string(lo_convert(&so, &env, &out, "csv", "csv")).unwrap();
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!(rows[0], "Region,Units,Share");
    // CSV holds the displayed value; the cell itself is the number 0.125 with a % format.
    assert_eq!(rows[1], "North,1250,12.5%");
    assert_eq!(rows[3], "West,-40,0.4%");

    // Text mode keeps the prose too; a PDF without tables is refused in tables mode.
    let all = env.path("all.xlsx");
    let (_, r2) = rc::pdf_to_excel(
        &pdf,
        None,
        &ExcelOptions {
            pages: String::new(),
            content: ExcelContent::TablesAndText,
            sheets: SheetMode::PerPage,
            tables: vec![],
            manual_pages: vec![],
        },
        &all,
        &env.ctx,
    )
    .unwrap();
    assert!(r2.paragraphs > 3);
    assert!(part(&all, "xl/worksheets/sheet1.xml").contains("Quarterly Report"));
    let plain = env.write("plain.pdf", &pdf_engine::fixtures::labeled("No table here", 1));
    let e = rc::pdf_to_excel(
        &plain,
        None,
        &ExcelOptions {
            pages: String::new(),
            content: ExcelContent::Tables,
            sheets: SheetMode::PerPage,
            tables: vec![],
            manual_pages: vec![],
        },
        &env.path("x.xlsx"),
        &env.ctx,
    )
    .unwrap_err();
    assert!(e.to_string().contains("no tables"), "{e}");
}

#[test]
fn merged_and_wrapped_cells_survive_in_excel_and_word() {
    let Some(edge) = engines().edge.clone() else {
        eprintln!("SKIPPED (engine missing): Edge");
        return;
    };
    let env = Env::new();
    let pdf = env.path("merged.pdf");
    let o = HtmlOptions { page_width_mm: 210.0, page_height_mm: 297.0, margin_mm: 15.0, landscape: false };
    let html = r#"<html><head><style>body{font-family:Arial;font-size:12pt} td,th{border:1px solid #000;padding:4px 10px} table{border-collapse:collapse}</style></head><body>
<table><tr><th colspan="2">Heading over two</th><th>Units</th></tr><tr><td rowspan="2">North</td><td>first line<br>second line</td><td>10</td></tr><tr><td>b</td><td>20</td></tr></table></body></html>"#;
    html::html_to_pdf(&edge, html, &o, &pdf, &env.ctx).unwrap();
    let opts = |tables| ExcelOptions {
        pages: String::new(),
        content: ExcelContent::Tables,
        sheets: SheetMode::PerTable,
        tables,
        manual_pages: vec![],
    };
    let out = env.path("m.xlsx");
    rc::pdf_to_excel(&pdf, None, &opts(vec![]), &out, &env.ctx).unwrap();
    let sheet = part(&out, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains(r#"<mergeCells count="2"><mergeCell ref="A1:B1"/><mergeCell ref="A2:A3"/></mergeCells>"#), "{sheet}");
    assert!(sheet.contains("first line\nsecond line"), "{sheet}");
    let docx = env.path("m.docx");
    rc::pdf_to_word(&pdf, None, &WordOptions { pages: String::new(), include_images: false }, &docx, &env.ctx).unwrap();
    let doc = part(&docx, "word/document.xml");
    assert!(doc.contains(r#"<w:gridSpan w:val="2"/>"#) && doc.contains(r#"<w:vMerge w:val="restart"/>"#), "{doc}");

    // The user corrects the columns: one boundary only.
    let found = rc::list_tables(&pdf, None, 1, None).unwrap();
    assert_eq!((found.len(), found[0].columns.len(), found[0].rows.len()), (1, 2, 3));
    let t = &found[0];
    let fixed = rc::ManualTable { page: 1, x: t.x, y: t.y, width: t.width, height: t.height, columns: vec![t.columns[1]] };
    rc::pdf_to_excel(&pdf, None, &opts(vec![fixed]), &out, &env.ctx).unwrap();
    let sheet = part(&out, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains(r#"<c r="B3"><v>20</v>"#) && !sheet.contains("mergeCells"), "{sheet}");
    // The user removed the only table.
    let none = ExcelOptions { manual_pages: vec![1], ..opts(vec![]) };
    assert!(rc::pdf_to_excel(&pdf, None, &none, &out, &env.ctx).unwrap_err().to_string().contains("no tables"));
}

#[test]
fn powerpoint_editable_text_over_background_read_back_by_libreoffice() {
    let set = engines();
    let (Some(edge), Some(so)) = (set.edge.clone(), set.soffice.clone()) else {
        eprintln!("SKIPPED (engine missing): Edge or LibreOffice");
        return;
    };
    let env = Env::new();
    let pdf = make_report(&env, &edge);
    let pages = labels(&pdf, None).len();
    let out = env.path("deck.pptx");
    let (_, rep) =
        rc::pdf_to_powerpoint(&pdf, None, &PptOptions { pages: String::new(), mode: PptMode::Editable }, &out, &env.ctx).unwrap();
    assert_eq!(rep.slides, pages);
    let slide = part(&out, "ppt/slides/slide1.xml");
    assert!(slide.contains(r#"txBox="1""#) && slide.contains("<a:t>Quarterly </a:t>"), "text is in real text boxes");
    assert!(slide.contains("<p:pic>"), "graphics are kept as the slide background");

    // Independent: LibreOffice Impress opens the deck; its PDF export contains the text.
    let back = lo_convert(&so, &env, &out, "pdf", "pdf");
    let text = norm(&labels(&back, None).join(" "));
    for want in ["Quarterly Report", "Region", "North", "1,250"] {
        assert!(text.contains(want), "slides lack {want:?}: {text}");
    }
    assert_eq!(labels(&back, None).len(), pages, "one slide per page");

    // Image-only mode is explicit and has no text boxes.
    let img = env.path("img.pptx");
    let (o, _) = rc::pdf_to_powerpoint(&pdf, None, &PptOptions { pages: "1".into(), mode: PptMode::ImageOnly }, &img, &env.ctx).unwrap();
    assert!(o.warnings.iter().any(|w| w.contains("not editable")));
    assert!(!part(&img, "ppt/slides/slide1.xml").contains("txBox"));
}

#[test]
fn arabic_text_pdf_round_trips_in_logical_order() {
    let set = engines();
    let Some(so) = set.soffice.clone() else {
        eprintln!("SKIPPED (engine missing): LibreOffice");
        return;
    };
    let env = Env::new();
    let src = "مرحبا بكم في برنامج الملفات\nرقم الفاتورة 2024 بتاريخ اليوم\nهذا سطر ثالث للاختبار";
    let pdf = env.path("ar.pdf");
    let o = TextToPdfOptions { page_width_pt: 595.0, page_height_pt: 842.0, margin_pt: 56.0, font_size: 16.0, line_spacing: 1.6 };
    convert::text_string_to_pdf(src, &o, &pdf, &env.ctx).unwrap();
    let out = env.path("ar.docx");
    rc::pdf_to_word(&pdf, None, &WordOptions { pages: String::new(), include_images: true }, &out, &env.ctx).unwrap();
    let txt = norm(&std::fs::read_to_string(lo_convert(&so, &env, &out, "txt:Text (encoded):UTF8", "txt")).unwrap());
    for line in src.lines() {
        assert!(txt.contains(&norm(line)), "missing {line:?} in {txt:?}");
    }
    assert!(part(&out, "word/document.xml").contains("<w:bidi/>"));
}

#[test]
fn scanned_pages_are_never_passed_off_as_editable() {
    let env = Env::new();
    // Image-only PDF (a rendered page wrapped as a picture).
    let text = env.write("t.pdf", &pdf_engine::fixtures::labeled("Scanned", 1));
    let dir = env.path("img");
    std::fs::create_dir_all(&dir).unwrap();
    let po = convert::PdfToImagesOptions {
        format: convert::RasterFormat::Png,
        dpi: 100.0,
        jpeg_quality: 90,
        transparent: false,
        pages: String::new(),
    };
    let png = convert::pdf_to_images(&text, None, &po, &dir, "s", &env.ctx).unwrap().files[0].0.clone();
    let scan = env.path("scan.pdf");
    let io = convert::ImagesToPdfOptions {
        page_size: convert::ImagePageSize::A4,
        orientation: convert::Orientation::Portrait,
        margin_pt: 0.0,
        fit: convert::FitMode::Contain,
    };
    convert::images_to_pdf(&[png], &io, &scan, &env.ctx).unwrap();
    let e = rc::pdf_to_word(&scan, None, &WordOptions { pages: String::new(), include_images: true }, &env.path("s.docx"), &env.ctx)
        .unwrap_err();
    assert!(e.to_string().contains("OCR"), "{e}");
    let e =
        rc::pdf_to_powerpoint(&scan, None, &PptOptions { pages: String::new(), mode: PptMode::Editable }, &env.path("s.pptx"), &env.ctx)
            .unwrap_err();
    assert!(e.to_string().contains("image-only"), "{e}");
    let (o, _) =
        rc::pdf_to_powerpoint(&scan, None, &PptOptions { pages: String::new(), mode: PptMode::ImageOnly }, &env.path("i.pptx"), &env.ctx)
            .unwrap();
    assert!(o.warnings.iter().any(|w| w.contains("not editable")));
}
