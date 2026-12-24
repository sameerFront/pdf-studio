//! Certificate-based digital signatures (PAdES baseline B-B style, `ETSI.CAdES.detached`)
//! and signature verification.
//!
//! Signing appends an *incremental update* to the original bytes, so earlier revisions
//! (and earlier signatures) stay byte-for-byte intact. The CMS `SignedData` structure is
//! built with the RustCrypto `cms`/`x509-cert` types; the private-key operation runs in
//! Windows CNG (see [`cng`]). A timestamp authority is contacted only when
//! the user chose one; otherwise the signature carries the signer-claimed time only and
//! this is reported as such.

pub mod der_util;
pub mod verify;

#[cfg(windows)]
pub mod cng;
#[cfg(windows)]
pub mod online;

use std::path::Path;

use der::asn1::{Any, ObjectIdentifier, OctetString, SetOfVec};
use der::{Decode, Encode};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use x509_cert::Certificate;

use crate::ops::overlay::{page_geom, PageGeom};
use crate::ops::OpOutput;
use crate::text_layout::{self, fmt, Align, FontEmbedder};
use crate::{EngineError, Result};

pub(crate) const OID_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
pub(crate) const OID_SIGNED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");
pub(crate) const OID_CONTENT_TYPE: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.3");
pub(crate) const OID_MESSAGE_DIGEST: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.4");
pub(crate) const OID_SIGNING_TIME: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.5");
pub(crate) const OID_SIGNING_CERT_V2: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.47");
pub(crate) const OID_TIMESTAMP_TOKEN: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.16.2.14");
pub(crate) const OID_ADBE_REVOCATION: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113583.1.1.8");
pub(crate) const OID_SHA1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.14.3.2.26");
pub(crate) const OID_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
pub(crate) const OID_SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.2");
pub(crate) const OID_SHA512: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.3");
pub(crate) const OID_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
pub(crate) const OID_SHA1_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.5");
pub(crate) const OID_SHA256_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
pub(crate) const OID_SHA384_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.12");
pub(crate) const OID_SHA512_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.13");
pub(crate) const OID_EC_PUBLIC_KEY: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
pub(crate) const OID_ECDSA_SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.2");
pub(crate) const OID_ECDSA_SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.4.3.3");
pub(crate) const OID_P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
pub(crate) const OID_P384: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.132.0.34");
pub(crate) const OID_CN: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.4.3");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAlg {
    Rsa,
    EcP256,
    EcP384,
}

pub(crate) fn der_err(e: der::Error) -> EngineError {
    EngineError::InvalidInput(format!("certificate data could not be parsed: {e}"))
}

pub(crate) fn sha256(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}

/// Key algorithm of a DER certificate's public key.
pub fn key_alg_of(cert_der: &[u8]) -> Result<KeyAlg> {
    let c = Certificate::from_der(cert_der).map_err(der_err)?;
    let spki = &c.tbs_certificate.subject_public_key_info;
    if spki.algorithm.oid == OID_RSA {
        return Ok(KeyAlg::Rsa);
    }
    if spki.algorithm.oid == OID_EC_PUBLIC_KEY {
        let curve = spki.algorithm.parameters.as_ref().and_then(|p| p.decode_as::<ObjectIdentifier>().ok());
        return match curve {
            Some(c) if c == OID_P256 => Ok(KeyAlg::EcP256),
            Some(c) if c == OID_P384 => Ok(KeyAlg::EcP384),
            _ => Err(EngineError::UnsupportedFormat("only P-256 and P-384 elliptic-curve keys are supported".into())),
        };
    }
    Err(EngineError::UnsupportedFormat("only RSA and ECDSA (P-256/P-384) certificates are supported".into()))
}

fn name_der(n: &x509_cert::name::Name) -> Vec<u8> {
    n.to_der().unwrap_or_default()
}

/// Order certificates as signer → issuer → … (remaining unrelated certificates last).
pub fn order_chain(leaf: Vec<u8>, mut others: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut chain = vec![leaf];
    while let Some(cur) = chain.last().and_then(|d| Certificate::from_der(d).ok()) {
        let issuer = name_der(&cur.tbs_certificate.issuer);
        if issuer == name_der(&cur.tbs_certificate.subject) {
            break; // self-signed: top of the chain
        }
        let pos =
            others.iter().position(|d| Certificate::from_der(d).map(|c| name_der(&c.tbs_certificate.subject) == issuer).unwrap_or(false));
        match pos {
            Some(i) => chain.push(others.remove(i)),
            None => break,
        }
    }
    chain.extend(others);
    chain
}

