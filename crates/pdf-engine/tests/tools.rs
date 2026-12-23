//! Real-engine integration tests for convert / security / edit / optimize tools.

mod common;
use common::*;

use pdf_engine::fixtures;
use pdf_engine::ops::{convert, optimize, overlay, security};
use pdf_engine::qpdf::{Permission, Secret, Source};
use pdf_engine::verify::{verify_image, verify_pdf};

#[test]
fn images_to_pdf_order_orientation_and_alpha() {
    let env = Env::new();
    let q = qpdf();
    let landscape = env.path("wide.png");
    image::DynamicImage::ImageRgb8(fixtures::quadrant_image(400, 200)).save(&landscape).unwrap();
    let portrait = env.path("tall.jpg");
    image::DynamicImage::ImageRgb8(fixtures::quadrant_image(200, 400)).save(&portrait).unwrap();
    // transparent PNG
    let alpha = env.path("alpha.png");
    image::RgbaImage::from_pixel(50, 50, image::Rgba([255, 0, 0, 0])).save(&alpha).unwrap();
    let out = env.path("imgs.pdf");
    let o = convert::ImagesToPdfOptions {
        page_size: convert::ImagePageSize::A4,
        orientation: convert::Orientation::Auto,
        margin_pt: 20.0,
        fit: convert::FitMode::Contain,
    };
    let r = convert::images_to_pdf(&[landscape.clone(), portrait.clone(), alpha.clone()], &o, &out, &env.ctx).unwrap();
    assert_eq!(r.files[0].1, 3);
    verify_pdf(&q, &out, None, Some(3), &env.ctx).unwrap();
    let sizes = pdf_engine::pdfium::with(|p| Ok(pdf_engine::pdfium::page_sizes(&pdf_engine::pdfium::open(p, &out, None)?))).unwrap();
    assert!(sizes[0].0 > sizes[0].1, "landscape image -> landscape page");
    assert!(sizes[1].0 < sizes[1].1, "portrait image -> portrait page");
    // render page 1 and check the quadrant colours (orientation preserved)
    let img = pdf_engine::pdfium::with(|p| {
        let d = pdf_engine::pdfium::open(p, &out, None)?;
        pdf_engine::pdfium::render_page(&d, 0, pdf_engine::pdfium::RenderOptions { dpi: 72.0, ..Default::default() })
    })
    .unwrap()
    .to_rgb8();
    let (w, h) = img.dimensions();
    let tl = img.get_pixel(w / 4, h / 2 - h / 8).0;
    assert!(tl[0] > 180 && tl[1] < 80, "top-left quadrant should be red, got {tl:?}");
    // transparent page composited on white
    let p3 = pdf_engine::pdfium::with(|p| {
        let d = pdf_engine::pdfium::open(p, &out, None)?;
        pdf_engine::pdfium::render_page(&d, 2, pdf_engine::pdfium::RenderOptions { dpi: 72.0, ..Default::default() })
    })
    .unwrap()
    .to_rgb8();
    let c = p3.get_pixel(p3.width() / 2, p3.height() / 2).0;
    assert!(c.iter().all(|v| *v > 240), "alpha must composite on white: {c:?}");
}

#[test]
fn images_to_pdf_rejects_bad_input() {
    let env = Env::new();
    let bad = env.write("x.png", b"not an image");
    let o = convert::ImagesToPdfOptions {
        page_size: convert::ImagePageSize::Image,
        orientation: convert::Orientation::Auto,
        margin_pt: 0.0,
        fit: convert::FitMode::Contain,
    };
    assert!(convert::images_to_pdf(&[bad], &o, &env.path("o.pdf"), &env.ctx).is_err());
    assert!(convert::images_to_pdf(&[], &o, &env.path("o.pdf"), &env.ctx).is_err());
}

