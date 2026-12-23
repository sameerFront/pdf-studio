//! Private-key operations through Windows CNG.
//!
//! The PKCS#12 (.pfx/.p12) file is parsed and decrypted by Windows itself
//! (`PFXImportCertStore`) into a temporary in-memory store. `PKCS12_NO_PERSIST_KEY`
//! keeps the private key ephemeral: nothing is written to the user's key containers or
//! certificate stores, and the key disappears when the store is closed. The key never
//! leaves CNG; only the hash to be signed is passed in.

use std::ptr;

use windows_sys::Win32::Foundation::{GetLastError, ERROR_INVALID_PASSWORD};
use windows_sys::Win32::Security::Cryptography::{
    CertCloseStore, CertEnumCertificatesInStore, CertGetCertificateContextProperty, CryptAcquireCertificatePrivateKey, NCryptFreeObject,
    NCryptSignHash, PFXImportCertStore, PFXIsPFXBlob, BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_SHA256_ALGORITHM, CERT_CONTEXT,
    CERT_NCRYPT_KEY_HANDLE_PROP_ID, CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG, CRYPT_ACQUIRE_SILENT_FLAG, CRYPT_INTEGER_BLOB, HCERTSTORE,
    NCRYPT_KEY_HANDLE, PKCS12_ALWAYS_CNG_KSP, PKCS12_NO_PERSIST_KEY,
};

use super::der_util::ecdsa_p1363_to_der;
use super::KeyAlg;
use crate::qpdf::Secret;
use crate::{EngineError, Result};

const NTE_BAD_KEYSET_PARAM: u32 = 0x8009_0013;
/// `HRESULT_FROM_WIN32(ERROR_INVALID_PASSWORD)`; PFXImportCertStore reports either form.
const HR_INVALID_PASSWORD: u32 = 0x8007_0056;

/// A certificate with a usable private key, loaded from a PKCS#12 file.
pub struct PfxSigner {
    store: HCERTSTORE,
    key: NCRYPT_KEY_HANDLE,
    free_key: bool,
    /// DER certificates: signer first, then the remaining certificates of the file.
    pub chain: Vec<Vec<u8>>,
    pub alg: KeyAlg,
}

// SAFETY: the handles are only used through `&self` methods that call thread-safe CNG
// functions; the struct is moved into a job thread and dropped there.
unsafe impl Send for PfxSigner {}