/// Common name of a certificate subject, falling back to the RFC 4514 string.
pub fn common_name(n: &x509_cert::name::Name) -> String {
    for rdn in n.0.iter() {
        for atv in rdn.0.iter() {
            if atv.oid == OID_CN {
                if let Ok(s) = atv.value.decode_as::<String>() {
                    return s;
                }
                if let Ok(s) = atv.value.decode_as::<der::asn1::PrintableStringRef<'_>>() {
                    return s.to_string();
                }
                if let Ok(s) = atv.value.decode_as::<der::asn1::Ia5StringRef<'_>>() {
                    return s.to_string();
                }
            }
        }
    }
    n.to_string()
}

// ───────────── time helpers (UTC, no time-zone database needed)

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn split_unix(t: i64) -> (i64, i64, i64, i64, i64, i64) {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    (y, m, d, secs / 3600, secs % 3600 / 60, secs % 60)
}

/// `D:YYYYMMDDHHmmSS+00'00'` (PDF date, UTC).
pub fn pdf_date(t: i64) -> String {
    let (y, m, d, h, mi, s) = split_unix(t);
    format!("D:{y:04}{m:02}{d:02}{h:02}{mi:02}{s:02}+00'00'")
}

/// ISO 8601 UTC string for reports.
pub fn iso_date(t: i64) -> String {
    let (y, m, d, h, mi, s) = split_unix(t);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Parse a PDF date (`D:YYYYMMDDHHmmSSOHH'mm'`, every part after the year optional).
pub fn parse_pdf_date(s: &str) -> Option<i64> {
    let s = s.strip_prefix("D:").unwrap_or(s);
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 4 {
        return None;
    }
    let part = |a: usize, b: usize, def: i64| digits.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(def);
    let (y, mo, d, h, mi, se) = (part(0, 4, 0), part(4, 6, 1), part(6, 8, 1), part(8, 10, 0), part(10, 12, 0), part(12, 14, 0));
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut t = days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se;
    let rest = &s[digits.len()..];
    let mut chars = rest.chars();
    if let Some(sign @ ('+' | '-')) = chars.next() {
        let tz: String = chars.filter(|c| c.is_ascii_digit()).collect();
        let oh = tz.get(0..2).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let om = tz.get(2..4).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let off = oh * 3600 + om * 60;
        t += if sign == '+' { -off } else { off };
    }
    Some(t)
}

// ───────────── signing

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignOptions {
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub contact_info: String,
    /// Visible signature on a page.
    #[serde(default)]
    pub stamp: Option<Stamp>,
    /// RFC 3161 service; contacted only when set.
    #[serde(default)]
    pub timestamp_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stamp {
    pub page: u32,
    /// Display points [x, y, width, height], origin top-left.
    pub rect: [f32; 4],
    /// Localized first line, e.g. "Digitally signed by".
    pub title: String,
}

impl SignOptions {
    fn validate(&self) -> Result<()> {
        let title = self.stamp.as_ref().map(|s| s.title.as_str()).unwrap_or_default();
        for v in [&self.reason, &self.location, &self.contact_info, title] {
            if v.chars().count() > 200 || v.chars().any(|c| c.is_control()) {
                return Err(EngineError::InvalidInput("signature details must be single lines of at most 200 characters".into()));
            }
        }
        if let Some(s) = &self.stamp {
            if !s.rect.iter().all(|v| v.is_finite()) || s.rect[2] < 40.0 || s.rect[3] < 15.0 {
                return Err(EngineError::InvalidInput("the visible signature is too small".into()));
            }
        }
        #[cfg(windows)]
        if let Some(u) = &self.timestamp_url {
            online::validate_url(u)?;
        }
        Ok(())
    }
}

/// Appearance of a visible signature (form XObject) with the fonts it needs; new objects
/// are added to `doc`.
fn stamp_appearance(doc: &mut Document, geom: &PageGeom, stamp: &Stamp, meta: &SigMeta, now: i64) -> Result<ObjectId> {
    let [_, _, w, h] = stamp.rect;
    let time = iso_date(now);
    let mut lines = vec![(stamp.title.clone(), 0.8), (meta.name.clone(), 1.3), (format!("{} {} UTC", &time[..10], &time[11..16]), 0.8)];
    lines.extend([&meta.reason, &meta.location].into_iter().filter(|s| !s.is_empty()).map(|s| (s.clone(), 0.8)));
    let pad = (h * 0.08).clamp(2.0, 6.0);
    let unit = ((h - 2.0 * pad) / (lines.iter().map(|l| l.1).sum::<f32>() * 1.35)).min(14.0);
    let mut fonts = FontEmbedder::new();
    let mut s = format!("q 0.1 0.25 0.55 RG 0.8 w 0.4 0.4 {} {} re S Q\n0.05 0.1 0.3 rg\n", fmt(w - 0.8), fmt(h - 0.8));
    let mut y = h - pad;
    for (text, rel) in lines.iter().filter(|l| !l.0.is_empty()) {
        let shaped = text_layout::shape_line(text);
        fonts.record(&shaped);
        y -= unit * rel * 1.35;
        let size = (unit * rel).min((w - 2.0 * pad) / shaped.width.max(0.001));
        let (x, align) = if text_layout::is_rtl_text(text) { (w - pad, Align::Right) } else { (pad, Align::Left) };
        s.push_str(&text_layout::draw_line_ops(&shaped, x, y + unit * rel * 0.35, size, align));
    }
    let mut res = Dictionary::new();
    for (name, id) in fonts.embed(doc)? {
        res.set(name, Object::Reference(id));
    }
    // Turned with the page so that it reads upright; viewers fit it into /Rect.
    let m = geom.display_matrix();
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), Object::Real(w), Object::Real(h)],
        "Matrix" => vec![Object::Real(m[0]), Object::Real(m[1]), Object::Real(m[2]), Object::Real(m[3]), 0.into(), 0.into()],
        "Resources" => dictionary! { "Font" => res },
    };
    Ok(doc.add_object(lopdf::Stream::new(dict, s.into_bytes())))
}

