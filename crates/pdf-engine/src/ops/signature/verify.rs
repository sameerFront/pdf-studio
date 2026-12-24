//! Signature verification. Each property is reported separately and never merged into
//! a single "valid" flag the user could over-read:
//!
//! * **integrity** — the signed byte ranges hash to the CMS `messageDigest` and the
//!   signer's public key verifies the signature over the exact signed-attribute bytes;
//! * **chain** — the signer certificate chains (signature-checked, CA constraints) to a
//!   root trusted by Windows (or a test anchor);
//! * **validity** — every chain certificate was valid at the *claimed* signing time;
//! * **timestamp** — whether a timestamp token covers the signature and who issued it;
//! * **revocation** — asked online only on request ([`Trust::with_revocation`]) and only
//!   for chains that end in a trusted root.

use std::sync::OnceLock;

use der::asn1::{ObjectIdentifier, OctetString};
use der::{Decode, Encode};
use lopdf::{Document, Object};
use ring::signature as rs;
use serde::Serialize;
use x509_cert::Certificate;

use super::der_util::{children, first_element_len, tlv};
use super::*;
use crate::qpdf::Secret;
use crate::{EngineError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Overall {
    /// Intact, trusted chain, certificates valid at the claimed signing time.
    Valid,
    /// Intact, but the signer's identity could not be confirmed (untrusted, incomplete
    /// or expired chain).
    IntactUnverifiedIdentity,
    /// The document changed after signing, or the signature does not verify.
    Invalid,
    /// The signature uses a format or algorithm this version cannot check.
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Integrity {
    Intact,
    /// The signed bytes' digest differs from the signed digest.
    Modified,
    /// The digest matches but the cryptographic signature does not verify.
    BadSignature,
    Malformed,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChainStatus {
    Trusted,
    /// Ends in a self-signed or otherwise untrusted root.
    Untrusted,
    /// An issuer certificate is missing.
    Incomplete,
    /// A certificate signature or CA constraint failed.
    Invalid,
    NotChecked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Validity {
    Valid,
    Expired,
    NotYetValid,
    NotChecked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TimestampStatus {
    None,
    /// Covers this signature and was issued by a trusted timestamp authority.
    Trusted,
    /// Covers this signature, but the authority could not be confirmed.
    Untrusted,
    /// Damaged, or made for something else.
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RevocationStatus {
    /// Not requested, or the certificate is not trusted anyway.
    NotChecked,
    Good,
    Revoked,
    /// The issuer did not give an answer.
    Unavailable,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureReport {
    pub field_name: String,
    pub kind: String,
    pub sub_filter: String,
    pub signer_name: Option<String>,
    pub signer_subject: Option<String>,
    pub issuer: Option<String>,
    pub serial: Option<String>,
    pub algorithm: Option<String>,
    pub claimed_signing_time: Option<String>,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact_info: Option<String>,
    pub overall: Overall,
    pub integrity: Integrity,
    pub covers_whole_file: bool,
    pub changes_after_signing: bool,
    pub chain: ChainStatus,
    pub chain_subjects: Vec<String>,
    pub validity: Validity,
    pub signer_cert_expired_now: bool,
    pub timestamp: TimestampStatus,
    pub timestamp_time: Option<String>,
    pub timestamp_authority: Option<String>,
    pub revocation: RevocationStatus,
    pub embedded_revocation_info: bool,
    /// Stable problem codes for the UI (`signatures.problem.<code>`).
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub signatures: Vec<SignatureReport>,
    pub file_size: u64,
    pub trust_source: String,
}

/// Trust anchors: optionally the Windows root store, plus explicit DER certificates.
pub struct Trust {
    pub system: bool,
    pub extra: Vec<Vec<u8>>,
    /// Contact the certificate issuers to ask whether certificates were revoked.
    pub revocation: bool,
}

impl Trust {
    pub fn system() -> Self {
        Trust { system: true, extra: vec![], revocation: false }
    }
    pub fn anchors(extra: Vec<Vec<u8>>) -> Self {
        Trust { system: false, extra, revocation: false }
    }
    pub fn with_revocation(mut self) -> Self {
        self.revocation = true;
        self
    }
    fn roots(&self) -> Vec<&[u8]> {
        let mut v: Vec<&[u8]> = self.extra.iter().map(Vec::as_slice).collect();
        if self.system {
            v.extend(system_roots().iter().map(Vec::as_slice));
        }
        v
    }
}

fn system_roots() -> &'static Vec<Vec<u8>> {
    static ROOTS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    ROOTS.get_or_init(|| rustls_native_certs::load_native_certs().certs.into_iter().map(|c| c.as_ref().to_vec()).collect())
}

// ───────────── PDF side: find signature fields

struct SigField {
    name: String,
    v: lopdf::Dictionary,
    v_ref: Option<lopdf::ObjectId>,
}

fn text(o: &Object) -> Option<String> {
    let b = o.as_str().ok()?;
    Some(if b.starts_with(&[0xfe, 0xff]) {
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        b.iter().map(|&c| c as char).collect()
    })
}

fn collect_fields(doc: &Document, o: &Object, prefix: &str, inherited_ft: Option<Vec<u8>>, out: &mut Vec<SigField>, depth: u32) {
    if depth > 32 {
        return;
    }
    let Ok(d) = resolve(doc, o).as_dict() else { return };
    let part = d.get(b"T").ok().and_then(text);
    let name = match (&part, prefix.is_empty()) {
        (Some(p), true) => p.clone(),
        (Some(p), false) => format!("{prefix}.{p}"),
        (None, _) => prefix.to_string(),
    };
    let ft = d.get(b"FT").ok().and_then(|f| f.as_name().ok()).map(|n| n.to_vec()).or(inherited_ft);
    if let Ok(kids) = d.get(b"Kids").and_then(|k| resolve(doc, k).as_array()) {
        // Only recurse into field kids (those with /T); widgets without /T are part of this field.
        let field_kids: Vec<&Object> = kids.iter().filter(|k| resolve(doc, k).as_dict().map(|kd| kd.has(b"T")).unwrap_or(false)).collect();
        if !field_kids.is_empty() {
            for k in field_kids {
                collect_fields(doc, k, &name, ft.clone(), out, depth + 1);
            }
            return;
        }
    }
    if ft.as_deref() != Some(b"Sig") {
        return;
    }
    let Ok(v) = d.get(b"V") else { return };
    let v_ref = match v {
        Object::Reference(r) => Some(*r),
        _ => None,
    };
    if let Ok(vd) = resolve(doc, v).as_dict() {
        out.push(SigField { name, v: vd.clone(), v_ref });
    }
}

fn certification_ref(doc: &Document) -> Option<lopdf::ObjectId> {
    let root = doc.trailer.get(b"Root").ok()?.as_reference().ok()?;
    let cat = doc.get_object(root).ok()?.as_dict().ok()?;
    let perms = resolve(doc, cat.get(b"Perms").ok()?).as_dict().ok()?;
    perms.get(b"DocMDP").ok()?.as_reference().ok()
}

fn has_dss(doc: &Document) -> bool {
    let Some(root) = doc.trailer.get(b"Root").ok().and_then(|r| r.as_reference().ok()) else { return false };
    doc.get_object(root).ok().and_then(|c| c.as_dict().ok()).map(|c| c.has(b"DSS")).unwrap_or(false)
}

/// Verify every signature in a PDF file.
pub fn verify_file(path: &std::path::Path, password: Option<&Secret>, trust: &Trust, now: i64) -> Result<VerifyReport> {
    let bytes = std::fs::read(path)?;
    verify_bytes(&bytes, password, trust, now)
}

pub fn verify_bytes(bytes: &[u8], password: Option<&Secret>, trust: &Trust, now: i64) -> Result<VerifyReport> {
    let doc = match password {
        Some(p) => Document::load_mem_with_options(bytes, lopdf::LoadOptions::with_password(p.expose()))
            .map_err(|_| EngineError::InvalidPassword)?,
        None => Document::load_mem(bytes)?,
    };
    let mut fields = Vec::new();
    if let Some(root) = doc.trailer.get(b"Root").ok().and_then(|r| r.as_reference().ok()) {
        if let Ok(cat) = doc.get_object(root).and_then(|c| c.as_dict()) {
            if let Ok(form) = cat.get(b"AcroForm") {
                if let Ok(form) = resolve(&doc, form).as_dict() {
                    if let Ok(list) = form.get(b"Fields").and_then(|f| resolve(&doc, f).as_array()) {
                        for f in list {
                            collect_fields(&doc, f, "", None, &mut fields, 0);
                        }
                    }
                }
            }
        }
    }
    let cert_ref = certification_ref(&doc);
    let dss = has_dss(&doc);
    let mut signatures: Vec<(usize, SignatureReport)> = fields
        .into_iter()
        .map(|f| {
            let end =
                f.v.get(b"ByteRange")
                    .ok()
                    .and_then(|b| b.as_array().ok())
                    .and_then(|a| a.get(3).zip(a.get(2)))
                    .and_then(|(d, c)| Some(c.as_i64().ok()? + d.as_i64().ok()?))
                    .unwrap_or(0);
            let certification = cert_ref.is_some() && cert_ref == f.v_ref;
            (end.max(0) as usize, check_one(bytes, &f, certification, dss, trust, now))
        })
        .collect();
    // Oldest revision first.
    signatures.sort_by_key(|(end, _)| *end);
    Ok(VerifyReport {
        signatures: signatures.into_iter().map(|(_, s)| s).collect(),
        file_size: bytes.len() as u64,
        trust_source: if trust.system { "windows".into() } else { "custom".into() },
    })
}

fn empty_report(f: &SigField, kind: &str, sub_filter: String) -> SignatureReport {
    SignatureReport {
        field_name: f.name.clone(),
        kind: kind.into(),
        sub_filter,
        signer_name: f.v.get(b"Name").ok().and_then(text),
        signer_subject: None,
        issuer: None,
        serial: None,
        algorithm: None,
        claimed_signing_time: None,
        reason: f.v.get(b"Reason").ok().and_then(text),
        location: f.v.get(b"Location").ok().and_then(text),
        contact_info: f.v.get(b"ContactInfo").ok().and_then(text),
        overall: Overall::Unsupported,
        integrity: Integrity::Unsupported,
        covers_whole_file: false,
        changes_after_signing: false,
        chain: ChainStatus::NotChecked,
        chain_subjects: vec![],
        validity: Validity::NotChecked,
        signer_cert_expired_now: false,
        timestamp: TimestampStatus::None,
        timestamp_time: None,
        timestamp_authority: None,
        revocation: RevocationStatus::NotChecked,
        embedded_revocation_info: false,
        problems: vec![],
    }
}

fn check_one(bytes: &[u8], f: &SigField, certification: bool, dss: bool, trust: &Trust, now: i64) -> SignatureReport {
    let sub_filter =
        f.v.get(b"SubFilter").ok().and_then(|s| s.as_name().ok()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
    let is_ts = f.v.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"DocTimeStamp".as_slice()) || sub_filter == "ETSI.RFC3161";
    let kind = if is_ts {
        "documentTimestamp"
    } else if certification {
        "certification"
    } else {
        "approval"
    };
    let mut r = empty_report(f, kind, sub_filter.clone());
    r.embedded_revocation_info = dss;
    let claimed_m = f.v.get(b"M").ok().and_then(text).and_then(|s| parse_pdf_date(&s));

    // ── byte range geometry
    let br: Vec<i64> =
        f.v.get(b"ByteRange")
            .ok()
            .and_then(|b| b.as_array().ok())
            .map(|a| a.iter().filter_map(|x| x.as_i64().ok()).collect())
            .unwrap_or_default();
    let len = bytes.len() as i64;
    let geometry_ok = br.len() == 4
        && br[0] == 0
        && br[1] > 0
        && br[2] > br[1]
        && br[3] >= 0
        && br[2] + br[3] <= len
        && bytes.get(br[1] as usize) == Some(&b'<')
        && bytes.get(br[2] as usize - 1) == Some(&b'>');
    if !geometry_ok {
        r.integrity = Integrity::Malformed;
        r.overall = Overall::Invalid;
        r.problems.push("byteRange".into());
        return r;
    }
    r.covers_whole_file = br[2] + br[3] == len;
    r.changes_after_signing = !r.covers_whole_file;
    if !matches!(sub_filter.as_str(), "adbe.pkcs7.detached" | "ETSI.CAdES.detached") {
        r.problems.push(if is_ts { "timestampNotSupported".into() } else { "subFilterNotSupported".into() });
        return r;
    }
    let ranges: [&[u8]; 2] = [&bytes[..br[1] as usize], &bytes[br[2] as usize..(br[2] + br[3]) as usize]];
    let contents = match f.v.get(b"Contents").ok().and_then(|c| c.as_str().ok()) {
        Some(c) => c,
        None => {
            r.integrity = Integrity::Malformed;
            r.overall = Overall::Invalid;
            return r;
        }
    };
    match check_cms(contents, &ranges, trust, now, claimed_m, &mut r) {
        Ok(()) => {}
        Err(code) => {
            if r.integrity == Integrity::Unsupported && code != "malformedCms" {
                r.problems.push(code.into());
            } else {
                r.integrity = Integrity::Malformed;
                r.problems.push(code.into());
            }
        }
    }
    r.overall = match r.integrity {
        Integrity::Intact => {
            if r.chain == ChainStatus::Trusted && r.validity == Validity::Valid && r.revocation != RevocationStatus::Revoked {
                Overall::Valid
            } else {
                Overall::IntactUnverifiedIdentity
            }
        }
        Integrity::Unsupported => Overall::Unsupported,
        _ => Overall::Invalid,
    };
    r
}

struct ParsedCert<'a> {
    der: &'a [u8],
    cert: Certificate,
    tbs: &'a [u8],
    sig: &'a [u8],
}

fn parse_cert(der: &[u8]) -> Option<ParsedCert<'_>> {
    let cert = Certificate::from_der(der).ok()?;
    let (outer, _) = tlv(der).ok()?;
    let parts = children(outer.content).ok()?;
    let tbs = parts.first()?.full;
    let bits = parts.get(2)?.content;
    if bits.first() != Some(&0) {
        return None;
    }
    Some(ParsedCert { der, cert, tbs, sig: &bits[1..] })
}

fn spki_parts(c: &Certificate) -> (ObjectIdentifier, Option<ObjectIdentifier>, &[u8]) {
    let s = &c.tbs_certificate.subject_public_key_info;
    let curve = s.algorithm.parameters.as_ref().and_then(|p| p.decode_as::<ObjectIdentifier>().ok());
    (s.algorithm.oid, curve, s.subject_public_key.raw_bytes())
}

fn rsa_bits(key: &[u8]) -> usize {
    let Ok((seq, _)) = tlv(key) else { return 0 };
    let Ok(parts) = children(seq.content) else { return 0 };
    let Some(n) = parts.first() else { return 0 };
    let m = n.content.iter().skip_while(|&&b| b == 0).count();
    m * 8
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

fn hash_of_oid(o: &ObjectIdentifier) -> Option<Hash> {
    Some(match *o {
        x if x == OID_SHA1 => Hash::Sha1,
        x if x == OID_SHA256 => Hash::Sha256,
        x if x == OID_SHA384 => Hash::Sha384,
        x if x == OID_SHA512 => Hash::Sha512,
        _ => return None,
    })
}

fn hash_name(h: Hash) -> &'static str {
    match h {
        Hash::Sha1 => "SHA-1",
        Hash::Sha256 => "SHA-256",
        Hash::Sha384 => "SHA-384",
        Hash::Sha512 => "SHA-512",
    }
}

/// Pick the ring verification algorithm for (signature OID, digest, key).
fn ring_alg(
    sig_oid: &ObjectIdentifier,
    digest: Option<Hash>,
    key: &Certificate,
) -> std::result::Result<(&'static dyn rs::VerificationAlgorithm, String, bool), &'static str> {
    let (key_oid, curve, key_bytes) = spki_parts(key);
    let hash = match *sig_oid {
        x if x == OID_SHA1_RSA => Some(Hash::Sha1),
        x if x == OID_SHA256_RSA || x == OID_ECDSA_SHA256 => Some(Hash::Sha256),
        x if x == OID_SHA384_RSA || x == OID_ECDSA_SHA384 => Some(Hash::Sha384),
        x if x == OID_SHA512_RSA => Some(Hash::Sha512),
        x if x == OID_RSA => digest,
        _ => None,
    }
    .ok_or("algorithmNotSupported")?;
    if key_oid == OID_RSA {
        if !(*sig_oid == OID_RSA
            || *sig_oid == OID_SHA1_RSA
            || *sig_oid == OID_SHA256_RSA
            || *sig_oid == OID_SHA384_RSA
            || *sig_oid == OID_SHA512_RSA)
        {
            return Err("algorithmNotSupported");
        }
        let bits = rsa_bits(key_bytes);
        let weak = bits < 2048 || hash == Hash::Sha1;
        let alg: &'static dyn rs::VerificationAlgorithm = match (bits >= 2048, hash) {
            (true, Hash::Sha1) => &rs::RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY,
            (true, Hash::Sha256) => &rs::RSA_PKCS1_2048_8192_SHA256,
            (true, Hash::Sha384) => &rs::RSA_PKCS1_2048_8192_SHA384,
            (true, Hash::Sha512) => &rs::RSA_PKCS1_2048_8192_SHA512,
            (false, Hash::Sha1) => &rs::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
            (false, Hash::Sha256) => &rs::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
            (false, Hash::Sha512) => &rs::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
            (false, Hash::Sha384) => return Err("algorithmNotSupported"),
        };
        return Ok((alg, format!("RSA-{bits} / {}", hash_name(hash)), weak));
    }
    if key_oid == OID_EC_PUBLIC_KEY && (*sig_oid == OID_ECDSA_SHA256 || *sig_oid == OID_ECDSA_SHA384) {
        let alg: &'static dyn rs::VerificationAlgorithm = match (curve, hash) {
            (Some(c), Hash::Sha256) if c == OID_P256 => &rs::ECDSA_P256_SHA256_ASN1,
            (Some(c), Hash::Sha384) if c == OID_P256 => &rs::ECDSA_P256_SHA384_ASN1,
            (Some(c), Hash::Sha256) if c == OID_P384 => &rs::ECDSA_P384_SHA256_ASN1,
            (Some(c), Hash::Sha384) if c == OID_P384 => &rs::ECDSA_P384_SHA384_ASN1,
            _ => return Err("algorithmNotSupported"),
        };
        let cname = if curve == Some(OID_P256) { "P-256" } else { "P-384" };
        return Ok((alg, format!("ECDSA {cname} / {}", hash_name(hash)), false));
    }
    Err("algorithmNotSupported")
}

fn digest_ranges(h: Hash, ranges: &[&[u8]]) -> Vec<u8> {
    let alg = match h {
        Hash::Sha1 => &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
        Hash::Sha256 => &ring::digest::SHA256,
        Hash::Sha384 => &ring::digest::SHA384,
        Hash::Sha512 => &ring::digest::SHA512,
    };
    let mut c = ring::digest::Context::new(alg);
    for r in ranges {
        c.update(r);
    }
    c.finish().as_ref().to_vec()
}

fn verify_cert_sig(child: &ParsedCert<'_>, issuer: &Certificate) -> bool {
    let Ok((alg, _, _)) = ring_alg(&child.cert.signature_algorithm.oid, None, issuer) else { return false };
    let (_, _, key) = spki_parts(issuer);
    rs::UnparsedPublicKey::new(alg, key).verify(child.tbs, child.sig).is_ok()
}

fn is_ca(c: &Certificate) -> bool {
    use x509_cert::ext::pkix::BasicConstraints;
    c.tbs_certificate
        .extensions
        .as_ref()
        .and_then(|exts| exts.iter().find(|e| e.extn_id == ObjectIdentifier::new_unwrap("2.5.29.19")))
        .and_then(|e| BasicConstraints::from_der(e.extn_value.as_bytes()).ok())
        .map(|b| b.ca)
        .unwrap_or(false)
}

fn key_usage_ok(c: &Certificate) -> bool {
    use x509_cert::ext::pkix::{KeyUsage, KeyUsages};
    match c
        .tbs_certificate
        .extensions
        .as_ref()
        .and_then(|exts| exts.iter().find(|e| e.extn_id == ObjectIdentifier::new_unwrap("2.5.29.15")))
    {
        None => true,
        Some(e) => KeyUsage::from_der(e.extn_value.as_bytes())
            .map(|k| k.0.contains(KeyUsages::DigitalSignature) || k.0.contains(KeyUsages::NonRepudiation))
            .unwrap_or(false),
    }
}

fn validity_at(c: &Certificate, t: i64) -> Validity {
    let v = &c.tbs_certificate.validity;
    if t < v.not_before.to_unix_duration().as_secs() as i64 {
        Validity::NotYetValid
    } else if t > v.not_after.to_unix_duration().as_secs() as i64 {
        Validity::Expired
    } else {
        Validity::Valid
    }
}

/// Follow issuers from `signer` to a trusted root; every signature on the way is checked.
/// Validity is that of the whole path at time `at`.
fn build_path<'a>(
    signer: &'a ParsedCert<'a>,
    certs: &'a [ParsedCert<'a>],
    roots: &'a [ParsedCert<'a>],
    at: i64,
) -> (ChainStatus, Validity, Vec<&'a ParsedCert<'a>>) {
    let mut path = vec![signer];
    let mut validity = validity_at(&signer.cert, at);
    let status = loop {
        let cur = *path.last().expect("non-empty path");
        if roots.iter().any(|a| a.der == cur.der || same_key_and_subject(&a.cert, &cur.cert)) {
            break ChainStatus::Trusted;
        }
        if path.len() > 10 {
            break ChainStatus::Invalid;
        }
        let issuer_name = cur.cert.tbs_certificate.issuer.to_der().ok();
        let self_signed = cur.cert.tbs_certificate.subject.to_der().ok() == issuer_name;
        if self_signed {
            break if verify_cert_sig(cur, &cur.cert) { ChainStatus::Untrusted } else { ChainStatus::Invalid };
        }
        let candidates =
            roots.iter().chain(certs.iter()).filter(|c| c.cert.tbs_certificate.subject.to_der().ok() == issuer_name && c.der != cur.der);
        let mut next = None;
        let mut found_name = false;
        for c in candidates {
            found_name = true;
            if verify_cert_sig(cur, &c.cert) {
                next = Some(c);
                break;
            }
        }
        match next {
            None if found_name => break ChainStatus::Invalid,
            None => break ChainStatus::Incomplete,
            Some(issuer) => {
                if !is_ca(&issuer.cert) {
                    break ChainStatus::Invalid;
                }
                let v = validity_at(&issuer.cert, at);
                if validity == Validity::Valid {
                    validity = v;
                }
                path.push(issuer);
            }
        }
    };
    (status, validity, path)
}

