//! Real-engine tests for forms, redaction, comparison, HTML (Edge) and optional engines.
//! Optional-engine tests print `SKIPPED (engine missing)` and return early when the
//! engine is not installed; the test report records them as NOT RUN, not as passed.

mod common;
use common::*;

use std::io::Read;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use pdf_engine::engines::EngineSet;
use pdf_engine::fixtures;
use pdf_engine::ops::{compare, forms, html, redact};
use pdf_engine::verify::verify_pdf;

#[test]
fn form_fields_listed_filled_and_flattened() {
    let env = Env::new();
    let q = qpdf();
    let f = env.write("form.pdf", &forms::fixture_form());
    let info = forms::list(&f, None).unwrap();
    let names: Vec<&str> = info.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, vec!["name", "agree", "size"]);
    assert_eq!(info.fields[2].options, vec!["small", "large"]);
    assert!(!info.has_xfa);
    let values: Vec<forms::FieldValue> = serde_json::from_value(serde_json::json!([
        {"name":"name","text":"Ali علي"},
        {"name":"agree","checked":true},
        {"name":"size","text":"large"}
    ]))
    .unwrap();
    let out = env.path("filled.pdf");
    forms::fill(&f, None, &values, false, &out, &env.ctx).unwrap();
    verify_pdf(&q, &out, None, Some(1), &env.ctx).unwrap();
    let again = forms::list(&out, None).unwrap();
    assert_eq!(again.fields[0].value.as_deref(), Some("Ali علي"));
    assert_eq!(again.fields[1].value.as_deref(), Some("Yes"));
    assert_eq!(again.fields[2].value.as_deref(), Some("large"));
    // appearance: field text visible in rendering (dark pixels inside the field rect)
    let img = pdf_engine::pdfium::with(|p| {
        let d = pdf_engine::pdfium::open(p, &out, None)?;
        pdf_engine::pdfium::render_page(&d, 0, pdf_engine::pdfium::RenderOptions { dpi: 72.0, ..Default::default() })
    })
    .unwrap()
    .to_rgb8();
    let dark = (100..250).flat_map(|x| (118..142).map(move |y| (x, y))).filter(|(x, y)| img.get_pixel(*x, *y).0[0] < 100).count();
    assert!(dark > 20, "filled text should be drawn in the field ({dark} dark px)");
    // unknown field and bad radio option rejected
    let bad: Vec<forms::FieldValue> = serde_json::from_value(serde_json::json!([{"name":"nope","text":"x"}])).unwrap();
    assert!(forms::fill(&f, None, &bad, false, &env.path("b.pdf"), &env.ctx).is_err());
    let bad: Vec<forms::FieldValue> = serde_json::from_value(serde_json::json!([{"name":"size","text":"huge"}])).unwrap();
    assert!(forms::fill(&f, None, &bad, false, &env.path("b.pdf"), &env.ctx).is_err());
    // flatten: no widgets remain, text still visible
    let flat = env.path("flat.pdf");
    forms::fill(&f, None, &values, true, &flat, &env.ctx).unwrap();
    let n = pdf_engine::pdfium::with(|p| Ok(pdf_engine::pdfium::open(p, &flat, None)?.pages().get(0)?.annotations().len())).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn redaction_removes_canaries_everywhere() {
    let env = Env::new();
    let q = qpdf();
    // canary text in content + metadata title
    let pages = vec![fixtures::FixturePage::a4("SECRET-CANARY-42"), fixtures::FixturePage::a4("Public page")];
    let src = env.write("canary.pdf", &fixtures::build_pdf(&pages, Some("SECRET-CANARY-42 title")));
    let out = env.path("red.pdf");
    let o: redact::RedactOptions = serde_json::from_value(
        serde_json::json!({"terms":["secret-canary-42"], "areas":[{"page":2,"x":60,"y":60,"width":200,"height":50}], "dpi": 100}),
    )
    .unwrap();
    let r = redact::redact(&src, None, &o, &out, &env.ctx).unwrap();
    assert_eq!(r.files[0].1, 2);
    verify_pdf(&q, &out, None, Some(2), &env.ctx).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(!bytes.windows(16).any(|w| w.eq_ignore_ascii_case(b"SECRET-CANARY-42")));
    assert!(labels(&out, None).iter().all(|t| t.is_empty()), "no text layer survives");
    // the redacted region is black in the output
    let img = pdf_engine::pdfium::with(|p| {
        let d = pdf_engine::pdfium::open(p, &out, None)?;
        pdf_engine::pdfium::render_page(&d, 0, pdf_engine::pdfium::RenderOptions { dpi: 72.0, ..Default::default() })
    })
    .unwrap()
    .to_rgb8();
    let px = img.get_pixel(120, 135).0;
    assert!(px.iter().all(|v| *v < 40), "redaction box must be opaque black: {px:?}");
    // source untouched
    assert!(labels(&src, None)[0].contains("SECRET-CANARY-42"));
    // nothing to redact -> error
    let none: redact::RedactOptions = serde_json::from_value(serde_json::json!({"terms":["not present"]})).unwrap();
    assert!(redact::redact(&src, None, &none, &env.path("x.pdf"), &env.ctx).is_err());
}