struct SigMeta {
    name: String,
    reason: String,
    location: String,
    contact: String,
    date: String,
}

/// PDF text string as UTF-16BE hex (`<FEFF…>`): no escaping pitfalls, any script.
fn pdf_text(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        out.push_str(&format!("{u:04X}"));
    }
    out.push('>');
    out
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

fn find_startxref(b: &[u8]) -> Result<usize> {
    let pos = rfind(b, b"startxref").ok_or_else(|| EngineError::UnsupportedFormat("the PDF has no cross-reference section".into()))?;
    let num: String =
        b[pos + 9..].iter().map(|&c| c as char).skip_while(|c| c.is_ascii_whitespace()).take_while(|c| c.is_ascii_digit()).collect();
    num.parse().map_err(|_| EngineError::UnsupportedFormat("the PDF cross-reference offset is invalid".into()))
}

fn obj_dict(doc: &Document, id: ObjectId) -> Result<&Dictionary> {
    Ok(doc.get_object(id)?.as_dict()?)
}

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap_or(o),
        _ => o,
    }
}

/// Refuse documents whose certification forbids any change (DocMDP P=1).
fn check_docmdp(doc: &Document, catalog: &Dictionary) -> Result<()> {
    let Ok(perms) = catalog.get(b"Perms") else { return Ok(()) };
    let Ok(perms) = resolve(doc, perms).as_dict() else { return Ok(()) };
    let Ok(mdp) = perms.get(b"DocMDP") else { return Ok(()) };
    let Ok(sig) = resolve(doc, mdp).as_dict() else { return Ok(()) };
    let refs = sig.get(b"Reference").map(|r| resolve(doc, r)).ok().and_then(|r| r.as_array().ok()).cloned().unwrap_or_default();
    for r in &refs {
        let Ok(d) = resolve(doc, r).as_dict() else { continue };
        let p = d
            .get(b"TransformParams")
            .ok()
            .and_then(|t| resolve(doc, t).as_dict().ok())
            .and_then(|t| t.get(b"P").ok())
            .and_then(|p| p.as_i64().ok())
            .unwrap_or(2);
        if p == 1 {
            return Err(EngineError::InvalidInput(
                "this document is certified with \"no changes allowed\"; adding a signature would invalidate the certification".into(),
            ));
        }
    }
    Ok(())
}

