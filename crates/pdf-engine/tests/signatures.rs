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
use pdf_engine::ops::signature::verify::{self, ChainStatus, Integrity, Overall, RevocationStatus, TimestampStatus, Trust, Validity};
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
    SignOptions {
        reason: "Approved — موافق".into(),
        location: "Riyadh".into(),
        contact_info: "signer@example.test".into(),
        ..Default::default()
    }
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

/// Tiny local HTTP server; `answer` gets the path and the request body.
fn serve(answer: impl Fn(&str, &[u8]) -> Vec<u8> + Send + 'static) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            let (mut req, mut buf) = (Vec::new(), [0u8; 4096]);
            let (head, body) = loop {
                let n = s.read(&mut buf).unwrap_or(0);
                req.extend_from_slice(&buf[..n]);
                if let Some(p) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&req[..p]).into_owned();
                    let len = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if req.len() >= p + 4 + len {
                        break (head, req[p + 4..].to_vec());
                    }
                }
                if n == 0 {
                    break (String::new(), Vec::new());
                }
            };
            let path = head.split(' ').nth(1).unwrap_or("").to_string();
            let out = answer(&path, &body);
            let kind = if body.is_empty() { "application/pkix-crl" } else { "application/timestamp-reply" };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len());
            let _ = s.write_all(&out);
        }
    });
    port
}

impl Pki {
    /// Certificate `name` issued by the test CA with the given extensions.
    fn issue(&self, name: &str, subject: &str, ext: &str) {
        let f = |e: &str| format!("{name}.{e}");
        std::fs::write(self.p(&f("ext")), ext).unwrap();
        self.run(&["req", "-newkey", "rsa:2048", "-nodes", "-keyout", &f("key"), "-out", &f("csr"), "-subj", subject]);
        self.run(&[
            "x509",
            "-req",
            "-in",
            &f("csr"),
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca.key",
            "-CAcreateserial",
            "-out",
            &f("pem"),
            "-days",
            "365",
            "-extfile",
            &f("ext"),
        ]);
    }
    fn pkcs12(&self, name: &str) {
        let f = |e: &str| format!("{name}.{e}");
        self.run(&[
            "pkcs12",
            "-export",
            "-inkey",
            &f("key"),
            "-in",
            &f("pem"),
            "-certfile",
            "ca.pem",
            "-out",
            &f("pfx"),
            "-passout",
            "pass:Test-pw1",
        ]);
    }
    /// Local RFC 3161 authority run by OpenSSL. Returns its address.
    fn timestamp_service(&self) -> String {
        self.issue(
            "tsa",
            "/CN=Test Timestamp Authority",
            "basicConstraints=CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,timeStamping\n",
        );
        std::fs::write(
            self.p("tsa.cnf"),
            "[tsa]\ndefault_tsa=t\n[t]\nserial=tsa.serial\ncrypto_device=builtin\nsigner_digest=sha256\ndefault_policy=1.2.3.4.1\ndigests=sha256\nordering=yes\ntsa_name=no\ness_cert_id_chain=no\n",
        )
        .unwrap();
        std::fs::write(self.p("tsa.serial"), "01\n").unwrap();
        let k = Pki { ossl: self.ossl.clone(), dir: self.dir.clone() };
        let port = serve(move |_, body| {
            std::fs::write(k.p("q.tsq"), body).unwrap();
            k.run(&[
                "ts",
                "-reply",
                "-config",
                "tsa.cnf",
                "-section",
                "t",
                "-queryfile",
                "q.tsq",
                "-inkey",
                "tsa.key",
                "-signer",
                "tsa.pem",
                "-chain",
                "ca.pem",
                "-out",
                "r.tsr",
            ]);
            std::fs::read(k.p("r.tsr")).unwrap()
        });
        format!("http://127.0.0.1:{port}/tsa")
    }
}

