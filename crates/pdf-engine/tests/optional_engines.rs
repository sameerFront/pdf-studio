//! Real tests for the optional engines (Tesseract OCR, LibreOffice). When an engine is not
//! installed the test prints `SKIPPED (engine missing)` and returns; the test report must then
//! list it as NOT RUN.

mod common;
use common::*;

use std::io::Write;
use std::path::{Path, PathBuf};

use pdf_engine::engines::EngineSet;
use pdf_engine::ops::convert::{
    self, FitMode, ImagePageSize, ImagesToPdfOptions, Orientation, PdfToImagesOptions, RasterFormat, TextToPdfOptions,
};
use pdf_engine::ops::image_text::{self, TextFormat};
use pdf_engine::ops::{html, ocr, office, organize};
use pdf_engine::verify::verify_pdf;

fn engines() -> EngineSet {
    EngineSet::discover(engines_dir().parent().unwrap(), None, None)
}

/// Render a text PDF to a PNG and wrap it as an image-only ("scanned") PDF.
fn make_scan(env: &Env, name: &str, text: &str) -> (PathBuf, PathBuf) {
    let src = env.path(&format!("{name}-text.pdf"));
    let o = TextToPdfOptions { page_width_pt: 595.0, page_height_pt: 842.0, margin_pt: 56.0, font_size: 22.0, line_spacing: 1.4 };
    convert::text_string_to_pdf(text, &o, &src, &env.ctx).unwrap();
    let dir = env.path(&format!("{name}-img"));
    std::fs::create_dir_all(&dir).unwrap();
    let po = PdfToImagesOptions { format: RasterFormat::Png, dpi: 200.0, jpeg_quality: 90, transparent: false, pages: "".into() };
    let img = convert::pdf_to_images(&src, None, &po, &dir, name, &env.ctx).unwrap().files[0].0.clone();
    let scan = env.path(&format!("{name}-scan.pdf"));
    let io = ImagesToPdfOptions { page_size: ImagePageSize::A4, orientation: Orientation::Portrait, margin_pt: 0.0, fit: FitMode::Contain };
    convert::images_to_pdf(std::slice::from_ref(&img), &io, &scan, &env.ctx).unwrap();
    (scan, img)
}

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|w| !w.is_empty()).collect()
}

fn recall(expected: &str, got: &str) -> f32 {
    let g = words(got);
    let e = words(expected);
    e.iter().filter(|w| g.contains(w)).count() as f32 / e.len() as f32
}

const EN: &str = "Quarterly invoice for the offline archive\nTotal amount due within thirty days";
const AR: &str = "مرحبا بكم في برنامج الملفات\nهذا نص عربي للتعرف الضوئي";

#[test]
fn ocr_pdf_makes_scan_searchable_and_skips_text_pages() {
    let set = engines();
    let Some(tess) = set.tesseract.clone() else {
        eprintln!("SKIPPED (engine missing): Tesseract");
        return;
    };
    let env = Env::new();
    let q = qpdf();
    let (scan, _) = make_scan(&env, "en", EN);
    assert!(labels(&scan, None)[0].is_empty(), "fixture must be image-only");
    let text_page = env.write("t.pdf", &pdf_engine::fixtures::labeled("Native", 1));
    let mixed = env.path("mixed.pdf");
    organize::merge(
        &q,
        &[organize::MergeInput { source: src(&scan), pages: None }, organize::MergeInput { source: src(&text_page), pages: None }],
        &mixed,
        &env.ctx,
    )
    .unwrap();
    let out = env.path("ocr.pdf");
    let oo = ocr::OcrOptions { languages: "eng".into(), dpi: 300.0, pages: "".into(), skip_text_pages: true };
    let r = ocr::ocr_pdf(&q, &tess, set.tessdata.as_deref(), &src(&mixed), &oo, &out, &env.ctx).unwrap();
    assert!(r.warnings.iter().any(|w| w.contains("already contained text")));
    verify_pdf(&q, &out, None, Some(2), &env.ctx).unwrap();
    let t = labels(&out, None);
    let rc = recall(EN, &t[0]);
    eprintln!("EN OCR word recall: {:.2} — {:?}", rc, t[0]);
    assert!(rc >= 0.9, "recall {rc}: {}", t[0]);
    assert_eq!(t[1], "Native1", "text page unchanged, no duplicate OCR text");
    // Visual appearance unchanged: OCR layer is invisible.
    let px = |p: &Path| {
        pdf_engine::pdfium::with(|pd| {
            let d = pdf_engine::pdfium::open(pd, p, None)?;
            pdf_engine::pdfium::render_page(&d, 0, pdf_engine::pdfium::RenderOptions { dpi: 36.0, ..Default::default() })
        })
        .unwrap()
        .to_rgb8()
    };
    let (a, b) = (px(&mixed), px(&out));
    let diff = a.pixels().zip(b.pixels()).filter(|(x, y)| x.0.iter().zip(y.0.iter()).any(|(p, q)| p.abs_diff(*q) > 40)).count();
    assert!((diff as f32) < a.pixels().count() as f32 * 0.002, "OCR layer changed the appearance ({diff} px)");
}

