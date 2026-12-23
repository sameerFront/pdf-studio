//! Security and metadata tools: protect (AES-256), unlock, permissions, metadata editing
//! and metadata removal. Encryption uses QPDF; passwords travel only through QPDF's
//! private argfile (see qpdf.rs). Reader permissions are not DRM.

use std::path::Path;

use lopdf::{Document, Object};
use serde::Deserialize;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::info::{encode_pdf_string, load_lopdf};
use crate::ops::OpOutput;
use crate::qpdf::{EncryptOptions, Permission, Qpdf, Secret, Source};

pub const MIN_PASSWORD_LEN: usize = 4;

pub fn protect(
    q: &Qpdf,
    src: &Source,
    user: Secret,
    owner: Option<Secret>,
    allow: Vec<Permission>,
    out: &Path,
    ctx: &JobContext,
) -> Result<OpOutput> {
    if user.expose().chars().count() < MIN_PASSWORD_LEN {
        return Err(EngineError::InvalidInput(format!("the password must have at least {MIN_PASSWORD_LEN} characters")));
    }
    let owner = owner.filter(|o| !o.is_empty()).unwrap_or_else(|| user.clone());
    let pages = q.page_count(src, ctx)?;
    let w = q.encrypt(src, &EncryptOptions { user_password: user, owner_password: owner, allow }, out, ctx)?;
    Ok(OpOutput::single(out, w, pages))
}

/// Restrict permissions: document opens without a password; an owner password is required
/// to change restrictions in compliant readers.
pub fn set_permissions(q: &Qpdf, src: &Source, owner: Secret, allow: Vec<Permission>, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    if owner.expose().chars().count() < MIN_PASSWORD_LEN {
        return Err(EngineError::InvalidInput(format!("the owner password must have at least {MIN_PASSWORD_LEN} characters")));
    }
    let pages = q.page_count(src, ctx)?;
    let w = q.encrypt(src, &EncryptOptions { user_password: Secret::new(""), owner_password: owner, allow }, out, ctx)?;
    Ok(OpOutput::single(out, w, pages))
}

