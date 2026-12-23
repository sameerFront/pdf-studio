//! Runtime tool availability derived from engine discovery and verification status.
//! The frontend never hardcodes `available: true`.

use pdf_engine::engines::EngineSet;

use crate::commands::ToolAvailability;

/// Tools whose acceptance tests have not passed. They stay visibly disabled with a reason.
/// Tools whose acceptance tests have not passed (none at the moment).
const BLOCKED: &[(&str, &str)] = &[];

const QPDF_TOOLS: &[&str] = &[
    "merge-pdf",
    "split-pdf",
    "organize-pdf",
    "remove-pages",
    "extract-pages",
    "rotate-pdf",
    "duplicate-pages",
    "reverse-pages",
    "insert-pages",
    "images-to-pdf",
    "text-to-pdf",
    "extract-images",
    "compress-pdf",
    "repair-pdf",
    "protect-pdf",
    "unlock-pdf",
    "pdf-permissions",
    "edit-metadata",
    "remove-metadata",
    "watermark-pdf",
    "page-numbers",
    "header-footer",
    "crop-pdf",
    "sign-pdf",
    "edit-pdf",
    "fill-pdf-form",
];
const PDFIUM_TOOLS: &[&str] = &[
    "edit-original-text",
    "pdf-to-word",
    "pdf-to-excel",
    "pdf-to-powerpoint",
    "pdf-to-images",
    "pdf-to-text",
    "flatten-pdf",
    "redact-pdf",
    "compare-pdf",
    "edit-pdf",
    "organize-pdf",
    "crop-pdf",
    "sign-pdf",
];
const TESSERACT_TOOLS: &[&str] = &["ocr-pdf", "image-to-text", "scanned-pdf-to-text"];
const OFFICE_TOOLS: &[&str] = &["word-to-pdf", "excel-to-pdf", "powerpoint-to-pdf"];
const HTML_TOOLS: &[&str] = &["html-to-pdf"];
/// Certificate signing uses Windows CNG and the built-in verifier: no external engine.
const SIGNATURE_TOOLS: &[&str] = &["digital-signature", "verify-signature"];
/// PDF/A output is only offered when the independent validator (veraPDF) is installed.
const PDFA_TOOLS: &[&str] = &["pdf-to-pdfa"];

pub fn all_tool_ids() -> Vec<&'static str> {
    let mut v: Vec<&str> = Vec::new();
    for list in [QPDF_TOOLS, PDFIUM_TOOLS, TESSERACT_TOOLS, OFFICE_TOOLS, HTML_TOOLS, SIGNATURE_TOOLS, PDFA_TOOLS] {
        for t in list {
            if !v.contains(t) {
                v.push(t);
            }
        }
    }
    for (t, _) in BLOCKED {
        v.push(t);
    }
    v
}

pub fn compute(e: &EngineSet) -> Vec<ToolAvailability> {
    let pdfium = pdf_engine::pdfium::is_available();
    let qpdf = e.qpdf.is_some();
    all_tool_ids()
        .into_iter()
        .map(|id| {
            let reason: Option<&str> = if let Some((_, r)) = BLOCKED.iter().find(|(t, _)| *t == id) {
                Some(r)
            } else if !qpdf {
                Some("availability.qpdfMissing")
            } else if PDFIUM_TOOLS.contains(&id) && !pdfium {
                Some("availability.pdfiumMissing")
            } else if TESSERACT_TOOLS.contains(&id) && (e.tesseract.is_none() || e.tesseract_languages().is_empty()) {
                Some("availability.tesseractMissing")
            } else if OFFICE_TOOLS.contains(&id) && e.soffice.is_none() {
                Some("availability.libreofficeMissing")
            } else if PDFA_TOOLS.contains(&id) && e.verapdf.is_none() {
                Some("availability.pdfaValidator")
            } else if HTML_TOOLS.contains(&id) && e.edge.is_none() {
                Some("availability.htmlRendererMissing")
            } else {
                None
            };
            ToolAvailability { id: id.to_string(), available: reason.is_none(), reason_key: reason.map(String::from) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_engines_disable_tools_with_reasons() {
        let r = compute(&EngineSet::default());
        let merge = r.iter().find(|t| t.id == "merge-pdf").unwrap();
        assert!(!merge.available);
        assert_eq!(merge.reason_key.as_deref(), Some("availability.qpdfMissing"));
        let te = r.iter().find(|t| t.id == "edit-original-text").unwrap();
        assert_eq!(te.reason_key.as_deref(), Some("availability.qpdfMissing"));
        assert!(BLOCKED.is_empty(), "no tool is blocked any more");
        let word = r.iter().find(|t| t.id == "pdf-to-word").unwrap();
        assert_eq!(word.reason_key.as_deref(), Some("availability.qpdfMissing"), "needs engines, not blocked");
        assert!(r.iter().all(|t| t.available || t.reason_key.is_some()));
        assert!(r.iter().any(|t| t.id == "digital-signature") && r.iter().any(|t| t.id == "verify-signature"));
    }
}