#[test]
fn arabic_ocr_and_scanned_pdf_to_text() {
    let set = engines();
    let Some(tess) = set.tesseract.clone() else {
        eprintln!("SKIPPED (engine missing): Tesseract");
        return;
    };
    if !set.tesseract_languages().contains(&"ara".to_string()) {
        eprintln!("SKIPPED (engine missing): Tesseract Arabic data");
        return;
    }
    let env = Env::new();
    let (scan_ar, _) = make_scan(&env, "ar", AR);
    let (scan_en, _) = make_scan(&env, "en", EN);
    let q = qpdf();
    let both = env.path("both.pdf");
    organize::merge(
        &q,
        &[organize::MergeInput { source: src(&scan_en), pages: None }, organize::MergeInput { source: src(&scan_ar), pages: None }],
        &both,
        &env.ctx,
    )
    .unwrap();
    let out = env.path("scan.txt");
    let oo = ocr::OcrOptions { languages: "ara+eng".into(), dpi: 300.0, pages: "".into(), skip_text_pages: false };
    let r = ocr::scanned_pdf_to_text(&tess, set.tessdata.as_deref(), &both, None, &oo, &out, &env.ctx).unwrap();
    assert!(r.warnings.iter().all(|w| w.starts_with("handwriting")), "{:?}", r.warnings);
    let text = std::fs::read_to_string(&out).unwrap();
    let p1 = text.find("----- Page 1 -----").unwrap();
    let p2 = text.find("----- Page 2 -----").unwrap();
    assert!(p1 < p2, "page order");
    let (en_part, ar_part) = text.split_at(p2);
    let rec_en = recall(EN, en_part);
    let rec_ar = recall(AR, ar_part);
    eprintln!("scanned-pdf-to-text recall EN {rec_en:.2} AR {rec_ar:.2}\nAR text: {ar_part}");
    assert!(rec_en >= 0.9, "EN recall {rec_en}");
    assert!(rec_ar >= 0.95, "AR recall {rec_ar}: {ar_part}");
    // Arabic searchable PDF
    let out_pdf = env.path("ar-ocr.pdf");
    let oo = ocr::OcrOptions { languages: "ara".into(), dpi: 300.0, pages: "".into(), skip_text_pages: true };
    ocr::ocr_pdf(&q, &tess, set.tessdata.as_deref(), &src(&scan_ar), &oo, &out_pdf, &env.ctx).unwrap();
    let t = labels(&out_pdf, None).join(" ");
    let found = ["مرحبا", "برنامج", "عربي"].iter().filter(|w| t.contains(*w)).count();
    eprintln!("Arabic searchable PDF text: {t}");
    assert!(found >= 2, "Arabic words searchable in the OCR layer: {t}");
    // unknown language rejected before running
    let bad = ocr::OcrOptions { languages: "xyz".into(), dpi: 300.0, pages: "".into(), skip_text_pages: true };
    assert_eq!(
        ocr::ocr_pdf(&q, &tess, set.tessdata.as_deref(), &src(&scan_ar), &bad, &env.path("x.pdf"), &env.ctx).unwrap_err().code(),
        "ENGINE_MISSING"
    );
}

