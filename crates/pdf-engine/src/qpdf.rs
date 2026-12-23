//! QPDF CLI adapter.
//!
//! All invocations go through [`Qpdf::run_args`], which writes the complete argument
//! list to a private `@argfile` inside the job workspace. This keeps passwords off the
//! process command line (visible to other processes) and avoids command-line length
//! limits for large page assemblies. The argfile is deleted immediately after QPDF
//! exits. QPDF exit codes: 0 = success, 2 = error, 3 = success with warnings.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::context::JobContext;
use crate::error::{EngineError, Result};
use crate::process::{self, ProcessOutput, ProcessSpec};
use crate::range::to_qpdf_ranges;

/// A password held in memory only as long as needed; zeroed on drop and never printed.
#[derive(Clone, Default)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Secret(s.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

impl<'de> serde::Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() > 1024 {
            return Err(serde::de::Error::custom("password is too long"));
        }
        Ok(Secret(s))
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: overwriting with zero bytes keeps the String valid UTF-8.
        unsafe { self.0.as_mut_vec().fill(0) };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EncryptionState {
    NotEncrypted,
    /// Encrypted with an owner password only (opens without a password).
    EncryptedNoUserPassword,
    RequiresPassword,
}

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub password: Option<Secret>,
}

impl Source {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Source { path: path.into(), password: None }
    }
    pub fn with_password(mut self, p: Option<Secret>) -> Self {
        self.password = p;
        self
    }
}

/// One page of an assembled output document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRef {
    /// Index into the `sources` slice.
    pub source: usize,
    /// 1-based page number in that source.
    pub page: u32,
    /// Additional clockwise rotation: 0, 90, 180 or 270.
    pub rotate: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Print,
    Modify,
    Extract,
    Annotate,
    FillForms,
    Assemble,
}

#[derive(Debug, Clone)]
pub struct EncryptOptions {
    pub user_password: Secret,
    pub owner_password: Secret,
    /// Permissions that remain allowed. Anything not listed is restricted.
    pub allow: Vec<Permission>,
}

#[derive(Debug, Clone)]
pub struct Qpdf {
    exe: PathBuf,
    timeout: Duration,
}

impl Qpdf {
    pub fn new(exe: impl Into<PathBuf>) -> Self {
        Qpdf { exe: exe.into(), timeout: Duration::from_secs(600) }
    }

    pub fn exe(&self) -> &Path {
        &self.exe
    }

