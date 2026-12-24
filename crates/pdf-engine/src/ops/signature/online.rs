//! Timestamps (RFC 3161) and certificate revocation through Windows CryptoAPI.
//!
//! [`request_timestamp`] and [`revocation`] are the only functions of the engine that use
//! the network. Both run only when the user asked for it in that very operation. A
//! timestamp request carries a hash of the signature value, never document content.

use std::ptr;

use windows_sys::Win32::Foundation::{GetLastError, CRYPT_E_REVOKED, FILETIME};
use windows_sys::Win32::Security::Cryptography::*;

use super::verify::RevocationStatus;
use crate::{EngineError, Result};

const TIMEOUT_MS: u32 = 20_000;

pub struct Token {
    /// Time asserted by the timestamp authority (unix seconds).
    pub time: i64,
    pub signer: Vec<u8>,
    pub certs: Vec<Vec<u8>>,
}

pub fn validate_url(url: &str) -> Result<()> {
    let host = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    let ok = url.len() <= 300 && url.bytes().all(|b| b.is_ascii_graphic()) && host.is_some_and(|h| !h.is_empty() && !h.starts_with('/'));
    ok.then_some(()).ok_or_else(|| EngineError::InvalidInput("the timestamp service address must start with http:// or https://".into()))
}

fn unix(ft: &FILETIME) -> i64 {
    let ticks = (ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64;
    ticks / 10_000_000 - 11_644_473_600
}

/// Owned certificate store.
struct Store(HCERTSTORE);

impl Drop for Store {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle is owned and closed once.
            unsafe { CertCloseStore(self.0, 0) };
        }
    }
}

/// Take ownership of the results of a timestamp call and copy what is needed.
///
/// # Safety
/// The pointers must come from a successful CryptRetrieveTimeStamp /
/// CryptVerifyTimeStampSignature call and must not be used afterwards.
unsafe fn take(ctx: *mut CRYPT_TIMESTAMP_CONTEXT, signer: *mut CERT_CONTEXT, store: HCERTSTORE) -> Option<(Vec<u8>, Token)> {
    let store = Store(store);
    let mut out = None;
    if !ctx.is_null() && !signer.is_null() && !(*ctx).pTimeStamp.is_null() {
        let der = |c: *const CERT_CONTEXT| std::slice::from_raw_parts((*c).pbCertEncoded, (*c).cbCertEncoded as usize).to_vec();
        let mut certs = Vec::new();
        let mut cur: *const CERT_CONTEXT = ptr::null();
        while !store.0.is_null() {
            cur = CertEnumCertificatesInStore(store.0, cur);
            if cur.is_null() {
                break;
            }
            certs.push(der(cur));
        }
        // Windows does not align this structure.
        let time = unix(&ptr::addr_of!((*(*ctx).pTimeStamp).ftTime).read_unaligned());
        let raw = std::slice::from_raw_parts((*ctx).pbEncoded, (*ctx).cbEncoded as usize).to_vec();
        out = Some((raw, Token { time, signer: der(signer), certs }));
    }
    if !signer.is_null() {
        CertFreeCertificateContext(signer);
    }
    if !ctx.is_null() {
        CryptMemFree(ctx as *const _);
    }
    out
}

/// Ask a timestamp authority for a token over SHA-256(`signature`).
pub fn request_timestamp(url: &str, signature: &[u8]) -> Result<Vec<u8>> {
    validate_url(url)?;
    let wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let mut nonce = *uuid::Uuid::new_v4().as_bytes();
    nonce[15] = nonce[15] & 0x7f | 1; // little-endian integer: positive, no leading zero
    let para = CRYPT_TIMESTAMP_PARA {
        fRequestCerts: 1,
        Nonce: CRYPT_INTEGER_BLOB { cbData: nonce.len() as u32, pbData: nonce.as_mut_ptr() },
        ..Default::default()
    };
    let (mut ctx, mut signer, mut store) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    // SAFETY: all inputs outlive the call; the outputs are handed to `take`.
    let ok = unsafe {
        CryptRetrieveTimeStamp(
            wide.as_ptr(),
            TIMESTAMP_NO_AUTH_RETRIEVAL,
            TIMEOUT_MS,
            szOID_NIST_sha256,
            &para,
            signature.as_ptr(),
            signature.len() as u32,
            &mut ctx,
            &mut signer,
            &mut store,
        )
    };
    if ok == 0 {
        // SAFETY: trivially safe.
        let code = unsafe { GetLastError() };
        return Err(EngineError::failed("timestamp", format!("no valid answer from the timestamp service (0x{code:08x})")));
    }
    // SAFETY: the call succeeded.
    let (raw, _) = unsafe { take(ctx, signer, store) }.ok_or_else(|| EngineError::failed("timestamp", "empty answer"))?;
    // Checked again exactly as a reader of the file would.
    verify_timestamp(&raw, signature).ok_or_else(|| EngineError::failed("timestamp", "the answer does not match the signature"))?;
    Ok(raw)
}

/// Check a token's own signature and that it covers `signature` (offline). Whether its
/// signer is trusted is decided by the caller.
pub fn verify_timestamp(token: &[u8], signature: &[u8]) -> Option<Token> {
    let (mut ctx, mut signer, mut store) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    // SAFETY: as above.
    unsafe {
        let ok = CryptVerifyTimeStampSignature(
            token.as_ptr(),
            token.len() as u32,
            signature.as_ptr(),
            signature.len() as u32,
            ptr::null_mut(),
            &mut ctx,
            &mut signer,
            &mut store,
        );
        if ok == 0 {
            return None;
        }
        take(ctx, signer, store).map(|t| t.1)
    }
}

/// Ask the issuers (OCSP/CRL) whether a certificate of `path` (signer first, root last)
/// was revoked. Call this only for chains that end in a trusted root: the addresses are
/// read from the certificates.
pub fn revocation(path: &[&[u8]]) -> RevocationStatus {
    struct Ctx(*mut CERT_CONTEXT);
    impl Drop for Ctx {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: owned context, freed once.
                unsafe { CertFreeCertificateContext(self.0) };
            }
        }
    }
    // SAFETY: the buffers outlive the call; Windows copies the encoded certificate.
    let certs: Vec<Ctx> =
        path.iter().map(|c| Ctx(unsafe { CertCreateCertificateContext(X509_ASN_ENCODING, c.as_ptr(), c.len() as u32) })).collect();
    if certs.len() < 2 || certs.iter().any(|c| c.0.is_null()) {
        return RevocationStatus::Unavailable;
    }
    let mut result = RevocationStatus::Good;
    for pair in certs.windows(2) {
        let para = CERT_REVOCATION_PARA {
            cbSize: std::mem::size_of::<CERT_REVOCATION_PARA>() as u32,
            pIssuerCert: pair[1].0,
            ..Default::default()
        };
        let mut status = CERT_REVOCATION_STATUS { cbSize: std::mem::size_of::<CERT_REVOCATION_STATUS>() as u32, ..Default::default() };
        let context = [pair[0].0 as *const core::ffi::c_void];
        // SAFETY: valid contexts and correctly sized structures.
        let ok =
            unsafe { CertVerifyRevocation(X509_ASN_ENCODING, CERT_CONTEXT_REVOCATION_TYPE, 1, context.as_ptr(), 0, &para, &mut status) };
        if ok == 0 {
            if status.dwError == CRYPT_E_REVOKED as u32 {
                return RevocationStatus::Revoked;
            }
            result = RevocationStatus::Unavailable;
        }
    }
    result
}
