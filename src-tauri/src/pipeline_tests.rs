//! Native end-to-end pipeline tests: grants -> typed request -> job manager -> engine ->
//! independent verification -> no-clobber commit -> history. No webview involved; the
//! IPC layer itself is covered separately by the desktop smoke test.

use std::sync::Arc;
use std::time::Duration;

use crate::commands::execute;
use crate::jobs::{self, JobEvent, JobStatus};
use crate::state::{AppPaths, AppState};
use crate::storage;
use crate::tools::{self, JobRequest};

fn state(dir: &std::path::Path) -> Arc<AppState> {
    let resources = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    let paths = AppPaths { data: dir.join("data"), cache: dir.join("cache"), jobs: dir.join("data").join("jobs"), resources };
    Arc::new(AppState::new(paths).expect("state"))
}

fn run_request(st: &Arc<AppState>, req: serde_json::Value) -> JobEvent {
    let parsed: JobRequest = serde_json::from_value(req.clone()).expect("request");
    let (id, cancel) = st.jobs.create(parsed.tool_id(), None, jobs::sanitize(&req));
    let p = tools::prepare(st, parsed).expect("prepare");
    execute(st, &id, p, cancel);
    st.jobs.snapshot(&id).unwrap()
}

#[test]
fn merge_through_full_pipeline_with_no_clobber_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let st = state(dir.path());
    let mut s = st.settings();
    s.history_enabled = true;
    st.set_settings(s);
    let a = dir.path().join("A.pdf");
    let b = dir.path().join("B.pdf");
    std::fs::write(&a, pdf_engine::fixtures::labeled("A", 2)).unwrap();
    std::fs::write(&b, pdf_engine::fixtures::labeled("B", 1)).unwrap();
    let (ga, gb, out) = {
        let mut g = st.grants.lock().unwrap();
        (g.grant_read(&a).unwrap(), g.grant_read(&b).unwrap(), g.grant_output_file(&dir.path().join("merged.pdf")).unwrap())
    };
    let ev = run_request(&st, serde_json::json!({"tool": "merge-pdf", "inputs": [{"fileId": gb.id}, {"fileId": ga.id}], "output": out.id}));
    assert_eq!(ev.status, JobStatus::Completed, "{:?}", ev.error);
    assert_eq!(ev.progress, Some(1.0));
    let merged = dir.path().join("merged.pdf");
    let texts: Vec<String> = pdf_engine::pdfium::extract_texts(&merged, None).unwrap().into_iter().map(|t| t.trim().to_string()).collect();
    assert_eq!(texts, vec!["B1", "A1", "A2"]);
    // A second run to the same (unconfirmed) name is renamed, never overwritten.
    let first_bytes = std::fs::read(&merged).unwrap();
    let ev = run_request(&st, serde_json::json!({"tool": "merge-pdf", "inputs": [{"fileId": ga.id}, {"fileId": gb.id}], "output": out.id}));
    assert_eq!(ev.status, JobStatus::Completed);
    assert_eq!(ev.outputs[0].name, "merged (1).pdf");
    assert_eq!(std::fs::read(&merged).unwrap(), first_bytes, "existing output untouched");
    assert_eq!(std::fs::read_dir(&st.paths.jobs).unwrap().count(), 0, "staging cleaned up");
    let h = storage::list_history(&st.db.lock().unwrap(), 10).unwrap();
    assert_eq!(h.len(), 2);
    assert_eq!(h[0].tool_id, "merge-pdf");
}