    fn spec(&self, args: Vec<OsString>) -> ProcessSpec<'_> {
        ProcessSpec { engine: "qpdf", exe: &self.exe, args, cwd: None, timeout: self.timeout, env: vec![] }
    }

    /// Run qpdf with the given arguments, passed through a private argfile.
    /// Exit status 3 (warnings) is treated as success and the warnings are returned.
    pub fn run_args(&self, args: &[String], ctx: &JobContext) -> Result<(ProcessOutput, Vec<String>)> {
        let argfile = ctx.temp_path("qpdf-args", "txt");
        {
            let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&argfile)?;
            for a in args {
                if a.contains('\n') || a.contains('\r') {
                    let _ = fs::remove_file(&argfile);
                    return Err(EngineError::InvalidInput("argument contains a line break".into()));
                }
                f.write_all(a.as_bytes())?;
                f.write_all(b"\n")?;
            }
            f.flush()?;
        }
        let mut at = OsString::from("@");
        at.push(argfile.as_os_str());
        let res = process::run(self.spec(vec![at]), ctx);
        // Best effort overwrite before deletion (no forensic guarantee).
        if let Ok(len) = fs::metadata(&argfile).map(|m| m.len()) {
            let _ = fs::write(&argfile, vec![0u8; len as usize]);
        }
        let _ = fs::remove_file(&argfile);
        let out = res?;
        match out.code {
            Some(0) => Ok((out, vec![])),
            Some(3) => {
                let warnings = out.stderr_str().lines().filter(|l| !l.trim().is_empty()).map(process::redact).take(50).collect();
                Ok((out, warnings))
            }
            _ => Err(map_qpdf_error(&out)),
        }
    }

    pub fn version(&self, ctx: &JobContext) -> Result<String> {
        let out = process::run(self.spec(vec!["--version".into()]), ctx)?;
        let s = out.stdout_str();
        s.lines()
            .next()
            .and_then(|l| l.strip_prefix("qpdf version "))
            .map(|v| v.trim().to_string())
            .ok_or_else(|| EngineError::failed("qpdf", "unexpected --version output"))
    }

    pub fn encryption_state(&self, path: &Path, ctx: &JobContext) -> Result<EncryptionState> {
        let out = process::run(self.spec(vec!["--requires-password".into(), path.as_os_str().to_owned()]), ctx)?;
        match out.code {
            Some(0) => Ok(EncryptionState::RequiresPassword),
            Some(2) => {
                // 2 is used both for "not encrypted" and hard errors; distinguish via stderr.
                if out.stderr.is_empty() {
                    Ok(EncryptionState::NotEncrypted)
                } else {
                    Err(map_qpdf_error(&out))
                }
            }
            Some(3) => Ok(EncryptionState::EncryptedNoUserPassword),
            _ => Err(map_qpdf_error(&out)),
        }
    }

    pub fn page_count(&self, src: &Source, ctx: &JobContext) -> Result<u32> {
        let mut args = vec!["--show-npages".to_string()];
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        let (out, _) = self.run_args(&args, ctx)?;
        out.stdout_str().trim().parse::<u32>().map_err(|_| EngineError::failed("qpdf", "could not read page count"))
    }

    /// Structural check. Returns warnings; errors if the file is damaged beyond reading.
    pub fn check(&self, src: &Source, ctx: &JobContext) -> Result<Vec<String>> {
        let mut args = vec!["--check".to_string()];
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        let (out, mut warnings) = self.run_args(&args, ctx)?;
        let text = out.stdout_str();
        if text.contains("ERROR") {
            warnings.extend(text.lines().filter(|l| l.contains("ERROR")).map(process::redact));
        }
        Ok(warnings)
    }

    /// Build an output document from pages of one or more sources, with per-page rotation.
    /// `primary`: source whose document-level structures (metadata, outlines, forms) are
    /// kept; `None` starts from an empty document (used for merges).
    pub fn assemble(
        &self,
        sources: &[Source],
        pages: &[PageRef],
        primary: Option<usize>,
        out: &Path,
        ctx: &JobContext,
    ) -> Result<Vec<String>> {
        if pages.is_empty() {
            return Err(EngineError::InvalidInput("the result would contain no pages".into()));
        }
        for p in pages {
            if p.source >= sources.len() || p.page == 0 {
                return Err(EngineError::Internal("page reference out of range".into()));
            }
            if p.rotate % 90 != 0 || p.rotate >= 360 {
                return Err(EngineError::InvalidInput("rotation must be 0, 90, 180 or 270".into()));
            }
        }
        let mut args: Vec<String> = Vec::new();
        match primary {
            Some(i) => {
                let s = sources.get(i).ok_or_else(|| EngineError::Internal("bad primary".into()))?;
                push_password(&mut args, s.password.as_ref());
                args.push(path_arg(&s.path)?);
            }
            None => args.push("--empty".into()),
        }
        args.push("--pages".into());
        let mut i = 0;
        while i < pages.len() {
            let src_idx = pages[i].source;
            let mut nums = vec![pages[i].page];
            let mut j = i + 1;
            while j < pages.len() && pages[j].source == src_idx {
                nums.push(pages[j].page);
                j += 1;
            }
            let s = &sources[src_idx];
            args.push(path_arg(&s.path)?);
            push_password(&mut args, s.password.as_ref());
            args.push(to_qpdf_ranges(&nums));
            i = j;
        }
        args.push("--".into());
        for angle in [90u16, 180, 270] {
            let idx: Vec<u32> = pages.iter().enumerate().filter(|(_, p)| p.rotate == angle).map(|(n, _)| n as u32 + 1).collect();
            if !idx.is_empty() {
                args.push(format!("--rotate=+{angle}:{}", to_qpdf_ranges(&idx)));
            }
        }
        args.push(path_arg(out)?);
        let (_, warnings) = self.run_args(&args, ctx)?;
        Ok(warnings)
    }

    /// Apply additional rotation to selected pages in-place on a copy (keeps everything else).
    pub fn rotate(&self, src: &Source, pages: &[u32], degrees: u16, out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        if !matches!(degrees, 90 | 180 | 270) {
            return Err(EngineError::InvalidInput("rotation must be 90, 180 or 270".into()));
        }
        let mut sorted = pages.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut args = Vec::new();
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        args.push(format!("--rotate=+{degrees}:{}", to_qpdf_ranges(&sorted)));
        args.push(path_arg(out)?);
        Ok(self.run_args(&args, ctx)?.1)
    }

    /// Lossless structural optimization: object streams, recompressed flate streams,
    /// removal of unreferenced resources. Content is not altered.
    pub fn optimize_lossless(&self, src: &Source, out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        let mut args = Vec::new();
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        args.extend(
            [
                "--object-streams=generate",
                "--compress-streams=y",
                "--recompress-flate",
                "--compression-level=9",
                "--decode-level=generalized",
                "--remove-unreferenced-resources=yes",
            ]
            .map(String::from),
        );
        args.push(path_arg(out)?);
        Ok(self.run_args(&args, ctx)?.1)
    }

    /// Normalization for PDF/A: decrypted, LZW and other legacy filters decoded and
    /// re-compressed with Flate, PDF version capped at 1.7, binary header comment and
    /// trailer /ID written by QPDF. Content is not altered.
    pub fn normalize_for_pdfa(&self, src: &Source, out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        let mut args = Vec::new();
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        args.extend(
            ["--decrypt", "--decode-level=generalized", "--compress-streams=y", "--object-streams=disable", "--force-version=1.7"]
                .map(String::from),
        );
        args.push(path_arg(out)?);
        Ok(self.run_args(&args, ctx)?.1)
    }

    /// Final PDF/A rewrite: fresh cross-reference table, binary header, /ID and an EOL
    /// before every `endstream` (ISO 19005-2 6.1.7.1).
    pub fn rewrite(&self, input: &Path, out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        let args = vec![path_arg(input)?, "--object-streams=disable".to_string(), "--newline-before-endstream".to_string(), path_arg(out)?];
        Ok(self.run_args(&args, ctx)?.1)
    }

    /// Rewrite the file; QPDF reconstructs broken cross-reference tables while reading.
    pub fn repair(&self, src: &Source, out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        let mut args = Vec::new();
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        args.push(path_arg(out)?);
        Ok(self.run_args(&args, ctx)?.1)
    }

    pub fn encrypt(&self, src: &Source, opts: &EncryptOptions, out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        if opts.owner_password.is_empty() {
            return Err(EngineError::InvalidInput("an owner password is required".into()));
        }
        let allowed = |p: Permission| opts.allow.contains(&p);
        let yn = |b: bool| if b { "y" } else { "n" };
        let mut args = Vec::new();
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        args.push("--encrypt".into());
        args.push(format!("--user-password={}", opts.user_password.expose()));
        args.push(format!("--owner-password={}", opts.owner_password.expose()));
        args.push("--bits=256".into());
        args.push(format!("--print={}", if allowed(Permission::Print) { "full" } else { "none" }));
        args.push(format!("--modify={}", if allowed(Permission::Modify) { "all" } else { "none" }));
        args.push(format!("--extract={}", yn(allowed(Permission::Extract))));
        args.push(format!("--annotate={}", yn(allowed(Permission::Annotate))));
        args.push(format!("--form={}", yn(allowed(Permission::FillForms))));
        args.push(format!("--assemble={}", yn(allowed(Permission::Assemble))));
        args.push("--".into());
        args.push(path_arg(out)?);
        Ok(self.run_args(&args, ctx)?.1)
    }

    pub fn decrypt(&self, src: &Source, out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        let mut args = Vec::new();
        push_password(&mut args, src.password.as_ref());
        args.push("--decrypt".into());
        args.push(path_arg(&src.path)?);
        args.push(path_arg(out)?);
        Ok(self.run_args(&args, ctx)?.1)
    }

    /// Overlay page N of `layer` onto page `page` of `src` (used for OCR text layers).
    pub fn overlay(&self, src: &Source, layer: &Path, mapping: &[(u32, u32)], out: &Path, ctx: &JobContext) -> Result<Vec<String>> {
        let mut args = Vec::new();
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        args.push("--overlay".into());
        args.push(path_arg(layer)?);
        let to: Vec<u32> = mapping.iter().map(|m| m.0).collect();
        let from: Vec<u32> = mapping.iter().map(|m| m.1).collect();
        args.push(format!("--to={}", to.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",")));
        args.push(format!("--from={}", from.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",")));
        args.push("--".into());
        args.push(path_arg(out)?);
        Ok(self.run_args(&args, ctx)?.1)
    }

    /// Show encryption details (used by verification of protect/permissions).
    pub fn show_encryption(&self, src: &Source, ctx: &JobContext) -> Result<String> {
        let mut args = vec!["--show-encryption".to_string()];
        push_password(&mut args, src.password.as_ref());
        args.push(path_arg(&src.path)?);
        Ok(self.run_args(&args, ctx)?.0.stdout_str())
    }
}