/// Dates and numbers in Arabic-Indic digits, which Tesseract alone misreads, must be exact
/// in the text output and in the searchable PDF layer.
#[test]
fn arabic_dates_are_exact_with_the_windows_recognizer() {
    let set = engines();
    let Some(tess) = set.tesseract.clone() else {
        eprintln!("SKIPPED (engine missing): Tesseract");
        return;
    };
    if !set.tesseract_languages().contains(&"ara".to_string()) || !pdf_engine::winocr::is_available("ar") {
        eprintln!("SKIPPED (engine missing): Arabic recognizers");
        return;
    }
    let env = Env::new();
    let text = "مكتبة المدينة العامة\nالتاريخ ٢٠٢٤/٠٥/١٧\nمواعيد الدوام من الساعة ٠٨٣٠ حتى الساعة ١٤٠٠\nعدد الكتب ٦٣٩٥";
    let (scan, img) = make_scan(&env, "dates", text);
    let out = env.path("dates.txt");
    image_text::images_to_text(&qpdf(), &tess, set.tessdata.as_deref(), &[img], "eng+ara", TextFormat::Txt, &out, &env.ctx).unwrap();
    let got = std::fs::read_to_string(&out).unwrap();
    eprintln!("{got}");
    for w in ["٢٠٢٤/٠٥/١٧", "٠٨٣٠", "١٤٠٠"] {
        assert!(got.contains(w), "{w} missing in: {got}");
    }
    // A number that cannot be read must be marked, never guessed.
    assert!(got.contains("الكتب ٦٣٩٥") || got.contains("الكتب [?]"), "{got}");
    assert!(recall(text, &got) >= 0.9, "{got}");
    let pdf = env.path("dates.pdf");
    let oo = ocr::OcrOptions { languages: "eng+ara".into(), dpi: 200.0, pages: "".into(), skip_text_pages: true };
    let q = qpdf();
    ocr::ocr_pdf(&q, &tess, set.tessdata.as_deref(), &src(&scan), &oo, &pdf, &env.ctx).unwrap();
    verify_pdf(&q, &pdf, None, Some(1), &env.ctx).unwrap();
    let layer = labels(&pdf, None).join("\n");
    eprintln!("layer: {layer}");
    assert!(recall(text, &layer) >= 0.9, "{layer}");
    assert!(layer.contains("٢٠٢٤/٠٥/١٧") && layer.contains("٠٨٣٠"), "{layer}");
}

#[test]
fn image_to_text_with_exif_handling() {
    let set = engines();
    let Some(tess) = set.tesseract.clone() else {
        eprintln!("SKIPPED (engine missing): Tesseract");
        return;
    };
    let env = Env::new();
    let (_, img) = make_scan(&env, "img", EN);
    let out = env.path("img.txt");
    image_text::images_to_text(&qpdf(), &tess, set.tessdata.as_deref(), &[img], "eng", TextFormat::Txt, &out, &env.ctx).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    let rc = recall(EN, &text);
    eprintln!("image-to-text recall {rc:.2}");
    assert!(rc >= 0.9, "{text}");
}