#[test]
fn text_to_pdf_english_and_arabic_multipage() {
    let env = Env::new();
    let q = qpdf();
    let mut text = String::new();
    for i in 1..=120 {
        text.push_str(&format!("Line {i} of the English section.\n"));
    }
    text.push_str("مرحبا بالعالم\nهذا نص عربي للاختبار\n");
    let input = env.write("in.txt", text.as_bytes());
    let out = env.path("t.pdf");
    let o = convert::TextToPdfOptions { page_width_pt: 595.0, page_height_pt: 842.0, margin_pt: 50.0, font_size: 11.0, line_spacing: 1.3 };
    let r = convert::text_to_pdf(&input, &o, &out, &env.ctx).unwrap();
    assert!(r.files[0].1 >= 2, "should paginate");
    verify_pdf(&q, &out, None, Some(r.files[0].1), &env.ctx).unwrap();
    let texts = labels(&out, None);
    assert!(texts[0].contains("Line 1 of the English section."), "{}", &texts[0][..80.min(texts[0].len())]);
    let all = texts.join("\n");
    assert!(all.contains("Line 120 of the English section."));
    // Line order: line 2 must follow line 1
    let p1 = all.find("Line 1 of").unwrap();
    let p2 = all.find("Line 2 of").unwrap();
    assert!(p1 < p2);
    // Arabic text extracts exactly (no invented characters for multi-glyph clusters such
    // as letters drawn with separate dot glyphs): /ActualText + ToUnicode.
    let last = texts.last().unwrap();
    for ch in ['م', 'ر', 'ح', 'ب', 'ع', 'ل'] {
        assert!(last.contains(ch), "missing Arabic char {ch} in {last}");
    }
    let arabic_or_space = |c: char| ('\u{600}'..='\u{6ff}').contains(&c) || c.is_whitespace();
    assert!(last.chars().all(|c| c.is_ascii() || arabic_or_space(c)), "unexpected characters in {last:?}");
    for word in ["مرحبا", "بالعالم", "للاختبار"] {
        let reversed: String = word.chars().rev().collect();
        assert!(last.contains(word) || last.contains(&reversed), "word {word} not extracted intact from {last:?}");
    }
    let bad = env.write("bad.txt", &[0xff, 0xfe, 0x00, 0xd8]);
    assert_eq!(convert::text_to_pdf(&bad, &o, &env.path("b.pdf"), &env.ctx).unwrap_err().code(), "UNSUPPORTED_FORMAT");
}

#[test]
fn pdf_to_images_png_jpeg_counts_dimensions() {
    let env = Env::new();
    let a = env.write("A.pdf", &fixtures::labeled("A", 3));
    let dir = env.path("imgs");
    std::fs::create_dir_all(&dir).unwrap();
    let o = convert::PdfToImagesOptions {
        format: convert::RasterFormat::Png,
        dpi: 72.0,
        jpeg_quality: 90,
        transparent: false,
        pages: "1-2".into(),
    };
    let r = convert::pdf_to_images(&a, None, &o, &dir, "A", &env.ctx).unwrap();
    assert_eq!(r.files.len(), 2);
    let (w, h) = verify_image(&r.files[0].0, image::ImageFormat::Png).unwrap();
    assert_eq!((w, h), (595, 842));
    let o = convert::PdfToImagesOptions {
        format: convert::RasterFormat::Jpeg,
        dpi: 144.0,
        jpeg_quality: 80,
        transparent: false,
        pages: "3".into(),
    };
    let r = convert::pdf_to_images(&a, None, &o, &dir, "A", &env.ctx).unwrap();
    let (w, _) = verify_image(&r.files[0].0, image::ImageFormat::Jpeg).unwrap();
    assert_eq!(w, 1190);
    for f in [convert::RasterFormat::Webp, convert::RasterFormat::Tiff] {
        let o = convert::PdfToImagesOptions { format: f, dpi: 36.0, jpeg_quality: 80, transparent: true, pages: "1".into() };
        let r = convert::pdf_to_images(&a, None, &o, &dir, "T", &env.ctx).unwrap();
        verify_image(&r.files[0].0, f.image_format()).unwrap();
    }
    let o = convert::PdfToImagesOptions {
        format: convert::RasterFormat::Jpeg,
        dpi: 72.0,
        jpeg_quality: 80,
        transparent: true,
        pages: "".into(),
    };
    assert!(convert::pdf_to_images(&a, None, &o, &dir, "A", &env.ctx).is_err());
}

