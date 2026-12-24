//! Office -> PDF with LibreOffice headless (optional engine).
//!
//! Hardening: the document is copied into the job workspace under a neutral name (no lock
//! files next to the user's original), every job gets a fresh LibreOffice user profile with
//! macro security "very high", macro execution disabled and link updates set to "never".
//! The whole process tree runs in a Job Object and is killed on timeout/cancel.
//! Limitation (documented): LibreOffice may still resolve remote resources embedded in a
//! document; network isolation of LibreOffice is not enforced by this application.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::ops::OpOutput;
use crate::process::{self, ProcessSpec};

pub const OFFICE_EXTENSIONS: &[&str] = &["doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "ppt", "pptx", "odp"];

const PROFILE_XCU: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="DisableMacrosExecution" oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="BlockUntrustedRefererLinks" oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/Content/Update"><prop oor:name="Link" oor:op="fuse"><value>2</value></prop></item>
<item oor:path="/org.openoffice.Office.Calc/Content/Update"><prop oor:name="Link" oor:op="fuse"><value>2</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetProxyType" oor:op="fuse"><value>1</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPProxyName" oor:op="fuse"><value>127.0.0.1</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPProxyPort" oor:op="fuse"><value>9</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPSProxyName" oor:op="fuse"><value>127.0.0.1</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPSProxyPort" oor:op="fuse"><value>9</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetNoProxy" oor:op="fuse"><value></value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Misc"><prop oor:name="FirstRun" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Misc"><prop oor:name="UseOpenCL" oor:op="fuse"><value>false</value></prop></item>
</oor:items>
"#;

fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file:///");
    for b in s.trim_start_matches('/').bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn office_to_pdf(soffice: &Path, input: &Path, out: &Path, ctx: &JobContext) -> Result<OpOutput> {
    let ext = input.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    if !OFFICE_EXTENSIONS.contains(&ext.as_str()) {
        return Err(EngineError::UnsupportedFormat("supported: DOC, DOCX, ODT, RTF, XLS, XLSX, ODS, PPT, PPTX, ODP".into()));
    }
    let work = ctx.work_dir();
    let profile = work.join("lo-profile");
    std::fs::create_dir_all(profile.join("user"))?;
    std::fs::write(profile.join("user").join("registrymodifications.xcu"), PROFILE_XCU)?;
    let doc = work.join(format!("document.{ext}"));
    std::fs::copy(input, &doc)?;
    let outdir = work.join("lo-out");
    std::fs::create_dir_all(&outdir)?;
    let args: Vec<OsString> = vec![
        format!("-env:UserInstallation={}", file_url(&profile)).into(),
        "--headless".into(),
        "--invisible".into(),
        "--nologo".into(),
        "--nodefault".into(),
        "--norestore".into(),
        "--nolockcheck".into(),
        "--convert-to".into(),
        "pdf".into(),
        "--outdir".into(),
        outdir.as_os_str().to_owned(),
        doc.as_os_str().to_owned(),
    ];
    let res = process::run(
        ProcessSpec { engine: "libreoffice", exe: soffice, args, cwd: Some(work), timeout: Duration::from_secs(240), env: vec![] },
        ctx,
    )?;
    let produced = outdir.join("document.pdf");
    if !produced.is_file() {
        return Err(EngineError::failed("libreoffice", format!("no PDF was produced ({})", process::redact(&res.stderr_str()))));
    }
    std::fs::rename(&produced, out).or_else(|_| std::fs::copy(&produced, out).map(|_| ()))?;
    Ok(OpOutput::single(out, vec!["Layout can differ from Microsoft Office when fonts used by the document are not installed".into()], 0))
}
