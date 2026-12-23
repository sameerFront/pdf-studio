//! Certificate signatures with real cryptography.
//!
//! Test certificates and PKCS#12 files are generated with OpenSSL (the one shipped with
//! Git for Windows, or `PDF_STUDIO_OPENSSL`). Signing goes through Windows CNG; every
//! signature is then checked by our verifier **and independently by `openssl cms
//! -verify`** over the extracted byte ranges. When OpenSSL is missing the tests print
//! `SKIPPED (openssl missing)` and return, and the test report must list them as NOT RUN.

#![cfg(windows)]

mod common;
use common::*;

use std::path::{Path, PathBuf};
use std::process::Command;

use pdf_engine::fixtures;
use pdf_engine::ops::signature::verify::{self, ChainStatus, Integrity, Overall, TimestampStatus, Trust, Validity};
use pdf_engine::ops::signature::{self as sig, SignOptions};
use pdf_engine::qpdf::Secret;

fn openssl() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PDF_STUDIO_OPENSSL") {
        return Some(PathBuf::from(p));
    }
    ["C:/Program Files/Git/usr/bin/openssl.exe", "C:/Program Files/Git/mingw64/bin/openssl.exe"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

struct Pki {
    ossl: PathBuf,
    dir: PathBuf,
}

impl Pki {
    fn run(&self, args: &[&str]) -> std::process::Output {
        let o = Command::new(&self.ossl).args(args).current_dir(&self.dir).env("MSYS_NO_PATHCONV", "1").output().expect("run openssl");
        assert!(o.status.success(), "openssl {:?} failed: {}", args, String::from_utf8_lossy(&o.stderr));
        o
    }
    fn p(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
    fn der(&self, pem: &str) -> Vec<u8> {
        let der = format!("{pem}.der");
        self.run(&["x509", "-in", pem, "-outform", "DER", "-out", &der]);
        std::fs::read(self.p(&der)).unwrap()
    }

    /// Test CA + RSA signer + EC signer + cert-only and legacy PKCS#12 variants.
    fn new(env: &Env) -> Option<Pki> {
        let ossl = openssl()?;
        let dir = env.path("pki");
        std::fs::create_dir_all(&dir).unwrap();
        let k = Pki { ossl, dir };
        std::fs::write(
            k.p("ca.ext"),
            "basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n",
        )
        .unwrap();
        std::fs::write(k.p("leaf.ext"), "basicConstraints=CA:FALSE\nkeyUsage=critical,digitalSignature,nonRepudiation\n").unwrap();
        std::fs::write(k.p("enc.ext"), "basicConstraints=CA:FALSE\nkeyUsage=critical,keyEncipherment\n").unwrap();
        k.run(&[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            "ca.key",
            "-out",
            "ca.pem",
            "-days",
            "3650",
            "-subj",
            "/CN=PDF Studio Test CA",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
        ]);
        for (name, newkey, subj, ext) in [
            ("rsa", vec!["-newkey", "rsa:2048"], "/CN=Test Signer RSA/O=PDF Studio Tests", "leaf.ext"),
            ("ec", vec!["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256"], "/CN=Test Signer EC", "leaf.ext"),
            ("enc", vec!["-newkey", "rsa:2048"], "/CN=Encryption Only", "enc.ext"),
        ] {
            let (key, csr) = (format!("{name}.key"), format!("{name}.csr"));
            let mut a = vec!["req"];
            a.extend(newkey);
            a.extend(["-nodes", "-keyout", &key, "-out", &csr, "-subj", subj]);
            k.run(&a);
            k.run(&[
                "x509",
                "-req",
                "-in",
                &format!("{name}.csr"),
                "-CA",
                "ca.pem",
                "-CAkey",
                "ca.key",
                "-CAcreateserial",
                "-out",
                &format!("{name}.pem"),
                "-days",
                "365",
                "-extfile",
                ext,
            ]);
            k.run(&[
                "pkcs12",
                "-export",
                "-inkey",
                &format!("{name}.key"),
                "-in",
                &format!("{name}.pem"),
                "-certfile",
                "ca.pem",
                "-out",
                &format!("{name}.pfx"),
                "-passout",
                "pass:Test-pw1",
            ]);
        }
        // Self-signed signer (no CA) and legacy 3DES/SHA-1 PKCS#12 (older Windows exports).
        k.run(&[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            "self.key",
            "-out",
            "self.pem",
            "-days",
            "30",
            "-subj",
            "/CN=Self Signed Person",
            "-addext",
            "keyUsage=digitalSignature",
        ]);
        k.run(&["pkcs12", "-export", "-inkey", "self.key", "-in", "self.pem", "-out", "self.pfx", "-passout", "pass:"]);
        k.run(&[
            "pkcs12",
            "-export",
            "-inkey",
            "rsa.key",
            "-in",
            "rsa.pem",
            "-certfile",
            "ca.pem",
            "-out",
            "legacy.pfx",
            "-passout",
            "pass:Test-pw1",
            "-keypbe",
            "PBE-SHA1-3DES",
            "-certpbe",
            "PBE-SHA1-3DES",
            "-macalg",
            "sha1",
        ]);
        k.run(&["pkcs12", "-export", "-nokeys", "-in", "rsa.pem", "-out", "nokey.pfx", "-passout", "pass:Test-pw1"]);
        Some(k)
    }
}

fn pfx(k: &Pki, name: &str) -> Vec<u8> {
    std::fs::read(k.p(&format!("{name}.pfx"))).unwrap()
}

fn opts() -> SignOptions {
    SignOptions { reason: "Approved — موافق".into(), location: "Riyadh".into(), contact_info: "signer@example.test".into() }
}

fn ca_trust(k: &Pki) -> Trust {
    Trust::anchors(vec![k.der("ca.pem")])
}

/// Independent check: OpenSSL verifies the CMS over the bytes covered by /ByteRange.
fn openssl_verifies(k: &Pki, pdf: &Path, index: usize) -> bool {
    let bytes = std::fs::read(pdf).unwrap();
    let doc = lopdf::Document::load_mem(&bytes).unwrap();
    let mut sigs: Vec<(Vec<i64>, Vec<u8>)> = doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| d.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Sig".as_slice()))
        .map(|d| {
            let br = d.get(b"ByteRange").unwrap().as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect::<Vec<_>>();
            (br, d.get(b"Contents").unwrap().as_str().unwrap().to_vec())
        })
        .collect();
    sigs.sort_by_key(|(br, _)| br[2] + br[3]);
    let (br, contents) = &sigs[index];
    let n = pdf_engine::ops::signature::der_util::first_element_len(contents).unwrap();
    let data = [&bytes[..br[1] as usize], &bytes[br[2] as usize..(br[2] + br[3]) as usize]].concat();
    std::fs::write(k.p("data.bin"), data).unwrap();
    std::fs::write(k.p("sig.der"), &contents[..n]).unwrap();
    let o = Command::new(&k.ossl)
        .args([
            "cms",
            "-verify",
            "-inform",
            "DER",
            "-in",
            "sig.der",
            "-content",
            "data.bin",
            "-binary",
            "-CAfile",
            "ca.pem",
            "-purpose",
            "any",
            "-out",
            "verified.out",
        ])
        .current_dir(&k.dir)
        .output()
        .unwrap();
    o.status.success() && String::from_utf8_lossy(&o.stderr).contains("Verification successful")
}

fn sample(env: &Env, name: &str) -> PathBuf {
    env.write(name, &fixtures::labeled("Contract page", 3))
}

#[test]
fn rsa_signature_verifies_and_is_independently_valid() {
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let input = sample(&env, "in.pdf");
    let before = sha256(&input);
    let out = env.path("signed.pdf");
    let r = sig::sign_pdf(&input, &pfx(&k, "rsa"), &Secret::new("Test-pw1"), &opts(), &out, now()).unwrap();
    assert_eq!(r.files[0].1, 3);
    assert!(r.warnings.iter().any(|w| w.contains("timestamp")), "offline: no timestamp is disclosed");
    assert_eq!(sha256(&input), before, "source untouched");
    // Incremental update: the original bytes are a prefix of the signed file.
    let (orig, signed) = (std::fs::read(&input).unwrap(), std::fs::read(&out).unwrap());
    assert!(signed.starts_with(&orig));

    let rep = verify::verify_file(&out, None, &ca_trust(&k), now()).unwrap();
    assert_eq!(rep.signatures.len(), 1);
    let s = &rep.signatures[0];
    assert_eq!(s.integrity, Integrity::Intact);
    assert_eq!(s.chain, ChainStatus::Trusted);
    assert_eq!(s.validity, Validity::Valid);
    assert_eq!(s.overall, Overall::Valid);
    assert!(s.covers_whole_file && !s.changes_after_signing);
    assert_eq!(s.signer_name.as_deref(), Some("Test Signer RSA"));
    assert_eq!(s.chain_subjects, vec!["Test Signer RSA", "PDF Studio Test CA"]);
    assert_eq!(s.algorithm.as_deref(), Some("RSA-2048 / SHA-256"));
    assert_eq!(s.reason.as_deref(), Some("Approved — موافق"));
    assert_eq!(s.sub_filter, "ETSI.CAdES.detached");
    assert_eq!(s.timestamp, TimestampStatus::None);
    assert_eq!(serde_json::to_value(s.revocation).unwrap(), "notChecked");
    assert!(s.problems.is_empty(), "{:?}", s.problems);

    assert!(openssl_verifies(&k, &out, 0), "OpenSSL must verify the CMS signature independently");
    let q = qpdf();
    assert!(q.check(&src(&out), &env.ctx).is_ok(), "QPDF structural check");
    assert_eq!(labels(&out, None), labels(&input, None), "content unchanged (PDFium)");
    assert_eq!(labels(&out, None).len(), 3);
    let count = pdf_engine::pdfium::with(|p| Ok(pdf_engine::pdfium::open(p, &out, None)?.signatures().len())).unwrap();
    assert_eq!(count, 1, "PDFium sees one signature");
}

#[test]
fn tampering_and_trust_are_reported_separately() {
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let input = sample(&env, "in.pdf");
    let out = env.path("signed.pdf");
    sig::sign_pdf(&input, &pfx(&k, "rsa"), &Secret::new("Test-pw1"), &opts(), &out, now()).unwrap();
    let signed = std::fs::read(&out).unwrap();

    // Untrusted: same file, no trust anchor → intact but identity unverified.
    let s = &verify::verify_bytes(&signed, None, &Trust::anchors(vec![]), now()).unwrap().signatures[0];
    assert_eq!((s.integrity, s.chain, s.overall), (Integrity::Intact, ChainStatus::Untrusted, Overall::IntactUnverifiedIdentity));

    // Tampered: change one byte of page content inside the signed range.
    let pos = signed.windows(13).position(|w| w == b"Contract page").unwrap();
    let mut t = signed.clone();
    t[pos] = b'K';
    let s = &verify::verify_bytes(&t, None, &ca_trust(&k), now()).unwrap().signatures[0];
    assert_eq!((s.integrity, s.overall), (Integrity::Modified, Overall::Invalid));
    let tp = env.write("tampered.pdf", &t);
    assert!(!openssl_verifies(&k, &tp, 0), "OpenSSL also rejects the tampered file");

    // Corrupted signature value (digest still matches) → bad signature.
    let doc = lopdf::Document::load_mem(&signed).unwrap();
    let contents = doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .find_map(|d| d.get(b"Contents").ok().and_then(|c| c.as_str().ok()).map(|c| c.to_vec()))
        .unwrap();
    let n = pdf_engine::ops::signature::der_util::first_element_len(&contents).unwrap();
    let hex: String = contents[n - 20..n - 19].iter().map(|b| format!("{b:02X}")).collect();
    let cpos = signed.windows(11).position(|w| w == b"/Contents <").unwrap() + 11;
    let mut c = signed.clone();
    let at = cpos + (n - 20) * 2;
    assert_eq!(&c[at..at + 2], hex.as_bytes());
    c[at] = if c[at] == b'0' { b'1' } else { b'0' };
    let s = &verify::verify_bytes(&c, None, &ca_trust(&k), now()).unwrap().signatures[0];
    assert_eq!((s.integrity, s.overall), (Integrity::BadSignature, Overall::Invalid));

    // Data appended after signing → signature still intact, but the change is reported.
    let mut a = signed.clone();
    a.extend_from_slice(b"\n% appended after signing\n");
    let s = &verify::verify_bytes(&a, None, &ca_trust(&k), now()).unwrap().signatures[0];
    assert_eq!(s.integrity, Integrity::Intact);
    assert!(s.changes_after_signing && !s.covers_whole_file);

    // Verified later than the certificate's expiry: valid at signing, flagged as expired now.
    let later = now() + 400 * 86_400;
    let s = &verify::verify_bytes(&signed, None, &ca_trust(&k), later).unwrap().signatures[0];
    assert_eq!((s.validity, s.signer_cert_expired_now, s.overall), (Validity::Valid, true, Overall::Valid));
}

#[test]
fn expired_signer_self_signed_and_key_usage() {
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let input = sample(&env, "in.pdf");
    let pw = Secret::new("Test-pw1");
    // The signing tool refuses an expired certificate…
    let late = now() + 400 * 86_400;
    let e = sig::sign_pdf(&input, &pfx(&k, "rsa"), &pw, &opts(), &env.path("x.pdf"), late).unwrap_err();
    assert!(e.to_string().contains("expired"), "{e}");
    // …and a signature claimed after expiry (made by other software) is reported as expired.
    let signer = sig::cng::PfxSigner::open(&pfx(&k, "rsa"), &pw).unwrap();
    let out = env.path("expired.pdf");
    sig::sign_with(&input, &signer.chain, signer.alg, |d| signer.sign_sha256(d), &opts(), &out, late).unwrap();
    let s = &verify::verify_file(&out, None, &ca_trust(&k), late).unwrap().signatures[0];
    assert_eq!(
        (s.integrity, s.chain, s.validity, s.overall),
        (Integrity::Intact, ChainStatus::Trusted, Validity::Expired, Overall::IntactUnverifiedIdentity)
    );

    // Self-signed certificate, PKCS#12 without a password.
    let out = env.path("self.pdf");
    sig::sign_pdf(&input, &pfx(&k, "self"), &Secret::new(""), &SignOptions::default(), &out, now()).unwrap();
    let s = &verify::verify_file(&out, None, &ca_trust(&k), now()).unwrap().signatures[0];
    assert_eq!((s.integrity, s.chain, s.chain_subjects.len()), (Integrity::Intact, ChainStatus::Untrusted, 1));
    assert_eq!(s.signer_name.as_deref(), Some("Self Signed Person"));

    // Certificate whose key usage does not allow signing → flagged.
    let out = env.path("enc.pdf");
    sig::sign_pdf(&input, &pfx(&k, "enc"), &pw, &SignOptions::default(), &out, now()).unwrap();
    let s = &verify::verify_file(&out, None, &ca_trust(&k), now()).unwrap().signatures[0];
    assert!(s.problems.contains(&"keyUsage".to_string()), "{:?}", s.problems);
}

#[test]
fn ec_legacy_pfx_second_signature_and_xref_streams() {
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let q = qpdf();
    let pw = Secret::new("Test-pw1");
    // Object streams + cross-reference stream input (as produced by most modern writers).
    let plain = sample(&env, "plain.pdf");
    let input = env.path("objstm.pdf");
    q.run_args(&["--object-streams=generate".into(), plain.display().to_string(), input.display().to_string()], &env.ctx).unwrap();
    assert!(std::fs::read(&input).unwrap().windows(7).any(|w| w == b"/ObjStm"), "fixture uses object streams");

    let first = env.path("ec.pdf");
    sig::sign_pdf(&input, &pfx(&k, "ec"), &pw, &opts(), &first, now()).unwrap();
    let s = &verify::verify_file(&first, None, &ca_trust(&k), now()).unwrap().signatures[0];
    assert_eq!((s.integrity, s.overall), (Integrity::Intact, Overall::Valid));
    assert_eq!(s.algorithm.as_deref(), Some("ECDSA P-256 / SHA-256"));
    assert!(openssl_verifies(&k, &first, 0));
    assert!(q.check(&src(&first), &env.ctx).is_ok());

    // Second signature with a legacy 3DES/SHA-1 PKCS#12: the first stays intact.
    let second = env.path("both.pdf");
    sig::sign_pdf(&first, &pfx(&k, "legacy"), &pw, &SignOptions::default(), &second, now()).unwrap();
    let rep = verify::verify_file(&second, None, &ca_trust(&k), now()).unwrap();
    assert_eq!(rep.signatures.len(), 2);
    let (a, b) = (&rep.signatures[0], &rep.signatures[1]);
    assert_eq!((a.integrity, a.changes_after_signing, a.field_name.as_str()), (Integrity::Intact, true, "Signature1"));
    assert_eq!((b.integrity, b.covers_whole_file, b.field_name.as_str()), (Integrity::Intact, true, "Signature2"));
    assert!(openssl_verifies(&k, &second, 0) && openssl_verifies(&k, &second, 1));
    assert!(q.check(&src(&second), &env.ctx).is_ok());
    assert_eq!(labels(&second, None).len(), 3);
}

#[test]
fn rejects_bad_inputs_clearly() {
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let input = sample(&env, "in.pdf");
    let out = env.path("o.pdf");
    let e = sig::sign_pdf(&input, &pfx(&k, "rsa"), &Secret::new("wrong"), &opts(), &out, now()).unwrap_err();
    assert_eq!(e.code(), "INVALID_PASSWORD");
    let e = sig::sign_pdf(&input, &pfx(&k, "nokey"), &Secret::new("Test-pw1"), &opts(), &out, now()).unwrap_err();
    assert!(e.to_string().contains("private key"), "{e}");
    let e = sig::sign_pdf(&input, b"not a pfx file", &Secret::new(""), &opts(), &out, now()).unwrap_err();
    assert_eq!(e.code(), "UNSUPPORTED_FORMAT");
    let bad = SignOptions { reason: "line\nbreak".into(), ..Default::default() };
    assert_eq!(sig::sign_pdf(&input, &pfx(&k, "rsa"), &Secret::new("Test-pw1"), &bad, &out, now()).unwrap_err().code(), "INVALID_INPUT");

    // Encrypted input is refused (unlock first).
    let q = qpdf();
    let enc = env.path("enc.pdf");
    q.encrypt(
        &src(&input),
        &pdf_engine::qpdf::EncryptOptions { user_password: Secret::new("u"), owner_password: Secret::new("o"), allow: vec![] },
        &enc,
        &env.ctx,
    )
    .unwrap();
    let e = sig::sign_pdf(&enc, &pfx(&k, "rsa"), &Secret::new("Test-pw1"), &opts(), &out, now()).unwrap_err();
    assert!(e.to_string().contains("Unlock PDF"), "{e}");
    assert!(!out.exists(), "nothing written on failure");

    // A PDF without signatures verifies to an empty list.
    assert!(verify::verify_file(&input, None, &Trust::system(), now()).unwrap().signatures.is_empty());
}
