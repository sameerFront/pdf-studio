//! Real-engine integration tests for the Organize tools (QPDF 12.4.2 + PDFium).
//! Acceptance criteria from the specification, section 4.1.

mod common;
use common::*;

use pdf_engine::fixtures;
use pdf_engine::ops::organize::{self, InsertSource, MergeInput, OrganizedPage, PageSize, Position, SplitMode};
use pdf_engine::verify::verify_pdf;

#[test]
fn merge_b_then_a_produces_b1_a1_a2_and_sources_unchanged() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("A", 2));
    let b = env.write("B.pdf", &fixtures::labeled("B", 1));
    let (ha, hb) = (sha256(&a), sha256(&b));
    let out = env.path("merged.pdf");
    let inputs = vec![MergeInput { source: src(&b), pages: None }, MergeInput { source: src(&a), pages: None }];
    let r = organize::merge(&q, &inputs, &out, &env.ctx).unwrap();
    assert_eq!(r.files[0].1, 3);
    let v = verify_pdf(&q, &out, None, Some(3), &env.ctx).unwrap();
    assert_eq!(v.pages, 3);
    assert_eq!(labels(&out, None), vec!["B1", "A1", "A2"]);
    assert_eq!(sha256(&a), ha, "source A modified");
    assert_eq!(sha256(&b), hb, "source B modified");
}

#[test]
fn merge_with_ranges_and_unicode_paths() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("ملف عربي -A $&.pdf", &fixtures::labeled("A", 5));
    let b = env.write("-leading hyphen.pdf", &fixtures::labeled("B", 3));
    let out = env.path("نتيجة merged.pdf");
    let inputs = vec![MergeInput { source: src(&a), pages: Some("5,1-2".into()) }, MergeInput { source: src(&b), pages: Some("3".into()) }];
    organize::merge(&q, &inputs, &out, &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["A5", "A1", "A2", "B3"]);
}

#[test]
fn merge_combines_bookmarks_grouped_by_file() {
    use pdf_engine::ops::outline::{self, Bookmark};
    let env = Env::new();
    let q = qpdf();
    let mark = |t: &str, p: u32, children: Vec<Bookmark>| Bookmark { title: t.into(), page: Some(p), children };
    let plain = env.write("a0.pdf", &fixtures::labeled("A", 3));
    let a = env.path("تقرير.pdf");
    outline::write(&plain, &a, &[mark("الفصل ١", 1, vec![mark("Part", 2, vec![])]), mark("Dropped", 3, vec![])]).unwrap();
    let b = env.write("B.pdf", &fixtures::labeled("B", 1));
    let out = env.path("m.pdf");
    let inputs = [MergeInput { source: src(&b), pages: None }, MergeInput { source: src(&a), pages: Some("2,1".into()) }];
    let r = organize::merge(&q, &inputs, &out, &env.ctx).unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    verify_pdf(&q, &out, None, Some(3), &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["B1", "A2", "A1"]);
    let got = outline::read(&lopdf::Document::load(&out).unwrap());
    assert_eq!(got, vec![mark("B", 1, vec![]), mark("تقرير", 2, vec![mark("الفصل ١", 3, vec![mark("Part", 2, vec![])])])]);
}

#[test]
fn merge_rejects_invalid_range_and_single_input() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("A", 2));
    let out = env.path("m.pdf");
    let e = organize::merge(
        &q,
        &[MergeInput { source: src(&a), pages: None }, MergeInput { source: src(&a), pages: Some("9".into()) }],
        &out,
        &env.ctx,
    )
    .unwrap_err();
    assert_eq!(e.code(), "INVALID_PAGE_RANGE");
    let e = organize::merge(&q, &[MergeInput { source: src(&a), pages: None }], &out, &env.ctx).unwrap_err();
    assert_eq!(e.code(), "INVALID_INPUT");
    assert!(!out.exists());
}