#[test]
fn trusted_timestamp_proves_the_signing_time() {
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let url = k.timestamp_service();
    let pw = Secret::new("Test-pw1");
    let input = sample(&env, "in.pdf");
    let out = env.path("ts.pdf");
    let o = SignOptions { timestamp_url: Some(url), ..opts() };
    let r = sig::sign_pdf(&input, &pfx(&k, "rsa"), &pw, &o, &out, now()).unwrap();
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(openssl_verifies(&k, &out, 0));
    let s = &verify::verify_file(&out, None, &ca_trust(&k), now()).unwrap().signatures[0];
    assert_eq!((s.integrity, s.overall, s.timestamp), (Integrity::Intact, Overall::Valid, TimestampStatus::Trusted));
    assert_eq!(s.timestamp_authority.as_deref(), Some("Test Timestamp Authority"));
    let t = sig::parse_pdf_date(&s.timestamp_time.clone().unwrap().replace(['-', ':', 'T', 'Z'], "")).unwrap();
    assert!((t - now()).abs() < 120);
    // Unknown authority: the token is intact but proves nothing.
    let s = &verify::verify_file(&out, None, &Trust::anchors(vec![]), now()).unwrap().signatures[0];
    assert_eq!(s.timestamp, TimestampStatus::Untrusted);

    // The proven time decides, not the claimed one: claimed after expiry, stamped today.
    let signer = sig::cng::PfxSigner::open(&pfx(&k, "rsa"), &pw).unwrap();
    let late = now() + 400 * 86_400;
    let claimed = env.path("claimed.pdf");
    sig::sign_with(&input, &signer.chain, signer.alg, |d| signer.sign_sha256(d), &o, &claimed, late).unwrap();
    let s = &verify::verify_file(&claimed, None, &ca_trust(&k), late).unwrap().signatures[0];
    assert_eq!((s.validity, s.timestamp), (Validity::Valid, TimestampStatus::Trusted));

    // A token of another signature is not accepted.
    let token = sig::online::request_timestamp(o.timestamp_url.as_deref().unwrap(), b"one signature").unwrap();
    assert!(sig::online::verify_timestamp(&token, b"one signature").is_some());
    assert!(sig::online::verify_timestamp(&token, b"another signature").is_none());

    // Service unavailable → nothing is written instead of a silently unstamped file.
    let dead = SignOptions { timestamp_url: Some("http://127.0.0.1:9/none".into()), ..opts() };
    let nothing = env.path("nothing.pdf");
    let e = sig::sign_pdf(&input, &pfx(&k, "rsa"), &pw, &dead, &nothing, now()).unwrap_err();
    assert!(e.to_string().contains("timestamp"), "{e}");
    assert!(!nothing.exists());
    let bad = SignOptions { timestamp_url: Some("file:///c:/x".into()), ..opts() };
    assert_eq!(sig::sign_pdf(&input, &pfx(&k, "rsa"), &pw, &bad, &nothing, now()).unwrap_err().code(), "INVALID_INPUT");
}

#[test]
fn revocation_is_asked_only_on_request() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let hits = Arc::new(AtomicUsize::new(0));
    let (seen, dir) = (hits.clone(), k.dir.clone());
    let port = serve(move |_, _| {
        seen.fetch_add(1, Ordering::SeqCst);
        std::fs::read(dir.join("crl.der")).unwrap()
    });
    for name in ["good", "gone"] {
        let ext = format!("basicConstraints=CA:FALSE\nkeyUsage=critical,digitalSignature,nonRepudiation\ncrlDistributionPoints=URI:http://127.0.0.1:{port}/{name}.crl\n");
        k.issue(name, &format!("/CN=Signer {name}"), &ext);
        k.pkcs12(name);
    }
    std::fs::write(k.p("index.txt"), "").unwrap();
    std::fs::write(k.p("crlnumber"), "01\n").unwrap();
    std::fs::write(k.p("db.cnf"), "[ca]\ndefault_ca=d\n[d]\ndatabase=index.txt\ncrlnumber=crlnumber\ndefault_md=sha256\ndefault_crl_days=7\ncrl_extensions=e\n[e]\nauthorityKeyIdentifier=keyid\n").unwrap();
    k.run(&["ca", "-config", "db.cnf", "-revoke", "gone.pem", "-keyfile", "ca.key", "-cert", "ca.pem"]);
    k.run(&["ca", "-config", "db.cnf", "-gencrl", "-keyfile", "ca.key", "-cert", "ca.pem", "-out", "crl.pem"]);
    k.run(&["crl", "-in", "crl.pem", "-outform", "DER", "-out", "crl.der"]);

    let input = sample(&env, "in.pdf");
    let check = |name: &str, trust: &Trust| {
        let out = env.path(&format!("{name}.pdf"));
        sig::sign_pdf(&input, &pfx(&k, name), &Secret::new("Test-pw1"), &SignOptions::default(), &out, now()).unwrap();
        verify::verify_file(&out, None, trust, now()).unwrap().signatures.remove(0)
    };
    assert_eq!(check("gone", &ca_trust(&k)).revocation, RevocationStatus::NotChecked);
    // Addresses from certificates nobody trusts are never contacted.
    assert_eq!(check("gone", &Trust::anchors(vec![]).with_revocation()).revocation, RevocationStatus::NotChecked);
    assert_eq!(hits.load(Ordering::SeqCst), 0, "no network use without a request");

    let good = check("good", &ca_trust(&k).with_revocation());
    assert_eq!((good.revocation, good.overall), (RevocationStatus::Good, Overall::Valid));
    let gone = check("gone", &ca_trust(&k).with_revocation());
    assert_eq!((gone.revocation, gone.overall), (RevocationStatus::Revoked, Overall::IntactUnverifiedIdentity));
    assert!(gone.problems.contains(&"revoked".to_string()));
    assert!(hits.load(Ordering::SeqCst) > 0);
    // A certificate without any revocation address: honestly unknown.
    assert_eq!(check("rsa", &ca_trust(&k).with_revocation()).revocation, RevocationStatus::Unavailable);
}