/// Timestamp certificates must be dedicated to timestamping.
fn is_timestamp_cert(c: &Certificate) -> bool {
    use x509_cert::ext::pkix::ExtendedKeyUsage;
    let ext = c.tbs_certificate.extensions.as_ref().and_then(|e| e.iter().find(|x| x.extn_id == ObjectIdentifier::new_unwrap("2.5.29.37")));
    ext.and_then(|e| ExtendedKeyUsage::from_der(e.extn_value.as_bytes()).ok())
        .is_some_and(|k| k.0.contains(&ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.8")))
}

#[cfg(windows)]
fn check_timestamp(token: &[u8], signature: &[u8], roots: &[ParsedCert<'_>], r: &mut SignatureReport) -> Option<i64> {
    r.timestamp = TimestampStatus::Invalid;
    let t = super::online::verify_timestamp(token, signature)?;
    let signer = parse_cert(&t.signer)?;
    let certs: Vec<ParsedCert<'_>> = t.certs.iter().filter_map(|c| parse_cert(c)).collect();
    r.timestamp_time = Some(iso_date(t.time));
    r.timestamp_authority = Some(common_name(&signer.cert.tbs_certificate.subject));
    let (chain, validity, _) = build_path(&signer, &certs, roots, t.time);
    let ok = chain == ChainStatus::Trusted && validity == Validity::Valid && is_timestamp_cert(&signer.cert);
    r.timestamp = if ok { TimestampStatus::Trusted } else { TimestampStatus::Untrusted };
    ok.then_some(t.time)
}

#[cfg(not(windows))]
fn check_timestamp(_: &[u8], _: &[u8], _: &[ParsedCert<'_>], r: &mut SignatureReport) -> Option<i64> {
    r.timestamp = TimestampStatus::Untrusted;
    None
}

fn same_key_and_subject(a: &Certificate, b: &Certificate) -> bool {
    a.tbs_certificate.subject.to_der().ok() == b.tbs_certificate.subject.to_der().ok()
        && a.tbs_certificate.subject_public_key_info.to_der().ok() == b.tbs_certificate.subject_public_key_info.to_der().ok()
}

fn check_cms(
    contents: &[u8],
    ranges: &[&[u8]; 2],
    trust: &Trust,
    now: i64,
    claimed_m: Option<i64>,
    r: &mut SignatureReport,
) -> std::result::Result<(), &'static str> {
    use cms::content_info::ContentInfo;
    use cms::signed_data::{SignedData, SignerIdentifier};

    let n = first_element_len(contents).map_err(|_| "malformedCms")?;
    let der = &contents[..n];
    let ci = ContentInfo::from_der(der).map_err(|_| "malformedCms")?;
    if ci.content_type != OID_SIGNED_DATA {
        return Err("malformedCms");
    }
    let sd: SignedData = ci.content.decode_as().map_err(|_| "malformedCms")?;
    if sd.signer_infos.0.len() != 1 {
        r.integrity = Integrity::Unsupported;
        return Err("multipleSigners");
    }
    // Raw signer-info and certificate bytes (never re-encoded).
    let (outer, _) = tlv(der).map_err(|_| "malformedCms")?;
    let ci_parts = children(outer.content).map_err(|_| "malformedCms")?;
    let explicit = ci_parts.get(1).ok_or("malformedCms")?;
    let (sd_tlv, _) = tlv(explicit.content).map_err(|_| "malformedCms")?;
    let sd_parts = children(sd_tlv.content).map_err(|_| "malformedCms")?;
    let raw_certs: Vec<&[u8]> = sd_parts
        .iter()
        .find(|t| t.tag == 0xa0)
        .map(|t| children(t.content).map(|c| c.iter().filter(|x| x.tag == 0x30).map(|x| x.full).collect()).unwrap_or_default())
        .unwrap_or_default();
    let signer_set = sd_parts.iter().rev().find(|t| t.tag == 0x31).ok_or("malformedCms")?;
    let (si_tlv, _) = tlv(signer_set.content).map_err(|_| "malformedCms")?;
    let si_parts = children(si_tlv.content).map_err(|_| "malformedCms")?;
    let signed_attrs_raw = si_parts.iter().find(|t| t.tag == 0xa0).map(|t| {
        let mut v = t.full.to_vec();
        v[0] = 0x31; // [0] IMPLICIT → SET OF, as signed (RFC 5652 §5.4)
        v
    });

    let si = sd.signer_infos.0.iter().next().ok_or("malformedCms")?;
    let certs: Vec<ParsedCert<'_>> = raw_certs.iter().filter_map(|d| parse_cert(d)).collect();
    let signer = certs
        .iter()
        .find(|c| match &si.sid {
            SignerIdentifier::IssuerAndSerialNumber(ias) => {
                c.cert.tbs_certificate.serial_number == ias.serial_number
                    && c.cert.tbs_certificate.issuer.to_der().ok() == ias.issuer.to_der().ok()
            }
            SignerIdentifier::SubjectKeyIdentifier(ski) => c
                .cert
                .tbs_certificate
                .extensions
                .as_ref()
                .and_then(|e| e.iter().find(|x| x.extn_id == ObjectIdentifier::new_unwrap("2.5.29.14")))
                .and_then(|x| OctetString::from_der(x.extn_value.as_bytes()).ok())
                .map(|k| k.as_bytes() == ski.0.as_bytes())
                .unwrap_or(false),
        })
        .ok_or("signerCertificateMissing")?;
    let tbs = &signer.cert.tbs_certificate;
    r.signer_subject = Some(tbs.subject.to_string());
    r.signer_name = Some(common_name(&tbs.subject));
    r.issuer = Some(tbs.issuer.to_string());
    r.serial = Some(tbs.serial_number.as_bytes().iter().map(|b| format!("{b:02X}")).collect());

    let digest = hash_of_oid(&si.digest_alg.oid);
    let (alg, alg_name, weak) = match ring_alg(&si.signature_algorithm.oid, digest, &signer.cert) {
        Ok(v) => v,
        Err(e) => {
            r.integrity = Integrity::Unsupported;
            return Err(e);
        }
    };
    r.algorithm = Some(alg_name);
    if weak {
        r.problems.push("weakAlgorithm".into());
    }
    let digest = digest.ok_or("algorithmNotSupported")?;
    let data_digest = digest_ranges(digest, ranges);

    // Signed attributes: messageDigest must match; signature is over the attribute bytes.
    let mut claimed = claimed_m;
    let message: Vec<u8> = match (&si.signed_attrs, &signed_attrs_raw) {
        (Some(attrs), Some(raw)) => {
            let md = attrs
                .iter()
                .find(|a| a.oid == OID_MESSAGE_DIGEST)
                .and_then(|a| a.values.iter().next())
                .and_then(|v| v.decode_as::<OctetString>().ok())
                .ok_or("messageDigestMissing")?;
            if let Some(t) = attrs
                .iter()
                .find(|a| a.oid == OID_SIGNING_TIME)
                .and_then(|a| a.values.iter().next())
                .and_then(|v| v.to_der().ok())
                .and_then(|d| x509_cert::time::Time::from_der(&d).ok())
            {
                claimed = Some(t.to_unix_duration().as_secs() as i64);
            }
            if attrs.iter().any(|a| a.oid == OID_ADBE_REVOCATION) {
                r.embedded_revocation_info = true;
            }
            if md.as_bytes() != data_digest.as_slice() {
                r.integrity = Integrity::Modified;
                return Ok(());
            }
            raw.clone()
        }
        (None, None) => ranges.concat(),
        _ => return Err("malformedCms"),
    };
    let (_, _, key) = spki_parts(&signer.cert);
    if rs::UnparsedPublicKey::new(alg, key).verify(&message, si.signature.as_bytes()).is_err() {
        r.integrity = Integrity::BadSignature;
        return Ok(());
    }
    r.integrity = Integrity::Intact;
    if !key_usage_ok(&signer.cert) {
        r.problems.push("keyUsage".into());
    }
    let roots_der = trust.roots();
    let roots: Vec<ParsedCert<'_>> = roots_der.iter().filter_map(|d| parse_cert(d)).collect();
    let token =
        si.unsigned_attrs.as_ref().and_then(|u| u.iter().find(|a| a.oid == OID_TIMESTAMP_TOKEN)).and_then(|a| a.values.iter().next());
    let stamped = match token.map(|t| t.to_der()) {
        Some(Ok(t)) => check_timestamp(&t, si.signature.as_bytes(), &roots, r),
        Some(Err(_)) => {
            r.timestamp = TimestampStatus::Invalid;
            None
        }
        None => None,
    };
    // A trusted timestamp proves the time; otherwise only the signer's claim is known.
    let at = stamped.or(claimed).unwrap_or(now);
    r.claimed_signing_time = claimed.map(iso_date);
    r.signer_cert_expired_now = validity_at(&signer.cert, now) == Validity::Expired;

    let (chain, validity, path) = build_path(signer, &certs, &roots, at);
    r.chain = chain;
    r.chain_subjects = path.iter().map(|c| common_name(&c.cert.tbs_certificate.subject)).collect();
    r.validity = validity;
    if r.chain == ChainStatus::Invalid {
        r.problems.push("chainSignature".into());
    }
    #[cfg(windows)]
    if trust.revocation && r.chain == ChainStatus::Trusted {
        r.revocation = super::online::revocation(&path.iter().map(|c| c.der).collect::<Vec<_>>());
        if r.revocation == RevocationStatus::Revoked {
            r.problems.push("revoked".into());
        }
    }
    Ok(())
}