#[test]
fn pdf_to_text_exact_and_scan_hint() {
    let env = Env::new();
    let a = env.write("A.pdf", &fixtures::labeled("Alpha", 2));
    let out = env.path("a.txt");
    let o = convert::PdfToTextOptions { pages: "".into(), separator: "\n=={n}==\n".into() };
    convert::pdf_to_text(&a, None, &o, &out, &env.ctx).unwrap();
    let t = std::fs::read_to_string(&out).unwrap();
    assert_eq!(t, "\n==1==\nAlpha1\n==2==\nAlpha2\n");
    // an image-only page produces the OCR hint
    let img = env.path("i.png");
    image::DynamicImage::ImageRgb8(fixtures::quadrant_image(50, 50)).save(&img).unwrap();
    let ip = env.path("img.pdf");
    let io = convert::ImagesToPdfOptions {
        page_size: convert::ImagePageSize::Image,
        orientation: convert::Orientation::Auto,
        margin_pt: 0.0,
        fit: convert::FitMode::Contain,
    };
    convert::images_to_pdf(&[img], &io, &ip, &env.ctx).unwrap();
    let r = convert::pdf_to_text(&ip, None, &o, &env.path("i.txt"), &env.ctx).unwrap();
    assert!(r.warnings.iter().any(|w| w.contains("OCR")));
}

#[test]
fn extract_images_pixel_equality() {
    let env = Env::new();
    let src_img = fixtures::quadrant_image(64, 32);
    let png = env.path("q.png");
    image::DynamicImage::ImageRgb8(src_img.clone()).save(&png).unwrap();
    let pdf = env.path("q.pdf");
    let io = convert::ImagesToPdfOptions {
        page_size: convert::ImagePageSize::Image,
        orientation: convert::Orientation::Auto,
        margin_pt: 0.0,
        fit: convert::FitMode::Contain,
    };
    convert::images_to_pdf(&[png], &io, &pdf, &env.ctx).unwrap();
    let dir = env.path("ex");
    std::fs::create_dir_all(&dir).unwrap();
    let r = convert::extract_images(&pdf, None, "", &dir, "q", &env.ctx).unwrap();
    assert_eq!(r.files.len(), 1, "{:?}", r.warnings);
    let got = image::open(&r.files[0].0).unwrap().to_rgb8();
    assert_eq!(got.dimensions(), src_img.dimensions());
    assert_eq!(got.as_raw(), src_img.as_raw(), "extracted pixels must equal the source");
}

#[test]
fn protect_unlock_permissions() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("S", 2));
    let prot = env.path("p.pdf");
    security::protect(
        &q,
        &src(&a),
        Secret::new("user-pass-1"),
        Some(Secret::new("owner-pass-2")),
        vec![Permission::Print],
        &prot,
        &env.ctx,
    )
    .unwrap();
    assert_eq!(q.encryption_state(&prot, &env.ctx).unwrap(), pdf_engine::qpdf::EncryptionState::RequiresPassword);
    let enc = q.show_encryption(&Source::new(&prot).with_password(Some(Secret::new("owner-pass-2"))), &env.ctx).unwrap();
    assert!(enc.contains("AESv3"), "expected AES-256 (AESv3): {enc}");
    // wrong password rejected, correct accepted (PDFium independent check)
    let e = pdf_engine::pdfium::extract_texts(&prot, Some(&Secret::new("wrong"))).unwrap_err();
    assert_eq!(e.code(), "INVALID_PASSWORD");
    let e = pdf_engine::pdfium::extract_texts(&prot, None).unwrap_err();
    assert_eq!(e.code(), "PASSWORD_REQUIRED");
    assert_eq!(labels(&prot, Some("user-pass-1")), vec!["S1", "S2"]);
    // unlock
    let open = env.path("u.pdf");
    let e = security::unlock(&q, &src(&prot), &open, &env.ctx).unwrap_err();
    assert_eq!(e.code(), "PASSWORD_REQUIRED");
    let e = security::unlock(&q, &Source::new(&prot).with_password(Some(Secret::new("nope"))), &open, &env.ctx).unwrap_err();
    assert_eq!(e.code(), "INVALID_PASSWORD");
    security::unlock(&q, &Source::new(&prot).with_password(Some(Secret::new("user-pass-1"))), &open, &env.ctx).unwrap();
    assert_eq!(q.encryption_state(&open, &env.ctx).unwrap(), pdf_engine::qpdf::EncryptionState::NotEncrypted);
    assert_eq!(labels(&open, None), vec!["S1", "S2"]);
    // permissions: opens without password, restrictions set
    let perm = env.path("perm.pdf");
    security::set_permissions(&q, &src(&a), Secret::new("owner-pass"), vec![Permission::Print], &perm, &env.ctx).unwrap();
    assert_eq!(q.encryption_state(&perm, &env.ctx).unwrap(), pdf_engine::qpdf::EncryptionState::EncryptedNoUserPassword);
    let enc = q.show_encryption(&src(&perm), &env.ctx).unwrap();
    assert!(enc.contains("extract for any purpose: not allowed"), "{enc}");
    assert!(enc.contains("print high resolution: allowed"), "{enc}");
    assert!(security::protect(&q, &src(&a), Secret::new("ab"), None, vec![], &env.path("x.pdf"), &env.ctx).is_err());
}