#[test]
fn merge_rejects_non_pdf() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("A", 1));
    let bad = env.write("fake.pdf", b"hello, not a pdf at all");
    let e = organize::merge(
        &q,
        &[MergeInput { source: src(&a), pages: None }, MergeInput { source: src(&bad), pages: None }],
        &env.path("m.pdf"),
        &env.ctx,
    )
    .unwrap_err();
    assert!(matches!(e.code(), "UNSUPPORTED_FORMAT" | "ENGINE_FAILED"), "{e:?}");
}

#[test]
fn split_five_pages_by_two_yields_2_2_1() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("P", 5));
    let dir = env.path("split");
    std::fs::create_dir_all(&dir).unwrap();
    let r = organize::split(&q, &src(&a), &SplitMode::Interval { size: 2 }, &dir, "doc", &env.ctx).unwrap();
    let counts: Vec<u32> = r.files.iter().map(|f| f.1).collect();
    assert_eq!(counts, vec![2, 2, 1]);
    assert_eq!(labels(&r.files[0].0, None), vec!["P1", "P2"]);
    assert_eq!(labels(&r.files[2].0, None), vec!["P5"]);
    let e = organize::split(&q, &src(&a), &SplitMode::Ranges { ranges: vec!["1-2".into(), "7".into()] }, &dir, "x", &env.ctx).unwrap_err();
    assert_eq!(e.code(), "INVALID_PAGE_RANGE");
    let r = organize::split(&q, &src(&a), &SplitMode::EveryPage, &dir, "e", &env.ctx).unwrap();
    assert_eq!(r.files.len(), 5);
}

#[test]
fn remove_extract_reverse_duplicate() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("P", 5));
    let out = env.path("rm.pdf");
    organize::remove_pages(&q, &src(&a), "2,4", &out, &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["P1", "P3", "P5"]);
    let e = organize::remove_pages(&q, &src(&a), "1-5", &env.path("rm2.pdf"), &env.ctx).unwrap_err();
    assert_eq!(e.code(), "INVALID_INPUT");

    let out = env.path("ex.pdf");
    organize::extract_pages(&q, &src(&a), "4,2", false, &out, env.dir.path(), "x", &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["P4", "P2"]);
    let dir = env.path("exd");
    std::fs::create_dir_all(&dir).unwrap();
    let r = organize::extract_pages(&q, &src(&a), "1,3", true, &out, &dir, "x", &env.ctx).unwrap();
    assert_eq!(r.files.len(), 2);
    assert_eq!(labels(&r.files[1].0, None), vec!["P3"]);

    let out = env.path("rev.pdf");
    let b = env.write("B.pdf", &fixtures::labeled("R", 3));
    organize::reverse(&q, &src(&b), "", &out, &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["R3", "R2", "R1"]);
    organize::reverse(&q, &src(&a), "2-4", &out, &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["P1", "P4", "P3", "P2", "P5"]);
    assert!(organize::reverse(&q, &src(&a), "1,3", &out, &env.ctx).is_err());

    let out = env.path("dup.pdf");
    organize::duplicate(&q, &src(&b), "2", 2, Position::AfterEach, &out, &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["R1", "R2", "R2", "R2", "R3"]);
    organize::duplicate(&q, &src(&b), "1", 1, Position::End, &out, &env.ctx).unwrap();
    assert_eq!(labels(&out, None), vec!["R1", "R2", "R3", "R1"]);
}

#[test]
fn rotate_selected_pages_only() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("P", 3));
    let out = env.path("rot.pdf");
    organize::rotate(&q, &src(&a), "2", 90, &out, &env.ctx).unwrap();
    assert_eq!(rotations(&out), vec![0, 90, 0]);
    // visual orientation: PDFium reports the rotated display size
    let sizes = pdf_engine::pdfium::with(|p| Ok(pdf_engine::pdfium::page_sizes(&pdf_engine::pdfium::open(p, &out, None)?))).unwrap();
    assert!(sizes[1].0 > sizes[1].1, "page 2 should display landscape: {:?}", sizes[1]);
    assert!(sizes[0].0 < sizes[0].1);
    organize::rotate(&q, &src(&out), "2", 270, &env.path("rot2.pdf"), &env.ctx).unwrap();
    assert_eq!(rotations(&env.path("rot2.pdf")), vec![0, 0, 0]);
    assert!(organize::rotate(&q, &src(&a), "1", 45, &env.path("bad.pdf"), &env.ctx).is_err());
}