#[test]
fn redaction_can_keep_the_remaining_visible_text() {
    let env = Env::new();
    let q = qpdf();
    let pages = vec![fixtures::FixturePage::a4("Alice SECRETNAME visible"), fixtures::FixturePage::a4("Second page")];
    let mut doc = lopdf::Document::load_mem(&fixtures::build_pdf(&pages, None)).unwrap();
    // White text on white and text under a black cover must not be brought back.
    let pid = doc.get_pages()[&1];
    let extra =
        b"q 1 1 1 rg BT /F1 20 Tf 72 400 Td (HIDDENWHITE) Tj ET 0 g BT /F1 20 Tf 72 300 Td (COVERED) Tj ET 60 290 200 40 re f Q".to_vec();
    doc.add_page_contents(pid, extra).unwrap();
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let src = env.write("k.pdf", &bytes);
    assert!(labels(&src, None)[0].contains("HIDDENWHITE") && labels(&src, None)[0].contains("COVERED"));
    let out = env.path("kept.pdf");
    let o: redact::RedactOptions =
        serde_json::from_value(serde_json::json!({"terms":["secretname"],"areas":[],"dpi":150,"keepText":true})).unwrap();
    redact::redact(&src, None, &o, &out, &env.ctx).unwrap();
    verify_pdf(&q, &out, None, Some(2), &env.ctx).unwrap();
    let texts = labels(&out, None);
    assert!(texts[0].contains("Alice") && texts[0].contains("visible"), "{texts:?}");
    assert!(texts[1].contains("Second page"), "{texts:?}");
    for gone in ["SECRET", "HIDDEN", "COVERED"] {
        assert!(!texts[0].contains(gone), "{gone}: {texts:?}");
    }
}

#[test]
fn compare_identifies_inserted_deleted_changed() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write(
        "a.pdf",
        &fixtures::build_pdf(
            &[
                fixtures::FixturePage::a4("Intro page alpha"),
                fixtures::FixturePage::a4("Middle page beta"),
                fixtures::FixturePage::a4("Final page gamma"),
            ],
            None,
        ),
    );
    let b0 = env.write(
        "b0.pdf",
        &fixtures::build_pdf(
            &[
                fixtures::FixturePage::a4("Intro page alpha"),
                fixtures::FixturePage::a4("Brand new inserted sheet"),
                fixtures::FixturePage::a4("Final page gamma changed"),
            ],
            None,
        ),
    );
    let r = compare::compare(&a, None, &b0, None, &env.ctx).unwrap();
    assert_eq!(r.pairs[0].status, compare::PageChange::Same);
    assert_eq!(r.deleted, 1, "{:?}", r.pairs);
    assert_eq!(r.inserted, 1);
    assert_eq!(r.changed, 1);
    let last = r.pairs.last().unwrap();
    assert_eq!(last.added_words, vec!["changed"]);
    let _ = q;
}

#[test]
fn html_to_pdf_is_offline_and_script_free() {
    let set = EngineSet::discover(engines_dir().parent().unwrap(), None, None);
    let Some(edge) = set.edge else {
        eprintln!("SKIPPED (engine missing): Microsoft Edge");
        return;
    };
    let env = Env::new();
    let q = qpdf();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let hit = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let (h2, s2) = (hit.clone(), stop.clone());
    let t = std::thread::spawn(move || {
        while !s2.load(Ordering::SeqCst) {
            if let Ok((mut c, _)) = listener.accept() {
                let mut b = [0u8; 64];
                let _ = c.read(&mut b);
                h2.store(true, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let hostile = format!(
        r#"<html><head><link rel="stylesheet" href="http://127.0.0.1:{port}/x.css"><script>document.write('SCRIPT-RAN')</script></head>
        <body><h1>Hello HTML مرحبا</h1><img src="http://127.0.0.1:{port}/img.png"><img src="http://localhost:{port}/b.png">
        <iframe src="http://127.0.0.1:{port}/f"></iframe><img src="file:///C:/Windows/win.ini"><p>Second paragraph</p></body></html>"#
    );
    let out = env.path("h.pdf");
    let o = html::HtmlOptions { page_width_mm: 210.0, page_height_mm: 297.0, margin_mm: 10.0, landscape: false };
    html::html_to_pdf(&edge, &hostile, &o, &out, &env.ctx).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    stop.store(true, Ordering::SeqCst);
    t.join().unwrap();
    assert!(!hit.load(Ordering::SeqCst), "the renderer contacted the local listener");
    verify_pdf(&q, &out, None, None, &env.ctx).unwrap();
    let text = labels(&out, None).join("\n");
    assert!(text.contains("Hello HTML"), "{text}");
    assert!(text.contains("Second paragraph"));
    assert!(!text.contains("SCRIPT-RAN"), "scripts must not run");
    let sizes = pdf_engine::pdfium::with(|p| Ok(pdf_engine::pdfium::page_sizes(&pdf_engine::pdfium::open(p, &out, None)?))).unwrap();
    assert!((sizes[0].0 - 595.3).abs() < 2.0, "A4 width: {:?}", sizes[0]);
}