#[test]
fn metadata_edit_and_remove() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("M", 1));
    let ed = env.path("ed.pdf");
    let edit = security::MetadataEdit {
        title: Some("عنوان Title".into()),
        author: Some("".into()),
        subject: Some("CANARY-SUBJECT".into()),
        ..Default::default()
    };
    security::edit_metadata(&a, None, &edit, &ed).unwrap();
    let info = pdf_engine::ops::info::inspect(&q, &ed, None, &env.ctx).unwrap();
    assert_eq!(info.metadata.title.as_deref(), Some("عنوان Title"));
    assert_eq!(info.metadata.author, None);
    assert_eq!(info.metadata.subject.as_deref(), Some("CANARY-SUBJECT"));
    let orig = pdf_engine::ops::info::inspect(&q, &a, None, &env.ctx).unwrap();
    assert_eq!(orig.metadata.author.as_deref(), Some("PDF Studio fixture"), "original unchanged");
    let rm = env.path("rm.pdf");
    let o = security::RemoveMetadataOptions { info: true, xmp: true, attachments: true, annotation_authors: true };
    let r = security::remove_metadata(&q, &ed, None, &o, &rm, &env.ctx).unwrap();
    assert!(r.warnings.iter().any(|w| w.contains("Not removed")));
    let bytes = std::fs::read(&rm).unwrap();
    assert!(!bytes.windows(14).any(|w| w == b"CANARY-SUBJECT"), "canary metadata must be gone");
    let info = pdf_engine::ops::info::inspect(&q, &rm, None, &env.ctx).unwrap();
    assert!(info.metadata.title.is_none() && info.metadata.subject.is_none());
    assert_eq!(labels(&rm, None), vec!["M1"]);
}