struct Update {
    bytes: Vec<u8>,
    /// Offset of the `<` that opens the /Contents hex string.
    contents_at: usize,
    byterange_at: usize,
    byterange_len: usize,
    pages: u32,
    warnings: Vec<String>,
}

const BYTERANGE_PLACEHOLDER: &str = "[0 0000000000 0000000000 0000000000]";

fn write_obj(out: &mut Vec<u8>, id: ObjectId, obj: &Object) -> Result<()> {
    out.extend_from_slice(format!("{} {} obj\n", id.0, id.1).as_bytes());
    lopdf::Writer::write_object(out, obj).map_err(|e| EngineError::failed("lopdf", e))?;
    out.extend_from_slice(b"\nendobj\n");
    Ok(())
}

fn field_names(doc: &Document, fields: &[Object]) -> Vec<Vec<u8>> {
    fields
        .iter()
        .filter_map(|f| resolve(doc, f).as_dict().ok())
        .filter_map(|d| d.get(b"T").ok())
        .filter_map(|t| t.as_str().ok().map(|s| s.to_vec()))
        .collect()
}

/// Build the incremental update with a zero-filled /Contents placeholder of
/// `capacity` bytes (hex-encoded: 2 × capacity characters).
fn build_update(orig: &[u8], meta: &SigMeta, stamp: Option<&Stamp>, now: i64, capacity: usize) -> Result<Update> {
    let mut doc = Document::load_mem(orig)?;
    if doc.is_encrypted() || doc.was_encrypted() {
        return Err(EngineError::InvalidInput(
            "password-protected PDFs cannot be signed in this version; remove the protection with Unlock PDF first".into(),
        ));
    }
    let prev = find_startxref(orig)?;
    let declared = doc.trailer.get(b"Size").ok().and_then(|s| s.as_i64().ok()).unwrap_or(0).max(0) as u32;
    let size = declared.max(doc.max_id + 1);
    let root_id = doc.trailer.get(b"Root")?.as_reference()?;
    let mut catalog = obj_dict(&doc, root_id)?.clone();
    check_docmdp(&doc, &catalog)?;
    let pages = doc.get_pages();
    if pages.is_empty() {
        return Err(EngineError::UnsupportedFormat("the PDF has no pages".into()));
    }
    let page_no = stamp.map_or(1, |s| s.page);
    let page_id = *pages.get(&page_no).ok_or_else(|| EngineError::InvalidPageRange(format!("page {page_no} does not exist")))?;
    let mut warnings = Vec::new();

    let sig_id: ObjectId = (size, 0);
    let field_id: ObjectId = (size + 1, 0);
    let mut changed: Vec<(ObjectId, Object)> = Vec::new();
    let mut rect = [0.0; 4];
    let mut appearance = None;
    if let Some(s) = stamp {
        let geom = page_geom(&doc, page_id)?;
        let [x, y, w, h] = s.rect;
        rect = geom.display_rect_to_user(x, y, w, h);
        doc.max_id = field_id.0;
        appearance = Some(stamp_appearance(&mut doc, &geom, s, meta, now)?);
        changed.extend(doc.objects.range((field_id.0 + 1, 0)..).map(|(id, o)| (*id, o.clone())));
    }
    let next_id = changed.iter().map(|(id, _)| id.0 + 1).max().unwrap_or(size + 2);
    let put = |id: ObjectId, o: Object, changed: &mut Vec<(ObjectId, Object)>| {
        if let Some(e) = changed.iter_mut().find(|(i, _)| *i == id) {
            e.1 = o;
        } else {
            changed.push((id, o));
        }
    };

    // Page /Annots gets the widget.
    let mut page = obj_dict(&doc, page_id)?.clone();
    match page.get(b"Annots") {
        Ok(Object::Reference(r)) => {
            let r = *r;
            let mut arr = doc.get_object(r)?.as_array()?.clone();
            arr.push(Object::Reference(field_id));
            put(r, Object::Array(arr), &mut changed);
        }
        Ok(Object::Array(a)) => {
            let mut a = a.clone();
            a.push(Object::Reference(field_id));
            page.set("Annots", Object::Array(a));
            put(page_id, Object::Dictionary(page), &mut changed);
        }
        _ => {
            page.set("Annots", Object::Array(vec![Object::Reference(field_id)]));
            put(page_id, Object::Dictionary(page), &mut changed);
        }
    }

    // AcroForm /Fields gets the field; /SigFlags = SignaturesExist | AppendOnly.
    let (form_id, mut form) = match catalog.get(b"AcroForm") {
        Ok(Object::Reference(r)) => (Some(*r), obj_dict(&doc, *r)?.clone()),
        Ok(Object::Dictionary(d)) => (None, d.clone()),
        _ => (None, Dictionary::new()),
    };
    if form.has(b"XFA") {
        warnings.push("this PDF contains an XFA form; some viewers may not show the signature".into());
    }
    let mut existing = Vec::new();
    match form.get(b"Fields") {
        Ok(Object::Reference(r)) => {
            let r = *r;
            let mut arr = doc.get_object(r)?.as_array()?.clone();
            existing = field_names(&doc, &arr);
            arr.push(Object::Reference(field_id));
            put(r, Object::Array(arr), &mut changed);
        }
        Ok(Object::Array(a)) => {
            existing = field_names(&doc, a);
            let mut a = a.clone();
            a.push(Object::Reference(field_id));
            form.set("Fields", Object::Array(a));
        }
        _ => form.set("Fields", Object::Array(vec![Object::Reference(field_id)])),
    }
    let flags = form.get(b"SigFlags").ok().and_then(|f| f.as_i64().ok()).unwrap_or(0) | 3;
    form.set("SigFlags", Object::Integer(flags));
    match form_id {
        Some(id) => put(id, Object::Dictionary(form), &mut changed),
        None => {
            catalog.set("AcroForm", Object::Dictionary(form));
            put(root_id, Object::Dictionary(catalog), &mut changed);
        }
    }
    let mut n = 1;
    let name = loop {
        let candidate = format!("Signature{n}");
        if !existing.iter().any(|e| e == candidate.as_bytes()) {
            break candidate;
        }
        n += 1;
    };

    let mut widget = Dictionary::new();
    widget.set("Type", Object::Name(b"Annot".to_vec()));
    widget.set("Subtype", Object::Name(b"Widget".to_vec()));
    widget.set("FT", Object::Name(b"Sig".to_vec()));
    widget.set("T", Object::string_literal(name));
    widget.set("V", Object::Reference(sig_id));
    widget.set("Rect", Object::Array(rect.iter().map(|v| Object::Real(*v)).collect()));
    if let Some(ap) = appearance {
        widget.set("AP", dictionary! { "N" => ap });
    }
    widget.set("F", Object::Integer(132)); // Print | Locked
    widget.set("P", Object::Reference(page_id));

    // ── write the update
    let mut out = orig.to_vec();
    if !matches!(out.last(), Some(b'\n' | b'\r')) {
        out.push(b'\n');
    }
    let mut offsets: Vec<(ObjectId, usize)> = Vec::new();
    for (id, obj) in &changed {
        offsets.push((*id, out.len()));
        write_obj(&mut out, *id, obj)?;
    }
    offsets.push((field_id, out.len()));
    write_obj(&mut out, field_id, &Object::Dictionary(widget))?;

    offsets.push((sig_id, out.len()));
    out.extend_from_slice(
        format!("{} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /ETSI.CAdES.detached /ByteRange ", sig_id.0).as_bytes(),
    );
    let byterange_at = out.len();
    out.extend_from_slice(BYTERANGE_PLACEHOLDER.as_bytes());
    out.extend_from_slice(b"\n/Contents ");
    let contents_at = out.len();
    out.push(b'<');
    out.resize(out.len() + capacity * 2, b'0');
    out.push(b'>');
    out.extend_from_slice(format!("\n/M ({})", meta.date).as_bytes());
    out.extend_from_slice(format!(" /Name {}", pdf_text(&meta.name)).as_bytes());
    for (k, v) in [("Reason", &meta.reason), ("Location", &meta.location), ("ContactInfo", &meta.contact)] {
        if !v.is_empty() {
            out.extend_from_slice(format!(" /{k} {}", pdf_text(v)).as_bytes());
        }
    }
    out.extend_from_slice(b" >>\nendobj\n");

    // Trailer pieces shared by both cross-reference flavours.
    let mut id_arr: Vec<Object> = Vec::new();
    let new_id = sha256(&[&orig[orig.len().saturating_sub(4096)..], meta.date.as_bytes()].concat())[..16].to_vec();
    match doc.trailer.get(b"ID").ok().and_then(|i| i.as_array().ok()) {
        Some(a) if !a.is_empty() => {
            id_arr.push(a[0].clone());
            id_arr.push(Object::String(new_id, lopdf::StringFormat::Hexadecimal));
        }
        _ => {
            id_arr.push(Object::String(new_id.clone(), lopdf::StringFormat::Hexadecimal));
            id_arr.push(Object::String(new_id, lopdf::StringFormat::Hexadecimal));
        }
    }
    let mut trailer = Dictionary::new();
    trailer.set("Root", Object::Reference(root_id));
    if let Ok(info @ Object::Reference(_)) = doc.trailer.get(b"Info") {
        trailer.set("Info", info.clone());
    }
    trailer.set("ID", Object::Array(id_arr));
    trailer.set("Prev", Object::Integer(prev as i64));

    offsets.sort_by_key(|(id, _)| id.0);
    let xref_at = out.len();
    if xref_at > u32::MAX as usize {
        return Err(EngineError::ResourceLimit("PDF larger than 4 GB".into()));
    }
    let uses_stream = matches!(doc.reference_table.cross_reference_type, lopdf::xref::XrefType::CrossReferenceStream);
    if uses_stream {
        // The original uses a cross-reference stream: the update must use one too.
        let xref_id = next_id;
        offsets.push(((xref_id, 0), xref_at));
        let mut data = Vec::new();
        let mut index = Vec::new();
        for ((id, generation), off) in &offsets {
            index.push(Object::Integer(*id as i64));
            index.push(Object::Integer(1));
            data.push(1u8);
            data.extend_from_slice(&(*off as u32).to_be_bytes());
            data.extend_from_slice(&generation.to_be_bytes());
        }
        trailer.set("Type", Object::Name(b"XRef".to_vec()));
        trailer.set("Size", Object::Integer(xref_id as i64 + 1));
        trailer.set("W", Object::Array(vec![1.into(), 4.into(), 2.into()]));
        trailer.set("Index", Object::Array(index));
        let stream = lopdf::Stream::new(trailer, data);
        write_obj(&mut out, (xref_id, 0), &Object::Stream(stream))?;
    } else {
        out.extend_from_slice(b"xref\n");
        for ((id, generation), off) in &offsets {
            out.extend_from_slice(format!("{id} 1\n{off:010} {generation:05} n\r\n").as_bytes());
        }
        trailer.set("Size", Object::Integer(next_id as i64));
        out.extend_from_slice(b"trailer\n");
        lopdf::Writer::write_object(&mut out, &Object::Dictionary(trailer)).map_err(|e| EngineError::failed("lopdf", e))?;
        out.push(b'\n');
    }
    out.extend_from_slice(format!("startxref\n{xref_at}\n%%EOF\n").as_bytes());
    Ok(Update { bytes: out, contents_at, byterange_at, byterange_len: BYTERANGE_PLACEHOLDER.len(), pages: pages.len() as u32, warnings })
}