#[test]
fn insert_blank_and_document_pages() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("A", 2));
    let b = env.write("B.pdf", &fixtures::labeled("B", 2));
    let out = env.path("ins.pdf");
    organize::insert_pages(
        &q,
        &src(&a),
        InsertSource::Blank { count: 2, size: PageSize::LETTER },
        Position::After { page: 1 },
        &out,
        &env.ctx,
    )
    .unwrap();
    assert_eq!(labels(&out, None), vec!["A1", "", "", "A2"]);
    let sizes = pdf_engine::pdfium::with(|p| Ok(pdf_engine::pdfium::page_sizes(&pdf_engine::pdfium::open(p, &out, None)?))).unwrap();
    assert!((sizes[1].0 - 612.0).abs() < 0.5 && (sizes[1].1 - 792.0).abs() < 0.5, "{:?}", sizes[1]);
    organize::insert_pages(
        &q,
        &src(&a),
        InsertSource::Document { source: src(&b), pages: Some("2".into()) },
        Position::Start,
        &out,
        &env.ctx,
    )
    .unwrap();
    assert_eq!(labels(&out, None), vec!["B2", "A1", "A2"]);
}

#[test]
fn organize_mixed_sequence() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("A", 3));
    let b = env.write("B.pdf", &fixtures::labeled("B", 1));
    let out = env.path("org.pdf");
    let pages = vec![
        OrganizedPage::Source { input: 0, page: 3, rotate: 0 },
        OrganizedPage::Source { input: 1, page: 1, rotate: 180 },
        OrganizedPage::Blank { width_pt: 595.0, height_pt: 842.0 },
        OrganizedPage::Source { input: 0, page: 1, rotate: 90 },
        OrganizedPage::Source { input: 0, page: 1, rotate: 0 },
    ];
    let r = organize::organize(&q, &[src(&a), src(&b)], &pages, &out, &env.ctx).unwrap();
    assert_eq!(r.files[0].1, 5);
    assert_eq!(labels(&out, None), vec!["A3", "B1", "", "A1", "A1"]);
    assert_eq!(rotations(&out), vec![0, 180, 0, 90, 0]);
}

#[test]
fn mixed_geometry_preserved_through_merge() {
    let env = Env::new();
    let q = qpdf();
    let g = env.write("G.pdf", &fixtures::mixed_geometry());
    let a = env.write("A.pdf", &fixtures::labeled("A", 1));
    let out = env.path("m.pdf");
    organize::merge(&q, &[MergeInput { source: src(&g), pages: None }, MergeInput { source: src(&a), pages: None }], &out, &env.ctx)
        .unwrap();
    assert_eq!(rotations(&out), vec![0, 0, 90, 180, 270, 0]);
    assert_eq!(labels(&out, None)[1], "G2");
}

#[test]
fn cancellation_before_start_is_reported() {
    let env = Env::new();
    let q = qpdf();
    let a = env.write("A.pdf", &fixtures::labeled("A", 2));
    env.ctx.cancel_flag().store(true, std::sync::atomic::Ordering::SeqCst);
    let e = organize::merge(
        &q,
        &[MergeInput { source: src(&a), pages: None }, MergeInput { source: src(&a), pages: None }],
        &env.path("m.pdf"),
        &env.ctx,
    )
    .unwrap_err();
    assert_eq!(e.code(), "CANCELLED");
    assert!(!env.path("m.pdf").exists());
}
