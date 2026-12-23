//! Deterministic fixture generation. Every fixture used by the test-suite is produced by
//! this module (provenance: generated, no third-party documents). Text uses the standard
//! Helvetica font with WinAnsi encoding so that any PDF reader can extract it.

use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};

#[derive(Debug, Clone)]
pub struct FixturePage {
    pub label: String,
    pub width: f32,
    pub height: f32,
    pub rotate: i64,
}

impl FixturePage {
    pub fn a4(label: impl Into<String>) -> Self {
        FixturePage { label: label.into(), width: 595.0, height: 842.0, rotate: 0 }
    }
    pub fn letter_landscape(label: impl Into<String>) -> Self {
        FixturePage { label: label.into(), width: 792.0, height: 612.0, rotate: 0 }
    }
}

/// Build a PDF whose page `i` shows `pages[i].label` in large text.
pub fn build_pdf(pages: &[FixturePage], title: Option<&str>) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let mut kids = Vec::new();
    for p in pages {
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 36.into()]),
                Operation::new("Td", vec![72.into(), (p.height - 144.0).into()]),
                Operation::new("Tj", vec![Object::string_literal(p.label.clone())]),
                Operation::new("ET", vec![]),
                // A small filled square in the top-left corner makes orientation visible.
                Operation::new("rg", vec![0.15.into(), 0.39.into(), 0.92.into()]),
                Operation::new("re", vec![10.into(), (p.height - 40.0).into(), 30.into(), 30.into()]),
                Operation::new("f", vec![]),
            ],
        };
        let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().expect("encode")));
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), p.width.into(), p.height.into()],
            "Contents" => content_id,
            "Resources" => resources_id,
        };
        if p.rotate != 0 {
            page.set("Rotate", p.rotate);
        }
        kids.push(Object::Reference(doc.add_object(page)));
    }
    let count = kids.len() as i64;
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);
    if let Some(t) = title {
        let info = doc.add_object(dictionary! {
            "Title" => Object::string_literal(t),
            "Author" => Object::string_literal("PDF Studio fixture"),
            "Producer" => Object::string_literal("PDF Studio fixtures"),
        });
        doc.trailer.set("Info", info);
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("save fixture");
    out
}

/// `prefix1 .. prefixN` labeled A4 pages.
pub fn labeled(prefix: &str, n: usize) -> Vec<u8> {
    let pages: Vec<FixturePage> = (1..=n).map(|i| FixturePage::a4(format!("{prefix}{i}"))).collect();
    build_pdf(&pages, Some(&format!("Fixture {prefix}")))
}

/// Mixed geometry: A4 portrait, Letter landscape, A4 with /Rotate 90, 180 and 270.
pub fn mixed_geometry() -> Vec<u8> {
    let mut pages = vec![FixturePage::a4("G1"), FixturePage::letter_landscape("G2")];
    for (i, r) in [90, 180, 270].iter().enumerate() {
        let mut p = FixturePage::a4(format!("G{}", i + 3));
        p.rotate = *r;
        pages.push(p);
    }
    build_pdf(&pages, Some("Mixed geometry"))
}

/// Corrupt the startxref offset of a valid PDF (QPDF can reconstruct this).
pub fn broken_xref(valid: &[u8]) -> Vec<u8> {
    let mut v = valid.to_vec();
    if let Some(pos) = find_last(&v, b"startxref") {
        let mut i = pos + 9;
        while i < v.len() && (v[i] == b'\r' || v[i] == b'\n' || v[i] == b' ') {
            i += 1;
        }
        while i < v.len() && v[i].is_ascii_digit() {
            v[i] = b'9';
            i += 1;
        }
    }
    v
}

/// Header-only garbage: not recoverable.
pub fn truncated(valid: &[u8]) -> Vec<u8> {
    valid[..valid.len().min(40)].to_vec()
}

fn find_last(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

/// A deterministic RGB test image with distinct quadrants (orientation is detectable).
pub fn quadrant_image(w: u32, h: u32) -> image::RgbImage {
    image::RgbImage::from_fn(w, h, |x, y| {
        let left = x < w / 2;
        let top = y < h / 2;
        match (left, top) {
            (true, true) => image::Rgb([220, 20, 20]),
            (false, true) => image::Rgb([20, 180, 20]),
            (true, false) => image::Rgb([20, 20, 220]),
            (false, false) => image::Rgb([240, 240, 20]),
        }
    })
}