/// Returns a timestamp token for a signature value.
pub type TimestampFn<'a> = dyn Fn(&[u8]) -> Result<Vec<u8>> + 'a;

/// Build a detached CMS `SignedData` over `content_digest` (SHA-256 of the byte ranges).
pub fn build_cms(
    chain: &[Vec<u8>],
    alg: KeyAlg,
    content_digest: &[u8; 32],
    sign: impl FnOnce(&[u8; 32]) -> Result<Vec<u8>>,
    timestamp: Option<&TimestampFn<'_>>,
) -> Result<Vec<u8>> {
    use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
    use cms::content_info::{CmsVersion, ContentInfo};
    use cms::signed_data::{CertificateSet, EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfo, SignerInfos};
    use x509_cert::attr::Attribute;
    use x509_cert::spki::AlgorithmIdentifierOwned;

    let leaf_der = chain.first().ok_or_else(|| EngineError::Internal("empty certificate chain".into()))?;
    let certs: Vec<Certificate> = chain.iter().map(|d| Certificate::from_der(d)).collect::<std::result::Result<_, _>>().map_err(der_err)?;
    let leaf = &certs[0];
    let attr = |oid: ObjectIdentifier, value: Vec<u8>| -> Result<Attribute> {
        Ok(Attribute { oid, values: SetOfVec::try_from(vec![Any::from_der(&value).map_err(der_err)?]).map_err(der_err)? })
    };
    let ess = {
        use der_util::enc;
        enc(0x30, &enc(0x30, &enc(0x30, &enc(0x04, &sha256(leaf_der)))))
    };
    let signed_attrs: SetOfVec<Attribute> = SetOfVec::try_from(vec![
        attr(OID_CONTENT_TYPE, OID_DATA.to_der().map_err(der_err)?)?,
        attr(OID_MESSAGE_DIGEST, OctetString::new(content_digest.to_vec()).map_err(der_err)?.to_der().map_err(der_err)?)?,
        attr(OID_SIGNING_CERT_V2, ess)?,
    ])
    .map_err(der_err)?;
    let to_sign = signed_attrs.to_der().map_err(der_err)?;
    let signature = sign(&sha256(&to_sign))?;
    let unsigned_attrs = match timestamp {
        Some(f) => Some(SetOfVec::try_from(vec![attr(OID_TIMESTAMP_TOKEN, f(&signature)?)?]).map_err(der_err)?),
        None => None,
    };
    let digest_alg = AlgorithmIdentifierOwned { oid: OID_SHA256, parameters: None };
    let signature_algorithm = match alg {
        KeyAlg::Rsa => AlgorithmIdentifierOwned { oid: OID_SHA256_RSA, parameters: Some(Any::null()) },
        KeyAlg::EcP256 | KeyAlg::EcP384 => AlgorithmIdentifierOwned { oid: OID_ECDSA_SHA256, parameters: None },
    };
    let si = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: leaf.tbs_certificate.issuer.clone(),
            serial_number: leaf.tbs_certificate.serial_number.clone(),
        }),
        digest_alg: digest_alg.clone(),
        signed_attrs: Some(signed_attrs),
        signature_algorithm,
        signature: OctetString::new(signature).map_err(der_err)?,
        unsigned_attrs,
    };
    let sd = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: SetOfVec::try_from(vec![digest_alg]).map_err(der_err)?,
        encap_content_info: EncapsulatedContentInfo { econtent_type: OID_DATA, econtent: None },
        certificates: Some(CertificateSet(
            SetOfVec::try_from(certs.into_iter().map(CertificateChoices::Certificate).collect::<Vec<_>>()).map_err(der_err)?,
        )),
        crls: None,
        signer_infos: SignerInfos(SetOfVec::try_from(vec![si]).map_err(der_err)?),
    };
    let ci = ContentInfo { content_type: OID_SIGNED_DATA, content: Any::encode_from(&sd).map_err(der_err)? };
    ci.to_der().map_err(der_err)
}

