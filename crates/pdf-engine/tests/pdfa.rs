//! PDF → PDF/A-2b, validated independently by veraPDF (the converter refuses to deliver
//! anything veraPDF rejects). Fixtures come from several producers: lopdf (non-embedded
//! standard 14 fonts), PDF Studio's own text/images → PDF, Microsoft Edge (Chromium/Skia),
//! LibreOffice, an encrypted file and synthetic files with JavaScript, multimedia
//! annotations and image interpolation. When veraPDF (with Java) is missing the tests print
//! `SKIPPED (engine missing)` and must be listed as NOT RUN.

mod common;
use common::*;

use std::path::{Path, PathBuf};

use lopdf::{dictionary, Object, Stream};
use pdf_engine::engines::{EngineSet, VeraPdf};
use pdf_engine::ops::convert::{self, FitMode, ImagePageSize, ImagesToPdfOptions, Orientation, TextToPdfOptions};
use pdf_engine::ops::pdfa::{self, verapdf};
use pdf_engine::qpdf::{EncryptOptions, Secret, Source};

fn engines() -> EngineSet {
    EngineSet::discover(engines_dir().parent().unwrap(), None, None)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

fn convert_ok(vp: &VeraPdf, env: &Env, input: &Path, pw: Option<&str>, name: &str) -> (PathBuf, pdfa::PdfaReport) {
    let out = env.path(name);
    let src = Source::new(input).with_password(pw.map(Secret::new));
    let (o, rep) = pdfa::convert(&qpdf(), vp, &src, &out, now(), &env.ctx).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(rep.compliant, "{name}: {rep:?}");
    assert!(o.warnings.iter().any(|w| w.contains("validated as PDF/A-2b by veraPDF")));
    // Re-validate the delivered file independently of the conversion run.
    let again = verapdf::validate(vp, &out, "2b", &env.ctx).unwrap();
    assert!(again.compliant, "{name} re-validation: {:?}", again.failed_rules);
    (out, rep)
}

#[test]
fn pdfa_from_many_producers_passes_verapdf() {
    let set = engines();
    let Some(vp) = set.verapdf.clone() else {
        eprintln!("SKIPPED (engine missing): veraPDF");
        return;
    };
    let env = Env::new();

    // 1. lopdf fixture: Helvetica not embedded, no metadata, no output intent.
    let plain = env.write("plain.pdf", &pdf_engine::fixtures::labeled("Archive page", 3));
    let before = verapdf::validate(&vp, &plain, "2b", &env.ctx).unwrap();
    assert!(!before.compliant && before.failed_rules.iter().any(|r| r.clause == "6.2.11.4.1"), "fixture must start non-compliant");
    let (out, rep) = convert_ok(&vp, &env, &plain, None, "plain-a.pdf");
    assert!(rep.embedded_fonts.iter().any(|f| f.contains("arial")), "{:?}", rep.embedded_fonts);
    assert_eq!(labels(&out, None), labels(&plain, None), "text unchanged");

    // 2. PDF Studio text → PDF with Arabic (embedded Type0 fonts, ActualText spans).
    let ar = env.path("ar.pdf");
    let o = TextToPdfOptions { page_width_pt: 595.0, page_height_pt: 842.0, margin_pt: 56.0, font_size: 14.0, line_spacing: 1.5 };
    convert::text_string_to_pdf("Annual archive copy\nمرحبا بكم في الأرشيف", &o, &ar, &env.ctx).unwrap();
    convert_ok(&vp, &env, &ar, None, "ar-a.pdf");

    // 3. Images → PDF (DeviceRGB image).
    let png = env.path("q.png");
    pdf_engine::fixtures::quadrant_image(300, 200).save(&png).unwrap();
    let img = env.path("img.pdf");
    let io =
        ImagesToPdfOptions { page_size: ImagePageSize::A4, orientation: Orientation::Portrait, margin_pt: 20.0, fit: FitMode::Contain };
    convert::images_to_pdf(&[png], &io, &img, &env.ctx).unwrap();
    convert_ok(&vp, &env, &img, None, "img-a.pdf");

    // 4. Encrypted input (password required) → decrypted PDF/A.
    let enc = env.path("enc.pdf");
    qpdf()
        .encrypt(
            &src(&plain),
            &EncryptOptions { user_password: Secret::new("pw-1234"), owner_password: Secret::new("o"), allow: vec![] },
            &enc,
            &env.ctx,
        )
        .unwrap();
    convert_ok(&vp, &env, &enc, Some("pw-1234"), "enc-a.pdf");
}

#[test]
fn pdfa_from_edge_and_libreoffice() {
    let set = engines();
    let Some(vp) = set.verapdf.clone() else {
        eprintln!("SKIPPED (engine missing): veraPDF");
        return;
    };
    let env = Env::new();
    if let Some(edge) = set.edge.clone() {
        let html = r#"<h1>Report</h1><p>Paragraph with a <a href="https://example.org">link</a>.</p><table border=1><tr><td>A</td><td>1</td></tr></table><p dir=rtl>نص عربي</p>"#;
        let pdf = env.path("edge.pdf");
        let o = pdf_engine::ops::html::HtmlOptions { page_width_mm: 210.0, page_height_mm: 297.0, margin_mm: 15.0, landscape: false };
        pdf_engine::ops::html::html_to_pdf(&edge, html, &o, &pdf, &env.ctx).unwrap();
        convert_ok(&vp, &env, &pdf, None, "edge-a.pdf");
    } else {
        eprintln!("SKIPPED part (engine missing): Edge");
    }
    if let Some(so) = set.soffice.clone() {
        let rtf = env.write("letter.rtf", br"{\rtf1\ansi{\fonttbl\f0\fswiss Arial;}\f0\pard Archived letter with \b bold\b0  text.\par}");
        let pdf = env.path("letter.pdf");
        pdf_engine::ops::office::office_to_pdf(&so, &rtf, &pdf, &env.ctx).unwrap();
        convert_ok(&vp, &env, &pdf, None, "lo-a.pdf");
    } else {
        eprintln!("SKIPPED part (engine missing): LibreOffice");
    }
}

#[test]
fn forbidden_content_is_removed_and_reported() {
    let set = engines();
    let Some(vp) = set.verapdf.clone() else {
        eprintln!("SKIPPED (engine missing): veraPDF");
        return;
    };
    let env = Env::new();
    let base = env.write("base.pdf", &pdf_engine::fixtures::labeled("Interactive", 1));
    let mut doc = lopdf::Document::load(&base).unwrap();
    let js = doc.add_object(dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("app.alert('hi')") });
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(root).unwrap().set("OpenAction", js);
    let page = *doc.get_pages().get(&1).unwrap();
    let movie =
        doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Movie", "Rect" => vec![10.into(), 10.into(), 50.into(), 50.into()] });
    let note = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => vec![60.into(), 60.into(), 80.into(), 80.into()], "Contents" => Object::string_literal("no appearance") });
    let link = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![100.into(), 100.into(), 200.into(), 120.into()], "A" => dictionary! { "S" => "Launch", "F" => Object::string_literal("calc.exe") } });
    doc.get_dictionary_mut(page).unwrap().set("Annots", vec![movie.into(), note.into(), link.into()]);
    let mut img = Stream::new(
        dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 2, "Height" => 1, "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Interpolate" => true },
        vec![255, 0, 0, 0, 0, 255],
    );
    img.compress().unwrap();
    let img_id = doc.add_object(img);
    // Draw the image so it stays reachable (unused objects are dropped on rewrite).
    let draw = doc.add_object(Stream::new(dictionary! {}, b"q 40 0 0 20 300 300 cm /Im9 Do Q".to_vec()));
    let pd = doc.get_dictionary(page).unwrap().clone();
    let contents = pd.get(b"Contents").unwrap().clone();
    let res_ref = pd.get(b"Resources").unwrap().as_reference().unwrap();
    let mut res = doc.get_dictionary(res_ref).unwrap().clone();
    res.set("XObject", dictionary! { "Im9" => img_id });
    let new_res = doc.add_object(res);
    let p = doc.get_dictionary_mut(page).unwrap();
    p.set("Resources", new_res);
    p.set("Contents", vec![contents, draw.into()]);
    let input = env.path("interactive.pdf");
    doc.save(&input).unwrap();

    let (out, rep) = convert_ok(&vp, &env, &input, None, "interactive-a.pdf");
    for c in ["actions", "annotations", "images", "outputIntent", "metadata", "fonts"] {
        assert!(rep.changes.iter().any(|x| x == c), "missing change {c}: {:?}", rep.changes);
    }
    let bytes = std::fs::read(&out).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("app.alert") && !text.contains("calc.exe"), "scripts and launch actions gone");
    assert!(text.contains("<pdfaid:part>2</pdfaid:part>"), "XMP metadata stored uncompressed");

    // DeviceCMYK without a CMYK output intent cannot be fixed: refused, nothing saved.
    let mut cmyk = lopdf::Document::load(&base).unwrap();
    let page = *cmyk.get_pages().get(&1).unwrap();
    let content = cmyk.add_object(Stream::new(dictionary! {}, b"0 0 0 1 k 50 50 100 100 re f".to_vec()));
    let contents = cmyk.get_dictionary(page).unwrap().get(b"Contents").unwrap().clone();
    cmyk.get_dictionary_mut(page).unwrap().set("Contents", vec![contents, content.into()]);
    let cin = env.path("cmyk.pdf");
    cmyk.save(&cin).unwrap();
    let cout = env.path("cmyk-a.pdf");
    let e = pdfa::convert(&qpdf(), &vp, &Source::new(&cin), &cout, now(), &env.ctx).unwrap_err();
    assert_eq!(e.code(), "OUTPUT_INVALID");
    assert!(e.to_string().contains("6.2.4.3"), "{e}");
    assert!(!cout.exists(), "a non-compliant result is never saved");
}