#[test]
fn rejects_changed_input_alias_and_wrong_grant_kind() {
    let dir = tempfile::tempdir().unwrap();
    let st = state(dir.path());
    let a = dir.path().join("A.pdf");
    std::fs::write(&a, pdf_engine::fixtures::labeled("A", 2)).unwrap();
    let (ga, out_alias) = {
        let mut g = st.grants.lock().unwrap();
        (g.grant_read(&a).unwrap(), g.grant_output_file(&a).unwrap())
    };
    let req = |out: &str| serde_json::json!({"tool": "rotate-pdf", "input": {"fileId": ga.id}, "pages": "1", "degrees": 90, "output": out});
    let parsed: JobRequest = serde_json::from_value(req(&out_alias.id)).unwrap();
    assert_eq!(tools::prepare(&st, parsed).err().unwrap().code, "INVALID_INPUT", "output may not replace an input");
    let parsed: JobRequest = serde_json::from_value(req(&ga.id)).unwrap();
    assert_eq!(tools::prepare(&st, parsed).err().unwrap().code, "FILE_ACCESS_DENIED", "read grant is not an output grant");
    let out = st.grants.lock().unwrap().grant_output_file(&dir.path().join("o.pdf")).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&a, pdf_engine::fixtures::labeled("Z", 3)).unwrap();
    let parsed: JobRequest = serde_json::from_value(req(&out.id)).unwrap();
    assert_eq!(tools::prepare(&st, parsed).err().unwrap().code, "FILE_CHANGED");
}

#[test]
fn failed_job_reports_error_and_leaves_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let st = state(dir.path());
    let a = dir.path().join("A.pdf");
    std::fs::write(&a, pdf_engine::fixtures::labeled("A", 2)).unwrap();
    let (ga, out) = {
        let mut g = st.grants.lock().unwrap();
        (g.grant_read(&a).unwrap(), g.grant_output_file(&dir.path().join("bad.pdf")).unwrap())
    };
    let ev = run_request(&st, serde_json::json!({"tool": "remove-pages", "input": {"fileId": ga.id}, "pages": "1-2", "output": out.id}));
    assert_eq!(ev.status, JobStatus::Failed);
    assert_eq!(ev.error.as_ref().unwrap().code, "INVALID_INPUT");
    assert!(!dir.path().join("bad.pdf").exists());
    let leftovers =
        std::fs::read_dir(dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("pdfstudio")).count();
    assert_eq!(leftovers, 0);
}

#[test]
fn cancelled_before_run_is_reported_as_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let st = state(dir.path());
    let a = dir.path().join("A.pdf");
    std::fs::write(&a, pdf_engine::fixtures::labeled("A", 2)).unwrap();
    let (ga, out) = {
        let mut g = st.grants.lock().unwrap();
        (g.grant_read(&a).unwrap(), g.grant_output_file(&dir.path().join("c.pdf")).unwrap())
    };
    let req = serde_json::json!({"tool": "rotate-pdf", "input": {"fileId": ga.id}, "pages": "1", "degrees": 90, "output": out.id});
    let parsed: JobRequest = serde_json::from_value(req.clone()).unwrap();
    let (id, cancel) = st.jobs.create(parsed.tool_id(), None, jobs::sanitize(&req));
    let p = tools::prepare(&st, parsed).unwrap();
    st.jobs.cancel(&id).unwrap();
    execute(&st, &id, p, cancel);
    assert_eq!(st.jobs.snapshot(&id).unwrap().status, JobStatus::Cancelled);
    assert!(!dir.path().join("c.pdf").exists());
}

#[test]
fn split_to_folder_and_protect_verified_with_password() {
    let dir = tempfile::tempdir().unwrap();
    let st = state(dir.path());
    let a = dir.path().join("doc.pdf");
    std::fs::write(&a, pdf_engine::fixtures::labeled("P", 5)).unwrap();
    let outdir = dir.path().join("parts");
    std::fs::create_dir_all(&outdir).unwrap();
    let (ga, folder, prot) = {
        let mut g = st.grants.lock().unwrap();
        (g.grant_read(&a).unwrap(), g.grant_output_folder(&outdir).unwrap(), g.grant_output_file(&dir.path().join("p.pdf")).unwrap())
    };
    let ev = run_request(
        &st,
        serde_json::json!({"tool": "split-pdf", "input": {"fileId": ga.id}, "mode": {"mode": "interval", "size": 2}, "output": folder.id}),
    );
    assert_eq!(ev.status, JobStatus::Completed, "{:?}", ev.error);
    let names: Vec<String> = ev.outputs.iter().map(|o| o.name.clone()).collect();
    assert_eq!(names, vec!["doc-1.pdf", "doc-2.pdf", "doc-3.pdf"]);
    let ev = run_request(
        &st,
        serde_json::json!({"tool": "protect-pdf", "input": {"fileId": ga.id}, "userPassword": "secret-123", "allow": ["print"], "output": prot.id}),
    );
    assert_eq!(ev.status, JobStatus::Completed, "{:?}", ev.error);
    let snap = st.jobs.sanitized_request(&ev.job_id).unwrap().to_string();
    assert!(!snap.contains("secret-123"), "passwords never kept in retry snapshots");
}

