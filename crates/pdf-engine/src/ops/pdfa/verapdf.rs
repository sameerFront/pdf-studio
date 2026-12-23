//! veraPDF adapter: the independent PDF/A validator. Runs the installed CLI through the
//! Java runtime directly (no batch file / shell), with the file copied into the job
//! workspace under a neutral name.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;

use crate::engines::VeraPdf;
use crate::process::{self, ProcessSpec};
use crate::{EngineError, JobContext, Result};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleFailure {
    pub clause: String,
    pub test_number: i64,
    pub description: String,
    pub failed_checks: i64,
    /// One example error message from veraPDF (context paths are omitted).
    pub example: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Validation {
    pub compliant: bool,
    pub profile: String,
    pub validator: String,
    pub failed_rules: Vec<RuleFailure>,
}

pub fn validate(vp: &VeraPdf, file: &Path, flavour: &str, ctx: &JobContext) -> Result<Validation> {
    let work = ctx.work_dir().join("verapdf");
    std::fs::create_dir_all(&work)?;
    let candidate = work.join("candidate.pdf");
    std::fs::copy(file, &candidate)?;
    let home = vp.home.display().to_string();
    let args: Vec<OsString> = vec![
        "-classpath".into(),
        format!("{home}\\etc;{home}\\bin\\*").into(),
        "-Dfile.encoding=UTF8".into(),
        "-XX:+IgnoreUnrecognizedVMOptions".into(),
        format!("-Dapp.home={home}").into(),
        format!("-Dbasedir={home}").into(),
        "--add-exports=java.base/sun.security.pkcs=ALL-UNNAMED".into(),
        "org.verapdf.apps.GreenfieldCliWrapper".into(),
        "--flavour".into(),
        flavour.into(),
        "--format".into(),
        "json".into(),
        "--maxfailuresdisplayed".into(),
        "1".into(),
        candidate.clone().into_os_string(),
    ];
    let out = process::run(
        ProcessSpec { engine: "verapdf", exe: &vp.java, args, cwd: Some(&work), timeout: Duration::from_secs(300), env: vec![] },
        ctx,
    )?;
    let _ = std::fs::remove_file(&candidate);
    parse(&out.stdout, &vp.version).map_err(|e| {
        EngineError::failed(
            "verapdf",
            format!("{e}; exit {:?}; {}", out.code, process::redact(&out.stderr_str()).chars().take(300).collect::<String>()),
        )
    })
}

fn parse(stdout: &[u8], version: &str) -> std::result::Result<Validation, String> {
    let text = String::from_utf8_lossy(stdout);
    let start = text.find('{').ok_or("no JSON report")?;
    let v: serde_json::Value = serde_json::from_str(&text[start..]).map_err(|e| format!("unreadable report: {e}"))?;
    let job = v.pointer("/report/jobs/0").ok_or("no job in report")?;
    let vr = job.pointer("/validationResult/0").ok_or_else(|| {
        job.pointer("/taskResult/0/exceptionMessage")
            .and_then(|m| m.as_str())
            .map(|m| format!("validation failed to run: {m}"))
            .unwrap_or("no validation result".into())
    })?;
    let compliant = vr.get("compliant").and_then(|c| c.as_bool()).ok_or("no compliance flag")?;
    let profile = vr.get("profileName").and_then(|p| p.as_str()).unwrap_or("").to_string();
    let failed_rules = vr
        .pointer("/details/ruleSummaries")
        .and_then(|r| r.as_array())
        .map(|rules| {
            rules
                .iter()
                .filter(|r| r.get("ruleStatus").and_then(|s| s.as_str()) == Some("FAILED"))
                .map(|r| RuleFailure {
                    clause: r.get("clause").and_then(|c| c.as_str()).unwrap_or("").into(),
                    test_number: r.get("testNumber").and_then(|c| c.as_i64()).unwrap_or(0),
                    description: r.get("description").and_then(|c| c.as_str()).unwrap_or("").into(),
                    failed_checks: r.get("failedChecks").and_then(|c| c.as_i64()).unwrap_or(0),
                    example: r.pointer("/checks/0/errorMessage").and_then(|m| m.as_str()).map(String::from),
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Validation { compliant, profile, validator: format!("veraPDF {version}"), failed_rules })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_compliant_and_failed_reports() {
        let ok = br#"{"report":{"jobs":[{"validationResult":[{"compliant":true,"profileName":"PDF/A-2B validation profile","details":{"ruleSummaries":[]}}]}]}}"#;
        let v = parse(ok, "1.30.4").unwrap();
        assert!(v.compliant && v.failed_rules.is_empty() && v.validator == "veraPDF 1.30.4");
        let bad = br#"noise {"report":{"jobs":[{"validationResult":[{"compliant":false,"profileName":"p","details":{"ruleSummaries":[{"ruleStatus":"FAILED","clause":"6.2.11.4.1","testNumber":1,"failedChecks":2,"description":"fonts embedded","checks":[{"errorMessage":"The font program is not embedded"}]}]}}]}]}}"#;
        let v = parse(bad, "1.30.4").unwrap();
        assert!(!v.compliant);
        assert_eq!(v.failed_rules[0].clause, "6.2.11.4.1");
        assert_eq!(v.failed_rules[0].example.as_deref(), Some("The font program is not embedded"));
        assert!(parse(b"garbage", "x").is_err());
    }
}