#[test]
fn visible_stamp_appears_where_it_was_placed() {
    let env = Env::new();
    let Some(k) = Pki::new(&env) else {
        eprintln!("SKIPPED (openssl missing)");
        return;
    };
    let q = qpdf();
    let plain = sample(&env, "plain.pdf");
    for (angle, streams) in [(0u16, false), (90, true), (270, false)] {
        let mut input = plain.clone();
        if angle > 0 {
            input = env.path(&format!("rot{angle}.pdf"));
            q.rotate(&src(&plain), &[2], angle, &input, &env.ctx).unwrap();
        }
        if streams {
            let o = env.path("os.pdf");
            q.run_args(&["--object-streams=generate".into(), input.display().to_string(), o.display().to_string()], &env.ctx).unwrap();
            input = o;
        }
        let out = env.path(&format!("stamped{angle}.pdf"));
        let stamp = sig::Stamp { page: 2, rect: [100.0, 300.0, 200.0, 70.0], title: "موقّع رقميًا بواسطة".into() };
        sig::sign_pdf(&input, &pfx(&k, "rsa"), &Secret::new("Test-pw1"), &SignOptions { stamp: Some(stamp), ..opts() }, &out, now())
            .unwrap();
        let s = &verify::verify_file(&out, None, &ca_trust(&k), now()).unwrap().signatures[0];
        assert_eq!((s.overall, s.covers_whole_file), (Overall::Valid, true));
        assert!(openssl_verifies(&k, &out, 0));
        assert!(q.check(&src(&out), &env.ctx).is_ok());
        let render = |p: &Path, page: i32| {
            pdf_engine::pdfium::with(|lib| {
                let d = pdf_engine::pdfium::open(lib, p, None)?;
                pdf_engine::pdfium::render_page(&d, page, pdf_engine::pdfium::RenderOptions { dpi: 72.0, ..Default::default() })
            })
            .unwrap()
            .to_rgb8()
        };
        let (a, b) = (render(&input, 1), render(&out, 1));
        let mut bbox = [u32::MAX, u32::MAX, 0, 0];
        for (x, y, p) in b.enumerate_pixels() {
            if a.get_pixel(x, y) != p {
                bbox = [bbox[0].min(x), bbox[1].min(y), bbox[2].max(x), bbox[3].max(y)];
            }
        }
        let want = [100, 300, 299, 369];
        assert!(bbox.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2), "{angle}: stamp drawn at {bbox:?}");
        assert_eq!(render(&input, 0), render(&out, 0), "other pages unchanged");
        if let Ok(dir) = std::env::var("PDF_STUDIO_KEEP_STAMP") {
            b.save(Path::new(&dir).join(format!("stamp{angle}.png"))).unwrap();
        }
    }
    let stamp = sig::Stamp { page: 9, rect: [100.0, 300.0, 200.0, 70.0], title: String::new() };
    let e = sig::sign_pdf(
        &plain,
        &pfx(&k, "rsa"),
        &Secret::new("Test-pw1"),
        &SignOptions { stamp: Some(stamp), ..opts() },
        &env.path("x.pdf"),
        now(),
    );
    assert_eq!(e.unwrap_err().code(), "INVALID_PAGE_RANGE");
}

/// Real public service; run explicitly: PDF_STUDIO_NETWORK_TESTS=1.
#[test]
fn public_timestamp_service_is_trusted_by_windows() {
    if std::env::var_os("PDF_STUDIO_NETWORK_TESTS").is_none() {
        eprintln!("SKIPPED (set PDF_STUDIO_NETWORK_TESTS=1)");
        return;
    }
    let env = Env::new();
    let Some(k) = Pki::new(&env) else { return };
    let input = sample(&env, "in.pdf");
    for url in ["http://timestamp.digicert.com", "http://timestamp.sectigo.com"] {
        let out = env.path("live.pdf");
        let o = SignOptions { timestamp_url: Some(url.into()), ..Default::default() };
        sig::sign_pdf(&input, &pfx(&k, "rsa"), &Secret::new("Test-pw1"), &o, &out, now()).unwrap();
        let s = &verify::verify_file(&out, None, &Trust::system(), now()).unwrap().signatures[0];
        assert_eq!(s.timestamp, TimestampStatus::Trusted, "{url}: {:?}", s.timestamp_authority);
        println!("{url}: {:?} {:?}", s.timestamp_authority, s.timestamp_time);
    }
}
