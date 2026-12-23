//! Engine installer against the real download servers. These tests need the internet
//! and run only with `PDF_STUDIO_NETWORK_TESTS=1`; otherwise they print
//! `SKIPPED (network tests disabled)` and must be listed as NOT RUN.
//!
//! * Java + veraPDF are installed for real into a temporary `Programs` folder, veraPDF
//!   validates a file with the downloaded Java, and removal deletes both folders.
//! * Tesseract and LibreOffice installers are downloaded and verified (size + SHA-256)
//!   but not executed here; their installation is covered by the desktop check.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use lopdf::{dictionary, Document, Object, Stream};
use pdf_engine::engines::VeraPdf;
use pdf_engine::install::{self, InstallProgress};
use pdf_engine::ops::pdfa::verapdf;
use pdf_engine::JobContext;

fn enabled() -> bool {
    if std::env::var("PDF_STUDIO_NETWORK_TESTS").as_deref() == Ok("1") {
        true
    } else {
        eprintln!("SKIPPED (network tests disabled)");
        false
    }
}

fn tiny_pdf(path: &Path) {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let content = doc.add_object(Stream::new(dictionary! {}, b"0 0 m 10 10 l S".to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()], "Contents" => content,
    });
    doc.objects.insert(pages, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", cat);
    doc.save(path).unwrap();
}

#[test]
fn java_and_verapdf_install_validate_and_remove() {
    if !enabled() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let programs = d.path().join("Programs");
    let work = d.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let ctx = JobContext::new(&work);
    let max_done = AtomicU64::new(0);
    let phases = std::sync::Mutex::new(Vec::<&'static str>::new());
    let sink = |p: InstallProgress| {
        max_done.fetch_max(p.done, Ordering::Relaxed);
        let mut ph = phases.lock().unwrap();
        if ph.last() != Some(&p.phase) {
            ph.push(p.phase);
        }
    };

    // Java from the pinned Temurin zip.
    let java = install::install_java(&programs, &work, &ctx, &sink).unwrap();
    assert!(java.ends_with("bin/java.exe") || java.ends_with("bin\\java.exe"));
    assert!(programs.join("Temurin").join(install::JRE_DIR).join(install::MARKER).is_file());
    let out = std::process::Command::new(&java).arg("-version").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("21.0.13"), "java -version");
    assert!(phases.lock().unwrap().contains(&"download"));
    assert!(phases.lock().unwrap().contains(&"extract"));
    assert!(max_done.load(Ordering::Relaxed) > 0);
    // No leftover staging folders next to the JRE.
    let left: Vec<_> = std::fs::read_dir(programs.join("Temurin")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 1, "{left:?}");

    // veraPDF (uses a Java runtime found on this machine, or installs one).
    install::install("verapdf", &programs, &work, &ctx, &sink).unwrap();
    let home = programs.join("veraPDF");
    assert!(home.join(install::MARKER).is_file());
    let vp = VeraPdf { java: java.clone(), home: home.clone(), version: "1.30.4".into() };
    let pdf = d.path().join("tiny.pdf");
    tiny_pdf(&pdf);
    let v = verapdf::validate(&vp, &pdf, "2b", &ctx).unwrap();
    assert!(!v.compliant, "a plain PDF is not PDF/A");
    assert!(v.validator.contains("1.30"), "{}", v.validator);

    // Installing again refuses to overwrite.
    assert!(install::install("verapdf", &programs, &work, &ctx, &sink).is_err());

    // Remove deletes exactly what was installed.
    install::remove("verapdf", &programs, &ctx).unwrap();
    assert!(!home.exists());
    assert!(!programs.join("Temurin").join(install::JRE_DIR).exists());
}

#[test]
fn tesseract_language_and_libreoffice_downloads_verify() {
    if !enabled() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let ctx = JobContext::new(d.path());
    let mut list = vec![install::TESSERACT];
    list.extend(install::TESS_LANGS);
    if std::env::var("PDF_STUDIO_BIG_DOWNLOADS").as_deref() == Ok("1") {
        list.push(install::LIBREOFFICE);
    } else {
        eprintln!("LibreOffice download SKIPPED (set PDF_STUDIO_BIG_DOWNLOADS=1)");
    }
    for a in list {
        let p = install::download(&a, d.path(), &ctx, &|_| {}).unwrap_or_else(|e| panic!("{}: {e}", a.file));
        assert_eq!(std::fs::metadata(&p).unwrap().len(), a.size);
        std::fs::remove_file(p).unwrap();
    }
}

#[test]
fn cancelled_download_stops_and_leaves_nothing() {
    if !enabled() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ctx = JobContext::new(d.path()).with_cancel(cancel.clone());
    let c2 = cancel.clone();
    let r = install::download(&install::LIBREOFFICE, d.path(), &ctx, &move |p| {
        if p.done > 1_000_000 {
            c2.store(true, Ordering::SeqCst);
        }
    });
    assert!(matches!(r, Err(pdf_engine::EngineError::Cancelled)), "{r:?}");
    assert!(!d.path().join(install::LIBREOFFICE.file).exists());
}

/// Runs the real Tesseract (NSIS, may show a Windows permission prompt) and LibreOffice
/// (administrative MSI) installers into a temporary folder, checks that the programs run,
/// then removes them. Needs `PDF_STUDIO_RUN_INSTALLERS=1` in addition to network tests.
#[test]
fn tesseract_and_libreoffice_install_run_and_remove() {
    if !enabled() {
        return;
    }
    if std::env::var("PDF_STUDIO_RUN_INSTALLERS").as_deref() != Ok("1") {
        eprintln!("SKIPPED (set PDF_STUDIO_RUN_INSTALLERS=1)");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let programs = d.path().join("Programs");
    let work = d.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let ctx = JobContext::new(&work);

    let tdir = programs.join("Tesseract-OCR");
    match install::install("tesseract", &programs, &work, &ctx, &|_| {}) {
        // A Tesseract already registered in Windows would be uninstalled by the NSIS
        // installer in silent mode: the install must refuse before downloading anything.
        Err(pdf_engine::EngineError::InvalidInput(m)) if m.contains("already registered") => {
            eprintln!("Tesseract already registered on this machine: install refused (expected)");
            assert!(!tdir.exists());
            assert!(!work.join(install::TESSERACT.file).exists());
        }
        Err(e) => panic!("tesseract: {e}"),
        Ok(()) => {
            let out = std::process::Command::new(tdir.join("tesseract.exe")).arg("--list-langs").output().unwrap();
            let langs = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
            assert!(langs.contains("eng") && langs.contains("ara"), "{langs}");
            install::remove("tesseract", &programs, &ctx).unwrap();
            assert!(!tdir.exists());
        }
    }

    install::install("libreoffice", &programs, &work, &ctx, &|_| {}).unwrap();
    let ldir = programs.join("LibreOffice");
    let soffice = pdf_engine::engines::find_soffice_under(&ldir).expect("soffice.com");
    let out = std::process::Command::new(&soffice).arg("--version").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("LibreOffice 26.8.3"), "{:?}", out);
    install::remove("libreoffice", &programs, &ctx).unwrap();
    assert!(!ldir.exists());
}