#[test]
fn watermark_page_numbers_header_footer_crop() {
    let env = Env::new();
    let q = qpdf();
    let g = env.write("G.pdf", &fixtures::mixed_geometry());
    // page numbers on all pages including rotated ones
    let mut doc = overlay::load_for_edit(&g, None).unwrap();
    overlay::page_numbers(
        &mut doc,
        &overlay::PageNumberOptions {
            format: "Page {n} of {total}".into(),
            start: 1,
            placement: overlay::Placement::BottomCenter,
            margin: 24.0,
            size: 10.0,
            color: [0.0, 0.0, 0.0],
            pages: "".into(),
        },
    )
    .unwrap();
    let out = env.path("pn.pdf");
    overlay::save(&mut doc, &out).unwrap();
    verify_pdf(&q, &out, None, Some(5), &env.ctx).unwrap();
    let t = labels(&out, None);
    for (i, page) in t.iter().enumerate() {
        assert!(page.contains(&format!("Page {} of 5", i + 1)), "page {}: {page}", i + 1);
    }
    // watermark text
    let mut doc = overlay::load_for_edit(&g, None).unwrap();
    overlay::watermark(
        &mut doc,
        &overlay::WatermarkOptions {
            content: overlay::WatermarkContent::Text { text: "CONFIDENTIAL سري".into(), size: 48.0, color: [1.0, 0.0, 0.0] },
            opacity: 0.3,
            angle: 45.0,
            placement: overlay::Placement::Center,
            pages: "1,3".into(),
        },
        None,
    )
    .unwrap();
    let wm = env.path("wm.pdf");
    overlay::save(&mut doc, &wm).unwrap();
    let t = labels(&wm, None);
    assert!(t[0].contains("CONFIDENTIAL") && t[2].contains("CONFIDENTIAL") && !t[1].contains("CONFIDENTIAL"));
    // header/footer substitution
    let mut doc = overlay::load_for_edit(&g, None).unwrap();
    overlay::header_footer(
        &mut doc,
        &overlay::HeaderFooterOptions {
            header_left: "{file}".into(),
            footer_right: "{page}/{total} {date}".into(),
            margin: 20.0,
            size: 9.0,
            date: "2026-11-28".into(),
            file_name: "G.pdf".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let hf = env.path("hf.pdf");
    overlay::save(&mut doc, &hf).unwrap();
    let t = labels(&hf, None);
    assert!(t[4].contains("5/5 2026-11-28") && t[4].contains("G.pdf"), "{}", t[4]);
    // crop
    let mut doc = overlay::load_for_edit(&g, None).unwrap();
    overlay::crop(&mut doc, &overlay::CropOptions { rect: Some([50.0, 50.0, 300.0, 400.0]), pages: "1".into() }).unwrap();
    let cr = env.path("cr.pdf");
    overlay::save(&mut doc, &cr).unwrap();
    let sizes = pdf_engine::pdfium::with(|p| Ok(pdf_engine::pdfium::page_sizes(&pdf_engine::pdfium::open(p, &cr, None)?))).unwrap();
    assert!((sizes[0].0 - 300.0).abs() < 0.5 && (sizes[0].1 - 400.0).abs() < 0.5, "{:?}", sizes[0]);
    assert!((sizes[1].0 - 792.0).abs() < 0.5, "other pages untouched");
}

#[test]
fn edit_items_persist_and_visual_signature() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("E", 2));
    let mut doc = overlay::load_for_edit(&a, None).unwrap();
    let sig = env.path("sig.png");
    image::RgbaImage::from_fn(120, 40, |x, _| if x % 7 == 0 { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([0, 0, 0, 0]) })
        .save(&sig)
        .unwrap();
    let sig_bytes = std::fs::read(&sig).unwrap();
    let items: Vec<overlay::EditItem> = serde_json::from_value(serde_json::json!([
        {"type":"text","page":1,"x":100,"y":300,"text":"Added text نص","size":14,"color":[0,0,1]},
        {"type":"shape","page":1,"shape":"rect","x":90,"y":290,"width":200,"height":30,"stroke":[1,0,0],"fill":null,"strokeWidth":2},
        {"type":"shape","page":2,"shape":"ink","points":[[10,10],[50,60],[90,20]],"stroke":[0,0.5,0],"fill":null},
        {"type":"image","page":2,"x":300,"y":500,"width":120,"height":40,"image":0},
        {"type":"highlight","page":1,"x":60,"y":80,"width":120,"height":40,"color":[1,1,0]},
        {"type":"note","page":2,"x":20,"y":20,"text":"Review this","color":[1,0.8,0]}
    ]))
    .unwrap();
    overlay::apply_edit_items(&mut doc, &items, std::slice::from_ref(&sig_bytes)).unwrap();
    let out = env.path("ed.pdf");
    overlay::save(&mut doc, &out).unwrap();
    verify_pdf(&q, &out, None, Some(2), &env.ctx).unwrap();
    let t = labels(&out, None);
    assert!(t[0].contains("Added text"), "{}", t[0]);
    assert!(t[0].contains("E1"), "original content kept");
    let annots = pdf_engine::pdfium::with(|p| {
        let d = pdf_engine::pdfium::open(p, &out, None)?;
        Ok((d.pages().get(0)?.annotations().len(), d.pages().get(1)?.annotations().len()))
    })
    .unwrap();
    assert_eq!(annots, (1, 1), "highlight and note annotations");
    // render: red rectangle stroke present near (90,290) display
    let img = pdf_engine::pdfium::with(|p| {
        let d = pdf_engine::pdfium::open(p, &out, None)?;
        pdf_engine::pdfium::render_page(&d, 0, pdf_engine::pdfium::RenderOptions { dpi: 72.0, ..Default::default() })
    })
    .unwrap()
    .to_rgb8();
    let px = img.get_pixel(150, 290).0;
    assert!(px[0] > 200 && px[1] < 80, "rectangle stroke at display position, got {px:?}");
    // visual signature
    let mut doc = overlay::load_for_edit(&a, None).unwrap();
    overlay::visual_signature(
        &mut doc,
        &overlay::VisualSignatureOptions {
            mark: overlay::SignatureMark::Typed { text: "Jane Q. Tester".into(), color: [0.0, 0.0, 0.5] },
            page: 2,
            rect: [300.0, 700.0, 200.0, 60.0],
        },
        None,
    )
    .unwrap();
    let so = env.path("sig.pdf");
    overlay::save(&mut doc, &so).unwrap();
    assert!(labels(&so, None)[1].contains("Jane Q. Tester"));
}

