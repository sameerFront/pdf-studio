//! Engine discovery and health checks.
//!
//! Engines are resolved only from absolute, trusted locations: the application's bundled
//! resources directory and well-known per-machine install directories. The process PATH
//! and the current directory are never searched.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::context::JobContext;
use crate::process::{self, ProcessSpec};
use crate::qpdf::Qpdf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineStatus {
    Available,
    Missing,
    Incompatible,
    Failed,
    DisabledByLicense,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub version: Option<String>,
    pub status: EngineStatus,
    pub bundled: bool,
    pub license: &'static str,
    pub detail: Option<String>,
    pub location: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct EngineSet {
    pub qpdf: Option<Qpdf>,
    pub pdfium_dll: Option<PathBuf>,
    pub tesseract: Option<PathBuf>,
    pub tessdata: Option<PathBuf>,
    pub soffice: Option<PathBuf>,
    pub edge: Option<PathBuf>,
    /// veraPDF (independent PDF/A validator) and the Java runtime that runs it.
    pub verapdf: Option<VeraPdf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VeraPdf {
    pub java: PathBuf,
    pub home: PathBuf,
    pub version: String,
}

/// `cli-<version>.jar` in `<home>/bin` identifies a veraPDF installation.
pub(crate) fn verapdf_version(home: &Path) -> Option<String> {
    std::fs::read_dir(home.join("bin")).ok()?.flatten().find_map(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.strip_prefix("cli-").and_then(|v| v.strip_suffix(".jar")).map(String::from)
    })
}

fn java_candidates(pf: &Option<PathBuf>, local: &Option<PathBuf>) -> Vec<PathBuf> {
    let mut c = Vec::new();
    if let Some(j) = env_dir("JAVA_HOME") {
        c.push(j.join("bin").join("java.exe"));
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(l) = local {
        roots.push(l.join("Programs").join("Temurin"));
    }
    if let Some(p) = pf {
        roots.push(p.join("Eclipse Adoptium"));
        roots.push(p.join("Java"));
        roots.push(p.join("Microsoft"));
    }
    for r in roots {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&r).into_iter().flatten().flatten().map(|e| e.path()).collect();
        dirs.sort();
        dirs.reverse(); // newest version name first
        c.extend(dirs.into_iter().map(|d| d.join("bin").join("java.exe")));
    }
    c
}

/// The first Java runtime found in the trusted locations (JAVA_HOME, per-user Temurin,
/// Program Files vendors).
pub fn find_java() -> Option<PathBuf> {
    first_file(&java_candidates(&env_dir("ProgramFiles"), &env_dir("LOCALAPPDATA")))
}

/// `%LOCALAPPDATA%\Programs`: where PDF Studio installs engines for the current user.
pub fn user_programs_dir() -> Option<PathBuf> {
    env_dir("LOCALAPPDATA").map(|l| l.join("Programs"))
}

/// `program\soffice.com` inside a LibreOffice folder (an administrative MSI install may
/// nest the program folder one or two levels deep).
pub fn find_soffice_under(root: &Path) -> Option<PathBuf> {
    let direct = root.join("program").join("soffice.com");
    if direct.is_file() {
        return Some(direct);
    }
    let children = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.path())
            .collect();
        v.sort();
        v
    };
    for c in children(root) {
        let p = c.join("program").join("soffice.com");
        if p.is_file() {
            return Some(p);
        }
        for g in children(&c) {
            let p = g.join("program").join("soffice.com");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn first_file(cands: &[PathBuf]) -> Option<PathBuf> {
    cands.iter().find(|p| p.is_absolute() && p.is_file()).cloned()
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
}

impl EngineSet {
    /// Discover engines. `resource_dir` is the app's bundled resource directory (contains
    /// `engines/qpdf` and `engines/pdfium`). `user_paths` are explicit overrides chosen by
    /// the user through a native dialog in Settings.
    pub fn discover(resource_dir: &Path, user_tesseract: Option<PathBuf>, user_soffice: Option<PathBuf>) -> Self {
        let engines = resource_dir.join("engines");
        let pf = env_dir("ProgramFiles");
        let pf86 = env_dir("ProgramFiles(x86)");
        let local = env_dir("LOCALAPPDATA");

        let qpdf = first_file(&[engines.join("qpdf").join("qpdf.exe")]).map(Qpdf::new);
        let pdfium_dll = first_file(&[engines.join("pdfium").join("pdfium.dll")]);

        let mut tess_c = vec![];
        if let Some(u) = user_tesseract {
            tess_c.push(u);
        }
        tess_c.push(engines.join("tesseract").join("tesseract.exe"));
        if let Some(p) = &pf {
            tess_c.push(p.join("Tesseract-OCR").join("tesseract.exe"));
        }
        if let Some(l) = &local {
            tess_c.push(l.join("Programs").join("Tesseract-OCR").join("tesseract.exe"));
        }
        let tesseract = first_file(&tess_c);
        let tessdata = tesseract.as_ref().and_then(|t| {
            let d = t.parent()?.join("tessdata");
            d.is_dir().then_some(d)
        });

        let mut so_c = vec![];
        if let Some(u) = user_soffice {
            so_c.push(u);
        }
        for base in [&pf, &pf86].into_iter().flatten() {
            so_c.push(base.join("LibreOffice").join("program").join("soffice.com"));
        }
        let soffice =
            first_file(&so_c).or_else(|| local.as_ref().and_then(|l| find_soffice_under(&l.join("Programs").join("LibreOffice"))));

        let mut edge_c = vec![];
        for base in [&pf86, &pf].into_iter().flatten() {
            edge_c.push(base.join("Microsoft").join("Edge").join("Application").join("msedge.exe"));
        }
        let edge = first_file(&edge_c);

        let mut vera_homes: Vec<PathBuf> = Vec::new();
        if let Some(l) = &local {
            vera_homes.push(l.join("Programs").join("veraPDF"));
        }
        if let Some(p) = &pf {
            vera_homes.push(p.join("veraPDF"));
        }
        if let Some(h) = env_dir("USERPROFILE") {
            vera_homes.push(h.join("veraPDF"));
        }
        let verapdf = vera_homes.into_iter().find_map(|home| {
            let version = verapdf_version(&home)?;
            let java = first_file(&java_candidates(&pf, &local))?;
            Some(VeraPdf { java, home, version })
        });

        EngineSet { qpdf, pdfium_dll, tesseract, tessdata, soffice, edge, verapdf }
    }

    pub fn tesseract_languages(&self) -> Vec<String> {
        let Some(d) = &self.tessdata else { return vec![] };
        let mut langs: Vec<String> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                n.strip_suffix(".traineddata").map(|s| s.to_string())
            })
            .collect();
        langs.sort();
        langs
    }

    /// Run version probes / smoke tests. Never executes anything not discovered above.
    pub fn health(&self, ctx: &JobContext) -> Vec<EngineInfo> {
        let mut v = Vec::new();
        v.push(match &self.qpdf {
            Some(q) => match q.version(ctx) {
                Ok(ver) => info("qpdf", "QPDF", Some(ver), EngineStatus::Available, true, "Apache-2.0", None, Some(q.exe())),
                Err(e) => info("qpdf", "QPDF", None, EngineStatus::Failed, true, "Apache-2.0", Some(e.to_string()), Some(q.exe())),
            },
            None => info("qpdf", "QPDF", None, EngineStatus::Missing, true, "Apache-2.0", Some("bundled QPDF not found".into()), None),
        });
        v.push(match &self.pdfium_dll {
            Some(p) => match crate::pdfium::init(p).and_then(|_| crate::pdfium::version_probe()) {
                Ok(ver) => info("pdfium", "PDFium", Some(ver), EngineStatus::Available, true, "BSD-3-Clause (+ notices)", None, Some(p)),
                Err(e) => {
                    info("pdfium", "PDFium", None, EngineStatus::Failed, true, "BSD-3-Clause (+ notices)", Some(e.to_string()), Some(p))
                }
            },
            None => info(
                "pdfium",
                "PDFium",
                None,
                EngineStatus::Missing,
                true,
                "BSD-3-Clause (+ notices)",
                Some("bundled pdfium.dll not found".into()),
                None,
            ),
        });
        v.push(match &self.tesseract {
            Some(t) => {
                let out = process::run(probe(t, "tesseract", vec!["--version".into()]), ctx);
                match out {
                    Ok(o) if o.code == Some(0) => {
                        let text = format!("{}{}", o.stdout_str(), o.stderr_str());
                        let ver = text.lines().next().map(|l| l.trim().trim_start_matches("tesseract ").to_string());
                        let langs = self.tesseract_languages();
                        let detail = Some(format!("languages: {}", if langs.is_empty() { "none".to_string() } else { langs.join(", ") }));
                        info("tesseract", "Tesseract OCR", ver, EngineStatus::Available, false, "Apache-2.0", detail, Some(t))
                    }
                    Ok(o) => info(
                        "tesseract",
                        "Tesseract OCR",
                        None,
                        EngineStatus::Failed,
                        false,
                        "Apache-2.0",
                        Some(process::redact(&o.stderr_str())),
                        Some(t),
                    ),
                    Err(e) => {
                        info("tesseract", "Tesseract OCR", None, EngineStatus::Failed, false, "Apache-2.0", Some(e.to_string()), Some(t))
                    }
                }
            }
            None => info(
                "tesseract",
                "Tesseract OCR",
                None,
                EngineStatus::Missing,
                false,
                "Apache-2.0",
                Some("Install Tesseract OCR (with eng and ara language data)".into()),
                None,
            ),
        });
        v.push(match &self.soffice {
            Some(s) => {
                let ver = std::fs::read_to_string(s.parent().map(|p| p.join("version.ini")).unwrap_or_default())
                    .ok()
                    .and_then(|t| t.lines().find_map(|l| l.strip_prefix("MsiProductVersion=").map(|v| v.trim().to_string())));
                info("libreoffice", "LibreOffice", ver, EngineStatus::Available, false, "MPL-2.0", None, Some(s))
            }
            None => info(
                "libreoffice",
                "LibreOffice",
                None,
                EngineStatus::Missing,
                false,
                "MPL-2.0",
                Some("Install LibreOffice to enable Office conversion".into()),
                None,
            ),
        });
        v.push(match &self.edge {
            Some(e) => info(
                "html-renderer",
                "Microsoft Edge (headless print)",
                None,
                EngineStatus::Available,
                false,
                "System component",
                Some("Used offline with networking and scripts disabled".into()),
                Some(e),
            ),
            None => {
                info("html-renderer", "Microsoft Edge (headless print)", None, EngineStatus::Missing, false, "System component", None, None)
            }
        });
        v.push(info(
            "ghostscript",
            "Ghostscript",
            None,
            EngineStatus::DisabledByLicense,
            false,
            "AGPL-3.0 / commercial",
            Some("Not integrated pending license review".into()),
            None,
        ));
        v.push(match &self.verapdf {
            Some(vp) => info(
                "verapdf",
                "veraPDF validator",
                Some(vp.version.clone()),
                EngineStatus::Available,
                false,
                "GPL-3.0+ / MPL-2.0",
                Some(format!("Java: {}", vp.java.display())),
                Some(&vp.home),
            ),
            None => info(
                "verapdf",
                "veraPDF validator",
                None,
                EngineStatus::Missing,
                false,
                "GPL-3.0+ / MPL-2.0",
                Some("Install veraPDF (and a Java 11+ runtime) to enable PDF/A conversion: every result is validated by veraPDF".into()),
                None,
            ),
        });
        v
    }
}

fn probe<'a>(exe: &'a Path, engine: &'a str, args: Vec<std::ffi::OsString>) -> ProcessSpec<'a> {
    ProcessSpec { engine, exe, args, cwd: None, timeout: std::time::Duration::from_secs(20), env: vec![] }
}

#[allow(clippy::too_many_arguments)]
fn info(
    id: &'static str,
    name: &'static str,
    version: Option<String>,
    status: EngineStatus,
    bundled: bool,
    license: &'static str,
    detail: Option<String>,
    location: Option<&Path>,
) -> EngineInfo {
    EngineInfo { id, name, version, status, bundled, license, detail, location: location.map(|p| p.display().to_string()) }
}
