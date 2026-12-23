//! Independent output verification. A job is only reported as successful when its
//! output passes these checks; QPDF exit status alone is never trusted.

use std::path::Path;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::qpdf::{Qpdf, Secret, Source};

#[derive(Debug, Clone)]
pub struct VerifiedPdf {
    pub pages: u32,
    pub warnings: Vec<String>,
}

/// Verify a produced PDF: non-empty, PDF header, QPDF structural check passes, expected
/// page count (when known), and PDFium can open it (when PDFium is available).
pub fn verify_pdf(q: &Qpdf, path: &Path, password: Option<&Secret>, expected_pages: Option<u32>, ctx: &JobContext) -> Result<VerifiedPdf> {
    let meta = std::fs::metadata(path).map_err(|_| EngineError::OutputInvalid("no output file was produced".into()))?;
    if meta.len() == 0 {
        return Err(EngineError::OutputInvalid("output file is empty".into()));
    }
    if !crate::ops::info::is_pdf_magic(path)? {
        return Err(EngineError::OutputInvalid("output is not a PDF".into()));
    }
    let src = Source::new(path).with_password(password.cloned());
    let warnings = q.check(&src, ctx).map_err(|e| EngineError::OutputInvalid(format!("structural check failed: {e}")))?;
    let pages = q.page_count(&src, ctx)?;
    if let Some(exp) = expected_pages {
        if exp != pages {
            return Err(EngineError::OutputInvalid(format!("expected {exp} pages, found {pages}")));
        }
    }
    if crate::pdfium::is_available() {
        let n = crate::pdfium::with(|p| Ok(crate::pdfium::page_count(&crate::pdfium::open(p, path, password)?)))
            .map_err(|e| EngineError::OutputInvalid(format!("PDFium could not open the output: {e}")))?;
        if n != pages {
            return Err(EngineError::OutputInvalid(format!("PDFium sees {n} pages, QPDF sees {pages}")));
        }
    }
    Ok(VerifiedPdf { pages, warnings })
}

/// Verify an image output by decoding its header and dimensions.
pub fn verify_image(path: &Path, expected_format: image::ImageFormat) -> Result<(u32, u32)> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    match reader.format() {
        Some(f) if f == expected_format => {}
        other => return Err(EngineError::OutputInvalid(format!("expected {expected_format:?}, found {other:?}"))),
    }
    let dims = reader.into_dimensions()?;
    if dims.0 == 0 || dims.1 == 0 {
        return Err(EngineError::OutputInvalid("image has zero size".into()));
    }
    Ok(dims)
}

/// Verify a UTF-8 text output.
pub fn verify_text(path: &Path) -> Result<usize> {
    let bytes = std::fs::read(path)?;
    let s = String::from_utf8(bytes).map_err(|_| EngineError::OutputInvalid("text output is not valid UTF-8".into()))?;
    Ok(s.chars().count())
}