#[test]
fn compress_repair_flatten() {
    let env = Env::new();
    let q = qpdf();
    // compressible: a large noisy-free image saved raw
    let png = env.path("big.png");
    image::DynamicImage::ImageRgb8(fixtures::quadrant_image(2400, 2400)).save(&png).unwrap();
    let pdf = env.path("big.pdf");
    let io = convert::ImagesToPdfOptions {
        page_size: convert::ImagePageSize::A4,
        orientation: convert::Orientation::Auto,
        margin_pt: 0.0,
        fit: convert::FitMode::Contain,
    };
    convert::images_to_pdf(&[png], &io, &pdf, &env.ctx).unwrap();
    let lossless = env.path("l.pdf");
    let (_, rep) = optimize::compress(&q, &src(&pdf), optimize::CompressionLevel::Lossless, &lossless, &env.ctx).unwrap();
    assert!(rep.output_bytes > 0);
    verify_pdf(&q, &lossless, None, Some(1), &env.ctx).unwrap();
    let lossy = env.path("s.pdf");
    let (_, rep) = optimize::compress(&q, &src(&pdf), optimize::CompressionLevel::Maximum, &lossy, &env.ctx).unwrap();
    assert_eq!(rep.images_recompressed, 1, "{rep:?}");
    assert!(rep.output_bytes < rep.input_bytes, "{rep:?}");
    verify_pdf(&q, &lossy, None, Some(1), &env.ctx).unwrap();
    // text retained after lossless compression of a text document
    let t = env.write("T.pdf", &fixtures::labeled("Keep", 2));
    let tl = env.path("tl.pdf");
    optimize::compress(&q, &src(&t), optimize::CompressionLevel::Lossless, &tl, &env.ctx).unwrap();
    assert_eq!(labels(&tl, None), vec!["Keep1", "Keep2"]);
    // repair: broken xref recovered, truncated fails
    let valid = fixtures::labeled("R", 3);
    let broken = env.write("broken.pdf", &fixtures::broken_xref(&valid));
    let fixed = env.path("fixed.pdf");
    let r = optimize::repair(&q, &src(&broken), &fixed, &env.ctx).unwrap();
    assert!(!r.warnings.is_empty());
    assert_eq!(labels(&fixed, None), vec!["R1", "R2", "R3"]);
    let trunc = env.write("trunc.pdf", &fixtures::truncated(&valid));
    assert!(optimize::repair(&q, &src(&trunc), &env.path("t2.pdf"), &env.ctx).is_err());
    // flatten a document with an annotation: annotation count drops to 0, appearance kept
    let mut doc = overlay::load_for_edit(&t, None).unwrap();
    let items: Vec<overlay::EditItem> = serde_json::from_value(
        serde_json::json!([{"type":"highlight","page":1,"x":60,"y":80,"width":200,"height":60,"color":[1,1,0],"opacity":1.0}]),
    )
    .unwrap();
    overlay::apply_edit_items(&mut doc, &items, &[]).unwrap();
    let ann = env.path("ann.pdf");
    overlay::save(&mut doc, &ann).unwrap();
    let flat = env.path("flat.pdf");
    optimize::flatten(&ann, None, &flat, &env.ctx).unwrap();
    let (n, px) = pdf_engine::pdfium::with(|p| {
        let d = pdf_engine::pdfium::open(p, &flat, None)?;
        let n = d.pages().get(0)?.annotations().len();
        let img = pdf_engine::pdfium::render_page(&d, 0, pdf_engine::pdfium::RenderOptions { dpi: 72.0, ..Default::default() })?.to_rgb8();
        Ok((n, img.get_pixel(150, 110).0))
    })
    .unwrap();
    assert_eq!(n, 0, "annotations flattened");
    assert!(px[2] < 100 && px[0] > 200, "highlight appearance retained: {px:?}");
}