fn push_password(args: &mut Vec<String>, pw: Option<&Secret>) {
    if let Some(p) = pw {
        args.push(format!("--password={}", p.expose()));
    }
}

/// Paths must be absolute so that no argument can be confused with an option
/// (a relative name such as `-x.pdf` would otherwise look like a flag).
fn path_arg(p: &Path) -> Result<String> {
    if !p.is_absolute() {
        return Err(EngineError::Internal("qpdf paths must be absolute".into()));
    }
    let s = p.to_str().ok_or_else(|| EngineError::InvalidInput("path is not valid Unicode".into()))?;
    if s.contains('\n') || s.contains('\r') {
        return Err(EngineError::InvalidInput("path contains a line break".into()));
    }
    Ok(s.to_string())
}

fn map_qpdf_error(out: &ProcessOutput) -> EngineError {
    let err = out.stderr_str();
    let lower = err.to_ascii_lowercase();
    if lower.contains("invalid password") {
        EngineError::InvalidPassword
    } else if lower.contains("not a pdf file") || lower.contains("can't find pdf header") || lower.contains("unable to find trailer") {
        EngineError::UnsupportedFormat("the file is not a readable PDF".into())
    } else if lower.contains("no such file") {
        EngineError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "file not found"))
    } else {
        EngineError::failed("qpdf", process::redact(err.trim()))
    }
}