/// Remove encryption. Requires the document's password (user or owner).
pub fn unlock(q: &Qpdf, src: &Source, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let state = q.encryption_state(&src.path, ctx)?;
    if state == crate::qpdf::EncryptionState::NotEncrypted {
        return Err(EngineError::InvalidInput("this document is not encrypted".into()));
    }
    if state == crate::qpdf::EncryptionState::RequiresPassword && src.password.as_ref().map(|p| p.is_empty()).unwrap_or(true) {
        return Err(EngineError::PasswordRequired);
    }
    let pages = q.page_count(src, ctx)?;
    let w = q.decrypt(src, out, ctx)?;
    Ok(OpOutput::single(out, w, pages))
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MetadataEdit {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
}

fn info_dict_mut(doc: &mut Document) -> Result<&mut lopdf::Dictionary> {
    let id = match doc.trailer.get(b"Info") {
        Ok(Object::Reference(r)) => *r,
        Ok(Object::Dictionary(d)) => {
            let d = d.clone();
            let id = doc.add_object(d);
            doc.trailer.set("Info", id);
            id
        }
        _ => {
            let id = doc.add_object(lopdf::Dictionary::new());
            doc.trailer.set("Info", id);
            id
        }
    };
    Ok(doc.get_dictionary_mut(id)?)
}

/// Edit Info fields. `Some("")` removes a field; `None` leaves it unchanged. XMP metadata,
/// which would otherwise contradict the edited fields, is removed and reported.
pub fn edit_metadata(input: &Path, password: Option<&Secret>, edit: &MetadataEdit, out: &Path) -> Result<OpOutput> {
    let mut doc = crate::ops::overlay::load_for_edit(input, password)?;
    let fields: [(&str, &Option<String>); 6] = [
        ("Title", &edit.title),
        ("Author", &edit.author),
        ("Subject", &edit.subject),
        ("Keywords", &edit.keywords),
        ("Creator", &edit.creator),
        ("Producer", &edit.producer),
    ];
    {
        let info = info_dict_mut(&mut doc)?;
        for (k, v) in fields {
            match v {
                Some(s) if s.is_empty() => {
                    info.remove(k.as_bytes());
                }
                Some(s) => {
                    if s.chars().count() > 4096 {
                        return Err(EngineError::InvalidInput(format!("{k} is too long")));
                    }
                    info.set(k, encode_pdf_string(s));
                }
                None => {}
            }
        }
    }
    let mut warnings = Vec::new();
    if doc.catalog().map(|c| c.has(b"Metadata")).unwrap_or(false) {
        doc.catalog_mut()?.remove(b"Metadata");
        warnings.push("XMP metadata was removed so it cannot contradict the edited fields".into());
    }
    let pages = doc.get_pages().len() as u32;
    doc.save(out).map_err(|e| EngineError::failed("lopdf", e))?;
    Ok(OpOutput::single(out, warnings, pages))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveMetadataOptions {
    pub info: bool,
    pub xmp: bool,
    pub attachments: bool,
    /// Author names (/T) and creation dates on annotations.
    pub annotation_authors: bool,
}

/// Remove document metadata. Page content, form field values and text are not touched;
/// the result lists what was removed and what is out of scope.
pub fn remove_metadata(
    q: &Qpdf,
    input: &Path,
    password: Option<&Secret>,
    o: &RemoveMetadataOptions,
    out: &Path,
    ctx: &JobContext,
) -> Result<OpOutput> {
    let mut doc = crate::ops::overlay::load_for_edit(input, password)?;
    let mut removed = Vec::new();
    if o.info && doc.trailer.remove(b"Info").is_some() {
        removed.push("document information dictionary");
    }
    if o.xmp {
        let mut n = 0;
        if doc.catalog_mut()?.remove(b"Metadata").is_some() {
            n += 1;
        }
        for obj in doc.objects.values_mut() {
            match obj {
                Object::Dictionary(d) => {
                    if d.remove(b"Metadata").is_some() {
                        n += 1;
                    }
                    d.remove(b"PieceInfo");
                }
                Object::Stream(s) => {
                    if s.dict.remove(b"Metadata").is_some() {
                        n += 1;
                    }
                    s.dict.remove(b"PieceInfo");
                }
                _ => {}
            }
        }
        if n > 0 {
            removed.push("XMP metadata streams");
        }
        doc.catalog_mut()?.remove(b"PieceInfo");
    }
    if o.attachments {
        let mut found = false;
        if let Ok(names_ref) = doc.catalog()?.get(b"Names").cloned() {
            let names_id = names_ref.as_reference().ok();
            let names = match names_id {
                Some(id) => doc.get_dictionary_mut(id).ok(),
                None => doc.catalog_mut()?.get_mut(b"Names").ok().and_then(|o| o.as_dict_mut().ok()),
            };
            if let Some(n) = names {
                found = n.remove(b"EmbeddedFiles").is_some();
            }
        }
        if doc.catalog_mut()?.remove(b"AF").is_some() {
            found = true;
        }
        // file attachment annotations
        for obj in doc.objects.values_mut() {
            if let Object::Dictionary(d) = obj {
                if d.get(b"Subtype").ok().and_then(|s| s.as_name().ok()) == Some(b"FileAttachment".as_slice()) {
                    d.remove(b"FS");
                    found = true;
                }
            }
        }
        if found {
            removed.push("embedded file attachments");
        }
    }
    if o.annotation_authors {
        let mut n = 0;
        for obj in doc.objects.values_mut() {
            if let Object::Dictionary(d) = obj {
                if d.get(b"Type").ok().and_then(|s| s.as_name().ok()) == Some(b"Annot".as_slice()) {
                    if d.remove(b"T").is_some() {
                        n += 1;
                    }
                    d.remove(b"CreationDate");
                    d.remove(b"M");
                }
            }
        }
        if n > 0 {
            removed.push("annotation author names");
        }
    }
    // remove unreachable objects (old metadata streams) before rewriting
    doc.prune_objects();
    let tmp = ctx.temp_path("meta", "pdf");
    doc.save(&tmp).map_err(|e| EngineError::failed("lopdf", e))?;
    // QPDF rewrite drops anything unreferenced and normalizes the file structure.
    let w = q.repair(&Source::new(&tmp), out, ctx)?;
    let pages = q.page_count(&Source::new(out), ctx)?;
    let mut warnings = w;
    warnings.push(format!(
        "Removed: {}. Not removed: text and images on pages, form field values, bookmarks and file names inside the content.",
        if removed.is_empty() { "nothing (no matching metadata found)".to_string() } else { removed.join(", ") }
    ));
    Ok(OpOutput::single(out, warnings, pages))
}

pub fn parse_permissions(list: &[String]) -> Result<Vec<Permission>> {
    list.iter()
        .map(|s| match s.as_str() {
            "print" => Ok(Permission::Print),
            "modify" => Ok(Permission::Modify),
            "extract" => Ok(Permission::Extract),
            "annotate" => Ok(Permission::Annotate),
            "fillForms" => Ok(Permission::FillForms),
            "assemble" => Ok(Permission::Assemble),
            other => Err(EngineError::InvalidInput(format!("unknown permission '{other}'"))),
        })
        .collect()
}

pub fn read_doc(input: &Path, password: Option<&Secret>) -> Result<Document> {
    load_lopdf(input, password)
}
