//! Shared OOXML helpers: XML escaping, font-name cleanup and the zip package writer.

use std::io::Write;
use std::path::Path;

use crate::{EngineError, Result};

/// Escape text for XML element content / attribute values, dropping characters that
/// XML 1.0 does not allow (PDF text can contain arbitrary control codes).
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            '\t' | '\n' | '\r' => o.push(c),
            c if (c as u32) < 0x20 || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => o.push(c),
        }
    }
    o
}

/// Turn a PDF font name ("ABCDEF+Arial-BoldMT", "TimesNewRomanPSMT") into a family
/// name an Office application can match.
pub fn family(pdf_font: &str) -> String {
    let n = pdf_font.split_once('+').map(|(_, b)| b).unwrap_or(pdf_font);
    let base = n.split([',', '-']).next().unwrap_or(n);
    let base = base.trim_end_matches("MT").trim_end_matches("PS").trim_end_matches("PSMT");
    let known = [
        ("TimesNewRoman", "Times New Roman"),
        ("Times", "Times New Roman"),
        ("Arial", "Arial"),
        ("Helvetica", "Arial"),
        ("CourierNew", "Courier New"),
        ("Courier", "Courier New"),
        ("Calibri", "Calibri"),
        ("Cambria", "Cambria"),
        ("Georgia", "Georgia"),
        ("Verdana", "Verdana"),
        ("Tahoma", "Tahoma"),
        ("SegoeUI", "Segoe UI"),
        ("NotoSansArabic", "Noto Sans Arabic"),
        ("NotoNaskhArabic", "Noto Naskh Arabic"),
        ("NotoSans", "Noto Sans"),
        ("Inter", "Inter"),
        ("TraditionalArabic", "Traditional Arabic"),
        ("SimplifiedArabic", "Simplified Arabic"),
    ];
    for (k, v) in known {
        if base.eq_ignore_ascii_case(k) || base.replace(' ', "").eq_ignore_ascii_case(k) {
            return v.to_string();
        }
    }
    if base.is_empty() || base.chars().any(|c| !(c.is_ascii_alphanumeric() || c == ' ')) {
        return "Calibri".into();
    }
    // Split CamelCase ("SourceSansPro" → "Source Sans Pro").
    let mut out = String::new();
    for (i, c) in base.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() && !out.ends_with(' ') && base.chars().nth(i - 1).is_some_and(|p| p.is_ascii_lowercase()) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

pub fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// Write a zip package. `[Content_Types].xml` must be the first entry.
pub fn write_package(out: &Path, parts: &[(String, Vec<u8>)]) -> Result<()> {
    let f = std::fs::File::create(out)?;
    let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
    for (name, data) in parts {
        let stored = name.ends_with(".png") || name.ends_with(".jpeg") || name.ends_with(".jpg");
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(if stored { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated })
            .last_modified_time(zip::DateTime::default());
        z.start_file(name.as_str(), opts).map_err(|e| EngineError::failed("zip", e))?;
        z.write_all(data)?;
    }
    let mut w = z.finish().map_err(|e| EngineError::failed("zip", e))?;
    w.flush()?;
    Ok(())
}

/// Structural self-check of a produced package: it opens as a zip and contains the
/// required parts (independent readers are used in the tests).
pub fn check_package(path: &Path, required: &[&str]) -> Result<()> {
    let f = std::fs::File::open(path)?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| EngineError::OutputInvalid(format!("not a valid package: {e}")))?;
    for r in required {
        z.by_name(r).map_err(|_| EngineError::OutputInvalid(format!("package part {r} is missing")))?;
    }
    Ok(())
}

pub const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_and_families() {
        assert_eq!(esc("a<b>&\"c'\u{1}d"), "a&lt;b&gt;&amp;&quot;c&apos;d");
        assert_eq!(family("ABCDEF+Arial-BoldMT"), "Arial");
        assert_eq!(family("TimesNewRomanPSMT"), "Times New Roman");
        assert_eq!(family("NotoSansArabic-Regular"), "Noto Sans Arabic");
        assert_eq!(family("SourceSansPro-Regular"), "Source Sans Pro");
        assert_eq!(family("F1"), "F1");
    }
}
