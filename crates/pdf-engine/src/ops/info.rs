//! Document inspection: page count, encryption, signatures, forms and metadata.

use std::path::Path;

use lopdf::{Document, Object};
use serde::Serialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::qpdf::{EncryptionState, Qpdf, Secret, Source};

/// Maximum file size we inspect with an in-memory parser.
pub const MAX_INSPECT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub creation_date: Option<String>,
    pub mod_date: Option<String>,
    pub has_xmp: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentInfo {
    pub page_count: Option<u32>,
    pub encryption: EncryptionState,
    pub pdf_version: Option<String>,
    pub has_signatures: bool,
    pub has_acroform: bool,
    pub has_xfa: bool,
    pub has_attachments: bool,
    pub has_javascript: bool,
    pub metadata: Metadata,
}

pub fn is_pdf_magic(path: &Path) -> Result<bool> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = [0u8; 1024];
    let n = f.read(&mut buf)?;
    Ok(buf[..n].windows(5).any(|w| w == b"%PDF-"))
}

pub fn load_lopdf(path: &Path, password: Option<&Secret>) -> Result<Document> {
    let size = std::fs::metadata(path)?.len();
    if size > MAX_INSPECT_BYTES {
        return Err(EngineError::ResourceLimit("file is too large to inspect".into()));
    }
    let bytes = std::fs::read(path)?;
    let doc = match password {
        Some(p) => Document::load_mem_with_options(&bytes, lopdf::LoadOptions::with_password(p.expose())),
        None => Document::load_mem(&bytes),
    };
    doc.map_err(|e| {
        let m = e.to_string().to_ascii_lowercase();
        if m.contains("password") || m.contains("decrypt") {
            if password.is_some() {
                EngineError::InvalidPassword
            } else {
                EngineError::PasswordRequired
            }
        } else {
            EngineError::UnsupportedFormat(format!("the PDF could not be parsed ({})", crate::process::redact(&e.to_string())))
        }
    })
}

fn text_of(doc: &Document, o: &Object) -> Option<String> {
    let o = doc.dereference(o).ok()?.1;
    match o {
        Object::String(bytes, _) => Some(decode_pdf_string(bytes)),
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        _ => None,
    }
}

/// Decode a PDF text string (UTF-16BE with BOM, UTF-8 with BOM, or PDFDocEncoding≈Latin-1).
pub fn decode_pdf_string(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let u: Vec<u16> = bytes[2..].chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&bytes[3..]).into_owned()
    } else {
        bytes.iter().map(|&b| b as char).collect()
    }
}

/// Encode as a PDF text string: PDFDocEncoding when ASCII, otherwise UTF-16BE with BOM.
pub fn encode_pdf_string(s: &str) -> Object {
    if s.is_ascii() {
        Object::string_literal(s)
    } else {
        let mut v = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            v.extend_from_slice(&u.to_be_bytes());
        }
        Object::String(v, lopdf::StringFormat::Hexadecimal)
    }
}

pub fn read_metadata(doc: &Document) -> Metadata {
    let mut m = Metadata::default();
    if let Ok(info) = doc.trailer.get(b"Info").and_then(|o| doc.dereference(o)).map(|(_, o)| o.clone()) {
        if let Ok(d) = info.as_dict() {
            let g = |k: &[u8]| d.get(k).ok().and_then(|o| text_of(doc, o));
            m.title = g(b"Title");
            m.author = g(b"Author");
            m.subject = g(b"Subject");
            m.keywords = g(b"Keywords");
            m.creator = g(b"Creator");
            m.producer = g(b"Producer");
            m.creation_date = g(b"CreationDate");
            m.mod_date = g(b"ModDate");
        }
    }
    m.has_xmp = doc.catalog().map(|c| c.has(b"Metadata")).unwrap_or(false);
    m
}

pub fn inspect(q: &Qpdf, path: &Path, password: Option<&Secret>, ctx: &JobContext) -> Result<DocumentInfo> {
    if !is_pdf_magic(path)? {
        return Err(EngineError::UnsupportedFormat("the file does not have a PDF header".into()));
    }
    let encryption = q.encryption_state(path, ctx)?;
    if encryption == EncryptionState::RequiresPassword && password.is_none() {
        return Ok(DocumentInfo {
            page_count: None,
            encryption,
            pdf_version: None,
            has_signatures: false,
            has_acroform: false,
            has_xfa: false,
            has_attachments: false,
            has_javascript: false,
            metadata: Metadata::default(),
        });
    }
    let src = Source::new(path).with_password(password.cloned());
    let page_count = q.page_count(&src, ctx)?;
    let doc = load_lopdf(path, password)?;
    let catalog = doc.catalog().ok();
    let acro =
        catalog.and_then(|c| c.get(b"AcroForm").ok()).and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_dict().ok().cloned());
    let has_acroform = acro.as_ref().map(|a| a.get(b"Fields").is_ok()).unwrap_or(false);
    let has_xfa = acro.as_ref().map(|a| a.has(b"XFA")).unwrap_or(false);
    let names =
        catalog.and_then(|c| c.get(b"Names").ok()).and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_dict().ok().cloned());
    let has_attachments = names.as_ref().map(|n| n.has(b"EmbeddedFiles")).unwrap_or(false);
    let mut has_javascript =
        names.as_ref().map(|n| n.has(b"JavaScript")).unwrap_or(false) || catalog.map(|c| c.has(b"OpenAction")).unwrap_or(false);
    let mut has_signatures = false;
    for obj in doc.objects.values() {
        if let Ok(d) = obj.as_dict() {
            let is_sig_field = d.get(b"FT").ok().and_then(|o| o.as_name().ok()) == Some(b"Sig".as_slice()) && d.has(b"V");
            let is_sig = d.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Sig".as_slice()) && d.has(b"ByteRange");
            if is_sig_field || is_sig {
                has_signatures = true;
            }
            if d.get(b"S").ok().and_then(|o| o.as_name().ok()) == Some(b"JavaScript".as_slice()) {
                has_javascript = true;
            }
        }
    }
    Ok(DocumentInfo {
        page_count: Some(page_count),
        encryption,
        pdf_version: Some(doc.version.clone()),
        has_signatures,
        has_acroform,
        has_xfa,
        has_attachments,
        has_javascript,
        metadata: read_metadata(&doc),
    })
}