#[test]
fn digital_signature_through_full_pipeline() {
    // Needs OpenSSL (Git for Windows) only to create the test certificate.
    let ossl = std::path::Path::new("C:/Program Files/Git/usr/bin/openssl.exe");
    if !ossl.is_file() {
        eprintln!("SKIPPED (openssl missing)");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let o = std::process::Command::new(ossl).args(args).current_dir(dir.path()).env("MSYS_NO_PATHCONV", "1").output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    run(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-keyout",
        "k.key",
        "-out",
        "c.pem",
        "-days",
        "30",
        "-subj",
        "/CN=Pipeline Signer",
    ]);
    run(&["pkcs12", "-export", "-inkey", "k.key", "-in", "c.pem", "-out", "c.pfx", "-passout", "pass:pfx-secret-9"]);
    let st = state(dir.path());
    let a = dir.path().join("doc.pdf");
    std::fs::write(&a, pdf_engine::fixtures::labeled("P", 2)).unwrap();
    let out = dir.path().join("signed.pdf");
    let (ga, gc, go) = {
        let mut g = st.grants.lock().unwrap();
        (g.grant_read(&a).unwrap(), g.grant_read(&dir.path().join("c.pfx")).unwrap(), g.grant_output_file(&out).unwrap())
    };
    let ev = run_request(
        &st,
        serde_json::json!({"tool": "digital-signature", "input": {"fileId": ga.id}, "certificate": gc.id,
            "certificatePassword": "pfx-secret-9", "options": {"reason": "Approved", "location": "", "contactInfo": ""}, "output": go.id}),
    );
    assert_eq!(ev.status, JobStatus::Completed, "{:?}", ev.error);
    assert!(ev.warnings.iter().any(|w| w.contains("timestamp")));
    let snap = st.jobs.sanitized_request(&ev.job_id).unwrap().to_string();
    assert!(!snap.contains("pfx-secret-9"), "certificate password never kept");
    let rep = pdf_engine::ops::signature::verify::verify_file(
        &out,
        None,
        &pdf_engine::ops::signature::verify::Trust::system(),
        crate::tools::unix_now(),
    )
    .unwrap();
    assert_eq!(rep.signatures.len(), 1);
    assert_eq!(serde_json::to_value(rep.signatures[0].integrity).unwrap(), "intact");
    assert_eq!(serde_json::to_value(rep.signatures[0].chain).unwrap(), "untrusted", "self-signed test cert is not trusted by Windows");

    // Wrong password: job fails with a password error and writes nothing.
    let out2 = dir.path().join("signed2.pdf");
    let go2 = st.grants.lock().unwrap().grant_output_file(&out2).unwrap();
    let ev = run_request(
        &st,
        serde_json::json!({"tool": "digital-signature", "input": {"fileId": ga.id}, "certificate": gc.id,
            "certificatePassword": "nope", "options": {}, "output": go2.id}),
    );
    assert_eq!(ev.status, JobStatus::Failed);
    assert_eq!(ev.error.as_ref().map(|e| e.code.as_str()), Some("INVALID_PASSWORD"));
    assert!(!out2.exists());
}

#[test]
fn contract_fixtures_deserialize() {
    // The same JSON files are type-checked against src/types/contracts.ts by vitest.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/contracts");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).expect("tests/contracts") {
        let p = e.unwrap().path();
        if p.extension().map(|x| x == "json").unwrap_or(false) {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            for (i, req) in v.as_array().expect("array").iter().enumerate() {
                serde_json::from_value::<JobRequest>(req.clone()).unwrap_or_else(|e| panic!("{} #{i}: {e}", p.display()));
                n += 1;
            }
        }
    }
    assert!(n >= 20, "expected contract samples, got {n}");
}