#[cfg(windows)]
fn fetch_timestamp(url: &str, signature: &[u8]) -> Result<Vec<u8>> {
    online::request_timestamp(url, signature)
}

#[cfg(not(windows))]
fn fetch_timestamp(_: &str, _: &[u8]) -> Result<Vec<u8>> {
    Err(EngineError::EngineMissing("timestamps are implemented with Windows CryptoAPI".into()))
}

/// Sign `input` into `out`. `sign` performs the private-key operation over a SHA-256
/// digest; `chain` is signer-first. `now` is the claimed signing time (unix seconds).
pub fn sign_with(
    input: &Path,
    chain: &[Vec<u8>],
    alg: KeyAlg,
    sign: impl FnOnce(&[u8; 32]) -> Result<Vec<u8>>,
    opts: &SignOptions,
    out: &Path,
    now: i64,
) -> Result<OpOutput> {
    opts.validate()?;
    let orig = std::fs::read(input)?;
    let leaf = Certificate::from_der(chain.first().ok_or_else(|| EngineError::Internal("empty chain".into()))?).map_err(der_err)?;
    let meta = SigMeta {
        name: common_name(&leaf.tbs_certificate.subject),
        reason: opts.reason.clone(),
        location: opts.location.clone(),
        contact: opts.contact_info.clone(),
        date: pdf_date(now),
    };
    // Reserve room for the chain, the signature and attributes (DER, not hex).
    let capacity =
        (chain.iter().map(Vec::len).sum::<usize>() + 4096 + if opts.timestamp_url.is_some() { 24_576 } else { 0 }).div_ceil(1024) * 1024;
    let mut u = build_update(&orig, &meta, opts.stamp.as_ref(), now, capacity)?;
    let a = u.contents_at;
    let b = a + 2 + capacity * 2;
    let total = u.bytes.len();
    let br = format!("[0 {} {} {}]", a, b, total - b);
    if br.len() > u.byterange_len {
        return Err(EngineError::Internal("byte range does not fit its placeholder".into()));
    }
    let padded = format!("{br:<width$}", width = u.byterange_len);
    u.bytes[u.byterange_at..u.byterange_at + u.byterange_len].copy_from_slice(padded.as_bytes());
    let mut h = Sha256::new();
    h.update(&u.bytes[..a]);
    h.update(&u.bytes[b..]);
    let digest: [u8; 32] = h.finalize().into();
    let fetch = opts.timestamp_url.as_deref().map(|url| move |sig: &[u8]| fetch_timestamp(url, sig));
    let cms = build_cms(chain, alg, &digest, sign, fetch.as_ref().map(|f| f as &TimestampFn<'_>))?;
    if cms.len() > capacity {
        return Err(EngineError::Internal("signature larger than the reserved space".into()));
    }
    let hex: String = cms.iter().map(|x| format!("{x:02X}")).collect();
    u.bytes[a + 1..a + 1 + hex.len()].copy_from_slice(hex.as_bytes());

    // Independent re-check of what we just produced, before anything is committed.
    let report = verify::verify_bytes(&u.bytes, None, &verify::Trust::anchors(vec![]), now)?;
    let last = report.signatures.last().ok_or_else(|| EngineError::OutputInvalid("the signature was not found after signing".into()))?;
    if last.integrity != verify::Integrity::Intact || !last.covers_whole_file {
        return Err(EngineError::OutputInvalid("the new signature did not verify".into()));
    }
    std::fs::write(out, &u.bytes)?;
    let mut warnings = u.warnings;
    if opts.timestamp_url.is_none() {
        warnings.push("no trusted timestamp was added; the signing time is the time claimed by this computer".into());
    }
    Ok(OpOutput::single(out, warnings, u.pages))
}

/// Sign with a PKCS#12 certificate file (Windows CNG performs the key operation).
#[cfg(windows)]
pub fn sign_pdf(input: &Path, pfx: &[u8], password: &crate::qpdf::Secret, opts: &SignOptions, out: &Path, now: i64) -> Result<OpOutput> {
    let signer = cng::PfxSigner::open(pfx, password)?;
    let leaf = Certificate::from_der(&signer.chain[0]).map_err(der_err)?;
    let validity = &leaf.tbs_certificate.validity;
    let (nb, na) = (validity.not_before.to_unix_duration().as_secs() as i64, validity.not_after.to_unix_duration().as_secs() as i64);
    if now > na {
        return Err(EngineError::InvalidInput("the certificate has expired".into()));
    }
    if now < nb {
        return Err(EngineError::InvalidInput("the certificate is not valid yet".into()));
    }
    let chain = signer.chain.clone();
    sign_with(input, &chain, signer.alg, |d| signer.sign_sha256(d), opts, out, now)
}

#[cfg(not(windows))]
pub fn sign_pdf(_: &Path, _: &[u8], _: &crate::qpdf::Secret, _: &SignOptions, _: &Path, _: i64) -> Result<OpOutput> {
    Err(EngineError::EngineMissing("certificate signing is implemented with Windows CNG".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_dates_roundtrip() {
        let t = 1_796_000_000; // 2026-11-29
        let s = pdf_date(t);
        assert_eq!(parse_pdf_date(&s), Some(t));
        assert_eq!(parse_pdf_date("D:20240101120000+02'00'"), Some(parse_pdf_date("D:20240101100000Z").unwrap()));
        assert_eq!(parse_pdf_date("D:2024"), parse_pdf_date("D:20240101000000"));
        assert!(parse_pdf_date("D:20241301").is_none());
        assert_eq!(iso_date(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_date(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn text_strings_are_utf16() {
        assert_eq!(pdf_text("Aب"), "<FEFF00410628>");
    }
}