impl Drop for PfxSigner {
    fn drop(&mut self) {
        // SAFETY: handles were obtained from the matching acquire calls and are released once.
        unsafe {
            if self.free_key && self.key != 0 {
                NCryptFreeObject(self.key);
            }
            if !self.store.is_null() {
                CertCloseStore(self.store, 0);
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn cert_der(ctx: *const CERT_CONTEXT) -> Vec<u8> {
    let c = &*ctx;
    std::slice::from_raw_parts(c.pbCertEncoded, c.cbCertEncoded as usize).to_vec()
}

impl PfxSigner {
    pub fn open(pfx: &[u8], password: &Secret) -> Result<PfxSigner> {
        if pfx.is_empty() || pfx.len() > 1024 * 1024 {
            return Err(EngineError::InvalidInput("the certificate file is empty or too large".into()));
        }
        let blob = CRYPT_INTEGER_BLOB { cbData: pfx.len() as u32, pbData: pfx.as_ptr() as *mut u8 };
        // SAFETY: blob points to `pfx`, which outlives the call.
        if unsafe { PFXIsPFXBlob(&blob) } == 0 {
            return Err(EngineError::UnsupportedFormat("not a PKCS#12 (.pfx/.p12) certificate file".into()));
        }
        let mut pw = wide(password.expose());
        let flags = PKCS12_NO_PERSIST_KEY | PKCS12_ALWAYS_CNG_KSP;
        // SAFETY: valid blob and NUL-terminated UTF-16 password.
        let mut store = unsafe { PFXImportCertStore(&blob, pw.as_ptr(), flags) };
        if store.is_null() && password.is_empty() {
            // Files exported "without a password" use either an empty or a NULL password.
            // SAFETY: as above, NULL password is allowed.
            store = unsafe { PFXImportCertStore(&blob, ptr::null(), flags) };
        }
        pw.iter_mut().for_each(|c| *c = 0);
        if store.is_null() {
            // SAFETY: trivially safe.
            let err = unsafe { GetLastError() };
            return Err(if err == ERROR_INVALID_PASSWORD || err == HR_INVALID_PASSWORD {
                EngineError::InvalidPassword
            } else {
                EngineError::failed("windows-crypto", format!("the certificate file could not be opened (0x{err:08x})"))
            });
        }
        let mut signer = PfxSigner { store, key: 0, free_key: false, chain: Vec::new(), alg: KeyAlg::Rsa };
        let mut leaf: Option<Vec<u8>> = None;
        let mut acquire_err = 0u32;
        let mut others = Vec::new();
        let mut ctx: *const CERT_CONTEXT = ptr::null();
        loop {
            // SAFETY: enumerating our own store; the previous context is freed by the call.
            ctx = unsafe { CertEnumCertificatesInStore(store, ctx) };
            if ctx.is_null() {
                break;
            }
            // SAFETY: ctx is a valid context from the store.
            let der = unsafe { cert_der(ctx) };
            if leaf.is_none() {
                let mut key: NCRYPT_KEY_HANDLE = 0;
                let mut spec = 0u32;
                let mut must_free = 0i32;
                // SAFETY: out-pointers are valid locals.
                let ok = unsafe {
                    CryptAcquireCertificatePrivateKey(
                        ctx,
                        CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG | CRYPT_ACQUIRE_SILENT_FLAG,
                        ptr::null(),
                        &mut key,
                        &mut spec,
                        &mut must_free,
                    )
                };
                if ok == 0 {
                    // SAFETY: trivially safe.
                    acquire_err = unsafe { GetLastError() };
                }
                if ok != 0 && key != 0 {
                    signer.key = key;
                    signer.free_key = must_free != 0;
                    leaf = Some(der);
                    continue;
                }
                // Ephemeral (PKCS12_NO_PERSIST_KEY) keys have no key-provider info; CNG
                // exposes them as a handle property owned by the certificate context.
                let mut handle: NCRYPT_KEY_HANDLE = 0;
                let mut size = std::mem::size_of::<NCRYPT_KEY_HANDLE>() as u32;
                // SAFETY: the buffer is exactly one NCRYPT_KEY_HANDLE.
                let ok = unsafe {
                    CertGetCertificateContextProperty(
                        ctx,
                        CERT_NCRYPT_KEY_HANDLE_PROP_ID,
                        &mut handle as *mut _ as *mut core::ffi::c_void,
                        &mut size,
                    )
                };
                if ok != 0 && handle != 0 {
                    signer.key = handle;
                    signer.free_key = false; // released with the store
                    leaf = Some(der);
                    continue;
                }
            }
            others.push(der);
        }
        let leaf = leaf.ok_or_else(|| {
            EngineError::InvalidInput(format!(
                "the certificate file does not contain a private key; export it including the private key (0x{acquire_err:08x})"
            ))
        })?;
        signer.alg = super::key_alg_of(&leaf)?;
        signer.chain = super::order_chain(leaf, others);
        Ok(signer)
    }

    /// Sign a SHA-256 digest. Returns a PKCS#1 v1.5 signature (RSA) or a DER
    /// `ECDSA-Sig-Value` (ECDSA).
    pub fn sign_sha256(&self, digest: &[u8; 32]) -> Result<Vec<u8>> {
        let rsa_pad = BCRYPT_PKCS1_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM };
        let (pad, flags) = match self.alg {
            KeyAlg::Rsa => (&rsa_pad as *const _ as *const core::ffi::c_void, BCRYPT_PAD_PKCS1),
            KeyAlg::EcP256 | KeyAlg::EcP384 => (ptr::null(), 0),
        };
        let mut len = 0u32;
        // SAFETY: size query with valid key and digest buffers.
        let st = unsafe { NCryptSignHash(self.key, pad, digest.as_ptr(), 32, ptr::null_mut(), 0, &mut len, flags) };
        if st != 0 {
            return Err(sign_err(st));
        }
        let mut out = vec![0u8; len as usize];
        // SAFETY: `out` has the size CNG asked for.
        let st = unsafe { NCryptSignHash(self.key, pad, digest.as_ptr(), 32, out.as_mut_ptr(), len, &mut len, flags) };
        if st != 0 {
            return Err(sign_err(st));
        }
        out.truncate(len as usize);
        match self.alg {
            KeyAlg::Rsa => Ok(out),
            _ => ecdsa_p1363_to_der(&out),
        }
    }
}

fn sign_err(st: i32) -> EngineError {
    let code = st as u32;
    if code == NTE_BAD_KEYSET_PARAM {
        EngineError::UnsupportedFormat("this key type cannot sign with SHA-256".into())
    } else {
        EngineError::failed("windows-crypto", format!("signing failed (0x{code:08x})"))
    }
}
