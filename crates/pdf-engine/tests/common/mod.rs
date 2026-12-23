#![allow(dead_code)]
//! Shared helpers for real-engine integration tests. Engines are the exact binaries
//! bundled with the application (src-tauri/resources/engines).

use std::path::{Path, PathBuf};

use pdf_engine::qpdf::{Qpdf, Secret, Source};
use pdf_engine::JobContext;
use sha2::{Digest, Sha256};

pub fn engines_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/resources/engines").canonicalize().expect("engines dir")
}

pub fn qpdf() -> Qpdf {
    let exe = engines_dir().join("qpdf").join("qpdf.exe");
    assert!(exe.is_file(), "bundled qpdf missing at {}", exe.display());
    Qpdf::new(exe)
}

pub fn init_pdfium() {
    pdf_engine::pdfium::init(&engines_dir().join("pdfium").join("pdfium.dll")).expect("pdfium");
}

pub struct Env {
    pub dir: tempfile::TempDir,
    pub ctx: JobContext,
}

impl Env {
    pub fn new() -> Self {
        init_pdfium();
        let dir = tempfile::tempdir().expect("tempdir");
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        let ctx = JobContext::new(work);
        Env { dir, ctx }
    }
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    pub fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.path(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

pub fn sha256(p: &Path) -> String {
    let mut h = Sha256::new();
    h.update(std::fs::read(p).unwrap());
    format!("{:x}", h.finalize())
}

/// Page labels as seen by PDFium (an implementation independent of QPDF).
pub fn labels(p: &Path, pw: Option<&str>) -> Vec<String> {
    let s = pw.map(Secret::new);
    pdf_engine::pdfium::extract_texts(p, s.as_ref()).unwrap().into_iter().map(|t| t.trim().to_string()).collect()
}

pub fn src(p: &Path) -> Source {
    Source::new(p)
}

/// /Rotate of each page as read by lopdf.
pub fn rotations(p: &Path) -> Vec<i64> {
    let doc = lopdf::Document::load(p).unwrap();
    doc.get_pages()
        .values()
        .map(|id| {
            let d = doc.get_dictionary(*id).unwrap();
            d.get(b"Rotate").ok().and_then(|o| o.as_i64().ok()).unwrap_or(0)
        })
        .collect()
}
