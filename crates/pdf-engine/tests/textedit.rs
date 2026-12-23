//! Editing original PDF text. Every result is checked independently: PDFium extracts the
//! new text and no longer extracts the old one, QPDF checks the structure, and untouched
//! text on the same and other pages is unchanged.

mod common;
use common::*;

use lopdf::{dictionary, Object, Stream};
use pdf_engine::engines::EngineSet;
use pdf_engine::ops::convert::{self, TextToPdfOptions};
use pdf_engine::ops::textedit::{self as te, TextEdit};

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn edit(page: u32, run: &te::TextRun, text: &str) -> TextEdit {
    TextEdit { page, run: run.id.clone(), original: run.text.clone(), text: text.into() }
}

#[test]
fn standard_font_text_is_replaced_in_place() {
    let env = Env::new();
    let input = env.write("in.pdf", &pdf_engine::fixtures::labeled("Invoice", 2));
    let runs = te::list_runs(&input, None, 1).unwrap();
    assert_eq!(runs.page_count, 2);
    assert_eq!(runs.runs.len(), 1, "{:?}", runs.runs);
    let r = &runs.runs[0];
    assert_eq!(r.text, "Invoice1");
    assert!(r.editable && r.font == "Helvetica" && (r.size - 36.0).abs() < 0.1, "{r:?}");
    // Box sits where the fixture draws it (x = 72, baseline 144 pt from the top).
    assert!((r.x - 72.0).abs() < 1.0 && r.y < 144.0 && r.y + r.height > 140.0, "{r:?}");
    assert!(r.original_font_chars.contains('Z'), "non-embedded standard font accepts the whole encoding");

    let out = env.path("out.pdf");
    let (o, rep) = te::apply_edits(&input, None, &[edit(1, r, "Receipt #42 é")], &out).unwrap();
    assert_eq!((rep.edited, rep.replacement_font.len()), (1, 0), "original font kept");
    assert!(o.warnings.iter().any(|w| w.contains("longer")), "wider text is reported: {:?}", o.warnings);
    let pages = labels(&out, None);
    assert_eq!(pages, vec!["Receipt #42 é".to_string(), "Invoice2".to_string()]);
    let raw = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    assert!(!raw.contains("Invoice1"), "old text is gone from the file, not hidden");
    assert!(qpdf().check(&src(&out), &env.ctx).is_ok());

    // A stale view (the text changed meanwhile) is refused.
    let mut stale = edit(1, r, "x");
    stale.original = "something else".into();
    assert!(te::apply_edits(&input, None, &[stale], &env.path("s.pdf")).is_err());
}

#[test]
fn embedded_subset_fonts_keep_or_replace_the_font() {
    let set = EngineSet::discover(engines_dir().parent().unwrap(), None, None);
    let Some(edge) = set.edge.clone() else {
        eprintln!("SKIPPED (engine missing): Edge");
        return;
    };
    let env = Env::new();
    let pdf = env.path("edge.pdf");
    let html = r#"<p style="font:16pt Arial">Quarterly Report for the region</p><p style="font:12pt Arial">Second line stays the same.</p><p dir="rtl" style="font:16pt 'Segoe UI'">مرحبا بكم</p>"#;
    let o = pdf_engine::ops::html::HtmlOptions { page_width_mm: 210.0, page_height_mm: 297.0, margin_mm: 15.0, landscape: false };
    pdf_engine::ops::html::html_to_pdf(&edge, html, &o, &pdf, &env.ctx).unwrap();
    let runs = te::list_runs(&pdf, None, 1).unwrap().runs;
    let title = runs.iter().find(|r| r.text.contains("Quarterly")).unwrap_or_else(|| panic!("{runs:?}"));
    let arabic = runs.iter().find(|r| r.rtl).unwrap_or_else(|| panic!("{runs:?}"));
    assert!(title.editable && arabic.editable);
    // Chrome subsets fonts: only characters already used are available in the original font.
    assert!(!title.original_font_chars.contains('Z'));

    // 1) Letters that exist in the subset → original font.
    let out1 = env.path("keep.pdf");
    let (_, r1) = te::apply_edits(&pdf, None, &[edit(1, title, "Quarter Report for the region")], &out1).unwrap();
    assert!(r1.replacement_font.is_empty());
    let t1 = norm(&labels(&out1, None)[0]);
    assert!(t1.contains("Quarter Report for the region") && !t1.contains("Quarterly"), "{t1}");
    assert!(t1.contains("Second line stays the same."));

    // 2) New letters (Z, X) and Arabic → embedded replacement font, still real text.
    let out2 = env.path("repl.pdf");
    let (o2, r2) = te::apply_edits(&pdf, None, &[edit(1, title, "Zoned XYZ summary"), edit(1, arabic, "أهلا وسهلا")], &out2).unwrap();
    assert_eq!(r2.replacement_font.len(), 2, "{r2:?}");
    assert!(o2.warnings.iter().any(|w| w.contains("Noto")));
    let t2 = norm(&labels(&out2, None)[0]);
    assert!(t2.contains("Zoned XYZ summary") && !t2.contains("Quarterly"), "{t2}");
    // Every new Arabic letter is extracted (PDFium may order a mark cluster differently).
    let mut pool: Vec<char> = t2.chars().collect();
    for c in "أهلا وسهلا".chars().filter(|c| !c.is_whitespace()) {
        let i = pool.iter().position(|p| *p == c).unwrap_or_else(|| panic!("missing {c} in {t2}"));
        pool.swap_remove(i);
    }
    assert!(!t2.contains("مرحبا"), "{t2}");
    assert!(t2.contains("Second line stays the same."));
    assert!(qpdf().check(&src(&out2), &env.ctx).is_ok());
    // The edited file can be edited again (new fonts and content are parseable).
    let again = te::list_runs(&out2, None, 1).unwrap();
    assert!(again.runs.iter().any(|r| r.text.contains("Zoned XYZ summary") && r.editable), "{:?}", again.runs);
}