fn write_zip(path: &Path, files: &[(&str, &str)]) {
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in files {
        z.start_file(*name, opt).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn office_documents_convert_with_libreoffice() {
    let set = engines();
    let Some(so) = set.soffice.clone() else {
        eprintln!("SKIPPED (engine missing): LibreOffice");
        return;
    };
    let env = Env::new();
    let q = qpdf();
    // RTF
    let rtf = env.write("doc.rtf", br"{\rtf1\ansi{\fonttbl\f0\fswiss Helvetica;}\f0\pard Office fixture text.\par}");
    let out = env.path("rtf.pdf");
    office::office_to_pdf(&so, &rtf, &out, &env.ctx).unwrap();
    verify_pdf(&q, &out, None, Some(1), &env.ctx).unwrap();
    assert!(labels(&out, None)[0].contains("Office fixture text."));
    // DOCX with two pages (explicit page break) and Arabic text
    let docx = env.path("sample.docx");
    write_zip(
        &docx,
        &[
            (
                "[Content_Types].xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
            ),
            (
                "_rels/.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
            ),
            (
                "word/document.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>First page of the Word fixture</w:t></w:r></w:p><w:p><w:r><w:br w:type="page"/></w:r></w:p><w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>الصفحة الثانية</w:t></w:r></w:p></w:body></w:document>"#,
            ),
        ],
    );
    let out = env.path("docx.pdf");
    office::office_to_pdf(&so, &docx, &out, &env.ctx).unwrap();
    verify_pdf(&q, &out, None, Some(2), &env.ctx).unwrap();
    let t = labels(&out, None);
    assert!(t[0].contains("First page of the Word fixture"), "{t:?}");
    assert!(t[1].contains("الصفحة") || t[1].contains("ةحفصلا"), "Arabic on page 2: {t:?}");
    // XLSX with known cell values
    let xlsx = env.path("sample.xlsx");
    write_zip(
        &xlsx,
        &[
            (
                "[Content_Types].xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
            ),
            (
                "_rels/.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Amount</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Widget</t></is></c><c r="B2"><v>1234</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>Total</t></is></c><c r="B3"><f>B2*2</f><v>2468</v></c></row></sheetData></worksheet>"#,
            ),
        ],
    );
    let out = env.path("xlsx.pdf");
    office::office_to_pdf(&so, &xlsx, &out, &env.ctx).unwrap();
    verify_pdf(&q, &out, None, None, &env.ctx).unwrap();
    let t = labels(&out, None).join("\n");
    for v in ["Item", "Amount", "Widget", "1234", "Total", "2468"] {
        assert!(t.contains(v), "missing {v} in {t}");
    }
    // Original untouched, no lock files next to it, unsupported extension rejected.
    assert!(!env.dir.path().join(".~lock.sample.docx#").exists());
    let csv = env.write("x.csv", b"a,b");
    assert_eq!(office::office_to_pdf(&so, &csv, &env.path("c.pdf"), &env.ctx).unwrap_err().code(), "UNSUPPORTED_FORMAT");
}

/// Minimal OOXML package for tests.
fn package(path: &std::path::Path, parts: &[(&str, &str)]) {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in parts {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn powerpoint_converts_and_office_documents_cannot_reach_the_network() {
    let Some(so) = engines().soffice.clone() else {
        eprintln!("SKIPPED (engine missing): LibreOffice");
        return;
    };
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PKG: &str = "http://schemas.openxmlformats.org/package/2006";
    const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://127.0.0.1:{}/tracker.png", listener.local_addr().unwrap().port());
    let slide = |text: &str| {
        format!(
            r#"<?xml version="1.0"?><p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="T"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="900000" y="900000"/><a:ext cx="6000000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US" sz="2800"/><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp><p:pic><p:nvPicPr><p:cNvPr id="3" name="P"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:link="rId9"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="900000" y="2500000"/><a:ext cx="900000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic></p:spTree></p:cSld></p:sld>"#
        )
    };
    let rels = format!(
        r#"<Relationships xmlns="{PKG}/relationships"><Relationship Id="rId9" Type="{REL}/image" Target="{url}" TargetMode="External"/></Relationships>"#
    );
    let env = Env::new();
    let deck = env.path("deck.pptx");
    package(
        &deck,
        &[
            (
                "[Content_Types].xml",
                &format!(
                    r#"<Types xmlns="{PKG}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/><Override PartName="/ppt/slides/slide2.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#
                ),
            ),
            (
                "_rels/.rels",
                &format!(
                    r#"<Relationships xmlns="{PKG}/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#
                ),
            ),
            (
                "ppt/presentation.xml",
                &format!(
                    r#"<p:presentation {NS}><p:sldIdLst><p:sldId id="256" r:id="rId1"/><p:sldId id="257" r:id="rId2"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#
                ),
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                &format!(
                    r#"<Relationships xmlns="{PKG}/relationships"><Relationship Id="rId1" Type="{REL}/slide" Target="slides/slide1.xml"/><Relationship Id="rId2" Type="{REL}/slide" Target="slides/slide2.xml"/></Relationships>"#
                ),
            ),
            ("ppt/slides/slide1.xml", &slide("First slide مرحبا")),
            ("ppt/slides/slide2.xml", &slide("Second slide")),
            ("ppt/slides/_rels/slide1.xml.rels", &rels),
            ("ppt/slides/_rels/slide2.xml.rels", &rels),
        ],
    );
    let out = env.path("deck.pdf");
    office::office_to_pdf(&so, &deck, &out, &env.ctx).unwrap();
    let texts = labels(&out, None);
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("First slide") && texts[1].contains("Second slide"), "{texts:?}");
    assert!(listener.accept().is_err(), "LibreOffice contacted a server named in the document");
}

const FORMATS: [TextFormat; 5] = [TextFormat::Txt, TextFormat::Docx, TextFormat::Pdf, TextFormat::Xlsx, TextFormat::Html];

/// Export through LibreOffice and return the file as text.
fn read_back(so: &Path, env: &Env, file: &Path, filter: &str, ext: &str) -> String {
    let dir = env.path("read-back");
    let profile = env.path("lo-profile").to_string_lossy().replace('\\', "/");
    let ok = std::process::Command::new(so)
        .args([&format!("-env:UserInstallation=file:///{profile}"), "--headless", "--convert-to", filter, "--outdir"])
        .args([&dir, file])
        .output()
        .unwrap();
    assert!(ok.status.success());
    std::fs::read_to_string(dir.join(file.file_stem().unwrap()).with_extension(ext)).unwrap()
}

#[test]
fn image_text_is_saved_in_every_format() {
    let set = engines();
    let (Some(tess), Some(edge), Some(so)) = (set.tesseract.clone(), set.edge.clone(), set.soffice.clone()) else {
        eprintln!("SKIPPED (engine missing): Tesseract, Edge or LibreOffice");
        return;
    };
    let env = Env::new();
    let q = qpdf();
    let style = "<style>body{font:15pt Arial}table{border-collapse:collapse}td{border:1px solid #000;padding:6px 24px}</style>";
    let en = "<h1 style='font-size:30pt'>Stock report</h1><p>The warehouse counted every item in the first week of March, and the numbers below were checked twice before printing.</p>\
        <table><tr><td>Item</td><td>Amount</td></tr><tr><td>Paper</td><td>1250</td></tr><tr><td>Folders</td><td>320</td></tr></table><p>Second paragraph after the table.</p><p>Copy to:<br>Archive office<br>Second floor storage room<br>Front desk</p>";
    let ar = "<div dir=rtl><p>تقرير المخزن عن شهر مارس وفيه عدد المواد الموجودة في المستودع</p>\
        <table><tr><td>المادة</td><td>العدد</td></tr><tr><td>ورق</td><td>١٢٥٠</td></tr><tr><td>ملفات</td><td>٣٢٠</td></tr></table></div>";
    let mut images = Vec::new();
    for (name, body) in [("en", en), ("ar", ar)] {
        let pdf = env.path(&format!("{name}.pdf"));
        let o = html::HtmlOptions { page_width_mm: 210.0, page_height_mm: 297.0, margin_mm: 20.0, landscape: false };
        html::html_to_pdf(&edge, &format!("<meta charset=utf-8>{style}{body}"), &o, &pdf, &env.ctx).unwrap();
        let po = PdfToImagesOptions { format: RasterFormat::Png, dpi: 200.0, jpeg_quality: 90, transparent: false, pages: "".into() };
        images.push(convert::pdf_to_images(&pdf, None, &po, env.dir.path(), name, &env.ctx).unwrap().files[0].0.clone());
    }
    std::fs::create_dir_all(env.path("read-back")).unwrap();
    let mut out = Vec::new();
    for f in FORMATS {
        let file = env.path(&format!("result.{}", f.extension()));
        let r = image_text::images_to_text(&q, &tess, set.tessdata.as_deref(), &images, "eng+ara", f, &file, &env.ctx).unwrap();
        assert_eq!(r.files[0].0, file);
        out.push(file);
    }
    if let Some(dir) = std::env::var_os("PDF_STUDIO_KEEP_IMAGE_TEXT") {
        for f in out.iter().chain(&images) {
            std::fs::copy(f, Path::new(&dir).join(f.file_name().unwrap())).unwrap();
        }
    }
    let arabic = set.tessdata.as_deref().is_some_and(|d| d.join("ara.traineddata").is_file()) && pdf_engine::winocr::is_available("ar");
    let want = |t: &str, what: &str| {
        for w in ["Stock report", "Second paragraph after the table", "Folders", "1250"] {
            assert!(t.contains(w), "{what} lacks {w:?}\n{t}");
        }
        if arabic {
            for w in ["المستودع", "المادة", "ملفات", "١٢٥٠", "٣٢٠"] {
                assert!(t.contains(w), "{what} lacks {w}\n{t}");
            }
        }
    };
    let text = std::fs::read_to_string(&out[0]).unwrap();
    want(&text, "txt");

    let doc = read_back(&so, &env, &out[1], "txt:Text (encoded):UTF8", "txt");
    want(&doc, "docx");
    assert!(doc.contains("checked twice before printing."), "wrapped lines become one paragraph\n{doc}");
    assert!(doc.lines().any(|l| l.trim() == "Archive office"), "lines of a list stay apart\n{doc}");
    let mut xml = String::new();
    std::io::Read::read_to_string(
        &mut zip::ZipArchive::new(std::fs::File::open(&out[1]).unwrap()).unwrap().by_name("word/document.xml").unwrap(),
        &mut xml,
    )
    .unwrap();
    assert_eq!(xml.matches("<w:tbl>").count(), 2, "both tables are real tables");
    assert!(xml.contains("Heading1") && xml.contains("<w:bidi/>"));

    verify_pdf(&q, &out[2], None, Some(2), &env.ctx).unwrap();
    want(&labels(&out[2], None).join("\n"), "pdf");
    // The page still shows the picture.
    let po = PdfToImagesOptions { format: RasterFormat::Png, dpi: 60.0, jpeg_quality: 90, transparent: false, pages: "1".into() };
    let shown = convert::pdf_to_images(&out[2], None, &po, &env.path("read-back"), "shown", &env.ctx).unwrap().files[0].0.clone();
    let shown = image::open(shown).unwrap().to_luma8();
    let original =
        image::open(&images[0]).unwrap().resize_exact(shown.width(), shown.height(), image::imageops::FilterType::Triangle).to_luma8();
    let diff: f64 = shown.pixels().zip(original.pixels()).map(|(a, b)| f64::from(a.0[0].abs_diff(b.0[0]))).sum::<f64>()
        / f64::from(shown.width() * shown.height());
    assert!(diff < 4.0, "the picture changed: {diff}");

    let csv = read_back(&so, &env, &out[3], "csv:Text - txt - csv (StarCalc):44,34,76,1,,0,false,true,false", "csv");
    assert!(csv.contains("Item,Amount") && csv.contains("Paper,1250") && csv.contains("Folders,320"), "{csv}");

    let page = std::fs::read_to_string(&out[4]).unwrap();
    want(&page, "html");
    assert!(page.contains("<td>Paper</td><td>1250</td>") && page.contains("dir=\"rtl\""), "{page}");

    // A picture without text is refused instead of giving an empty document.
    let blank = env.path("blank.png");
    image::RgbImage::from_pixel(1600, 60, image::Rgb([255; 3])).save(&blank).unwrap();
    let blank = [blank];
    let run = |f, name: &str| image_text::images_to_text(&q, &tess, set.tessdata.as_deref(), &blank, "eng", f, &env.path(name), &env.ctx);
    assert_eq!(run(TextFormat::Docx, "b.docx").unwrap_err().code(), "INVALID_INPUT");
    assert!(run(TextFormat::Pdf, "b.pdf").unwrap().warnings.iter().any(|w| w.contains("no text was found")));
}

/// A person's own picture: `PDF_STUDIO_OWN_IMAGE=<file> PDF_STUDIO_KEEP_IMAGE_TEXT=<folder>`.
#[test]
fn own_image_in_every_format() {
    let set = engines();
    let (Some(img), Some(dir), Some(tess)) =
        (std::env::var_os("PDF_STUDIO_OWN_IMAGE"), std::env::var_os("PDF_STUDIO_KEEP_IMAGE_TEXT"), set.tesseract.clone())
    else {
        eprintln!("SKIPPED (set PDF_STUDIO_OWN_IMAGE)");
        return;
    };
    let env = Env::new();
    for f in FORMATS {
        let out = Path::new(&dir).join(format!("own.{}", f.extension()));
        image_text::images_to_text(&qpdf(), &tess, set.tessdata.as_deref(), &[PathBuf::from(&img)], "eng+ara", f, &out, &env.ctx).unwrap();
    }
}