#[test]
fn pdf_studio_generated_text_and_unsupported_cases() {
    let env = Env::new();
    // PDF Studio's own text → PDF (Type0, Identity-H, ToUnicode, ActualText spans).
    let pdf = env.path("gen.pdf");
    let o = TextToPdfOptions { page_width_pt: 595.0, page_height_pt: 842.0, margin_pt: 56.0, font_size: 14.0, line_spacing: 1.5 };
    convert::text_string_to_pdf("Meeting notes for today\nAction items follow", &o, &pdf, &env.ctx).unwrap();
    let runs = te::list_runs(&pdf, None, 1).unwrap().runs;
    assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["Meeting notes for today", "Action items follow"]);
    let out = env.path("gen-out.pdf");
    let (_, rep) = te::apply_edits(&pdf, None, &[edit(1, &runs[1], "Action items done")], &out).unwrap();
    assert!(rep.replacement_font.is_empty(), "letters already used keep the font");
    assert_eq!(norm(&labels(&out, None)[0]), "Meeting notes for today Action items done");

    // Invisible (OCR) text is listed but not editable.
    let base = env.write("ocr.pdf", &pdf_engine::fixtures::labeled("Visible", 1));
    let mut doc = lopdf::Document::load(&base).unwrap();
    let page = *doc.get_pages().get(&1).unwrap();
    let res = doc.get_dictionary(page).unwrap().get(b"Resources").unwrap().clone();
    let font_name = {
        let r = doc.get_dictionary(res.as_reference().unwrap()).unwrap();
        r.get(b"Font").unwrap().as_dict().unwrap().iter().next().unwrap().0.clone()
    };
    let content = format!("BT 3 Tr /{} 12 Tf 72 500 Td (hidden layer) Tj ET", String::from_utf8_lossy(&font_name));
    let extra = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
    let contents = doc.get_dictionary(page).unwrap().get(b"Contents").unwrap().clone();
    doc.get_dictionary_mut(page).unwrap().set("Contents", vec![contents, Object::Reference(extra)]);
    let ocr = env.path("ocr-layer.pdf");
    doc.save(&ocr).unwrap();
    let runs = te::list_runs(&ocr, None, 1).unwrap().runs;
    let hidden = runs.iter().find(|r| r.text == "hidden layer").unwrap();
    assert!(!hidden.editable && hidden.reason.as_deref() == Some("invisibleText"));
    let e = te::apply_edits(&ocr, None, &[edit(1, hidden, "x")], &env.path("x.pdf")).unwrap_err();
    assert!(e.to_string().contains("cannot be edited"));
    assert!(te::apply_edits(&ocr, None, &[], &env.path("y.pdf")).is_err(), "nothing to do");
}
