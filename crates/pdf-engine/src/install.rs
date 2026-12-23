//! Per-user installation of the optional external engines, started only by an explicit
//! user action (the Install button on the Engines page).
//!
//! * Every download is pinned: an official HTTPS URL, the exact size and the SHA-256
//!   published by (or verified against) the vendor. Nothing is extracted or executed
//!   before both match; HTTPS is enforced for redirects too.
//! * Downloads use Windows' own `curl.exe` from the system directory (never a PATH
//!   lookup) and go to a staging folder owned by the app, removed afterwards.
//! * Engines are installed for the current user under `%LOCALAPPDATA%\Programs`
//!   (the folders the engine discovery already searches). Existing folders are never
//!   overwritten. PATH and other system settings are not changed.
//! * Folders created this way carry a marker file so that they can be removed again.

use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::context::JobContext;
use crate::engines::{self, EngineSet};
use crate::error::{EngineError, Result};
use crate::process::{self, ProcessSpec};

/// A pinned download.
#[derive(Debug, Clone, Copy)]
pub struct Artifact {
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub license: &'static str,
}

/// Eclipse Temurin JRE 21 (SHA-256 from the release's `.sha256.txt`).
pub const JRE: Artifact = Artifact {
    file: "OpenJDK21U-jre_x64_windows_hotspot_21.0.13.1_2.zip",
    url: "https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/OpenJDK21U-jre_x64_windows_hotspot_21.0.13.1_2.zip",
    size: 49_108_427,
    sha256: "e15ee1e54a5a3b38027a09cedfa87bc3348d7dd3ce50866dd3d9671d7fffc6c1",
    license: "GPL-2.0 with Classpath Exception",
};
/// Folder name inside the Temurin zip.
pub const JRE_DIR: &str = "jdk-21.0.13.1+2-jre";

/// veraPDF 1.30.4 installer (release signature checked with the veraPDF key
/// 13DD102B4DD69354D12DE5A83184863278B17FE7 when the hash was pinned).
pub const VERAPDF: Artifact = Artifact {
    file: "verapdf-greenfield-1.30.4-installer.zip",
    url: "https://software.verapdf.org/releases/1.30/verapdf-greenfield-1.30.4-installer.zip",
    size: 32_971_924,
    sha256: "04415ef3f149526a3048b9889723e81320ddf013bd891bcc7f0f297f3eadcc23",
    license: "GPL-3.0+ / MPL-2.0",
};

/// Tesseract 5.4.0 (UB Mannheim build; SHA-256 as in the winget manifest).
pub const TESSERACT: Artifact = Artifact {
    file: "tesseract-ocr-w64-setup-5.4.0.20240606.exe",
    url: "https://github.com/UB-Mannheim/tesseract/releases/download/v5.4.0.20240606/tesseract-ocr-w64-setup-5.4.0.20240606.exe",
    size: 50_175_248,
    sha256: "c885fff6998e0608ba4bb8ab51436e1c6775c2bafc2559a19b423e18678b60c9",
    license: "Apache-2.0",
};

/// Language data from tesseract-ocr/tessdata_fast at a fixed commit.
pub const TESS_LANGS: [Artifact; 2] = [
    Artifact {
        file: "eng.traineddata",
        url: "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/87416418657359cb625c412a48b6e1d6d41c29bd/eng.traineddata",
        size: 4_113_088,
        sha256: "7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2",
        license: "Apache-2.0",
    },
    Artifact {
        file: "ara.traineddata",
        url: "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/87416418657359cb625c412a48b6e1d6d41c29bd/ara.traineddata",
        size: 1_432_056,
        sha256: "e3206d3dc87fd50c24a0fb9f01838615911d25168f4e64415244b67d2bb3e729",
        license: "Apache-2.0",
    },
];

/// LibreOffice 26.8.3 (SHA-256 from download.documentfoundation.org).
pub const LIBREOFFICE: Artifact = Artifact {
    file: "LibreOffice_26.8.3_Win_x86-64.msi",
    url: "https://download.documentfoundation.org/libreoffice/stable/26.8.3/win/x86_64/LibreOffice_26.8.3_Win_x86-64.msi",
    size: 376_311_808,
    sha256: "0e6918c273eabbdbbd800ee0dacbbf130a14c13c2e4cec861b06dd59e015bf94",
    license: "MPL-2.0",
};

/// Marker written into every folder this module creates.
pub const MARKER: &str = ".installed-by-pdf-studio";

pub const INSTALLABLE: [&str; 3] = ["tesseract", "libreoffice", "verapdf"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub name: &'static str,
    pub host: String,
    pub bytes: u64,
    pub license: &'static str,
}

/// What the Install button will do, shown to the user before anything is downloaded.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlan {
    pub engine: &'static str,
    pub version: &'static str,
    /// False when the engine is already available.
    pub installable: bool,
    /// True when the engine lives in a folder PDF Studio installed (it can be removed).
    pub removable: bool,
    pub items: Vec<PlanItem>,
    pub download_bytes: u64,
    /// Approximate disk space needed while installing.
    pub disk_bytes: u64,
    /// Windows may ask for permission (the installer's own manifest requests it).
    pub may_prompt: bool,
    pub target: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProgress {
    /// download | verify | extract | install | languages | finish
    pub phase: &'static str,
    pub item: &'static str,
    pub done: u64,
    pub total: u64,
}

pub type ProgressSink<'a> = &'a dyn Fn(InstallProgress);

fn host(url: &str) -> String {
    url.trim_start_matches("https://").split('/').next().unwrap_or_default().to_string()
}

fn item(a: &Artifact) -> PlanItem {
    PlanItem { name: a.file, host: host(a.url), bytes: a.size, license: a.license }
}

fn target_dir(engine: &str, programs: &Path) -> PathBuf {
    programs.join(match engine {
        "tesseract" => "Tesseract-OCR",
        "libreoffice" => "LibreOffice",
        _ => "veraPDF",
    })
}

fn jre_dir(programs: &Path) -> PathBuf {
    programs.join("Temurin").join(JRE_DIR)
}

fn marked(dir: &Path) -> bool {
    dir.join(MARKER).is_file()
}

/// Install plans for the installable engines, given the currently discovered set.
pub fn plans(programs: &Path, set: &EngineSet) -> Vec<InstallPlan> {
    INSTALLABLE
        .iter()
        .map(|&engine| {
            let target = target_dir(engine, programs);
            let (version, items, disk, may_prompt, present) = match engine {
                "tesseract" => {
                    let mut items = vec![item(&TESSERACT)];
                    items.extend(TESS_LANGS.iter().map(item));
                    ("5.4.0", items, 400_000_000, true, set.tesseract.is_some())
                }
                "libreoffice" => ("26.8.3", vec![item(&LIBREOFFICE)], 1_700_000_000, false, set.soffice.is_some()),
                _ => {
                    let mut items = vec![];
                    if engines::find_java().is_none() {
                        items.push(item(&JRE));
                    }
                    items.push(item(&VERAPDF));
                    ("1.30.4", items, 400_000_000, false, set.verapdf.is_some())
                }
            };
            let removable = marked(&target);
            InstallPlan {
                engine,
                version,
                installable: !present,
                removable,
                download_bytes: items.iter().map(|i| i.bytes).sum(),
                items,
                disk_bytes: disk,
                may_prompt,
                target: target.display().to_string(),
            }
        })
        .collect()
}

/// Install `engine` for the current user. `programs` is `%LOCALAPPDATA%\Programs` (a
/// different root is used by tests); `work` is an empty staging folder owned by the app.
pub fn install(engine: &str, programs: &Path, work: &Path, ctx: &JobContext, progress: ProgressSink<'_>) -> Result<()> {
    if !programs.is_absolute() || !work.is_absolute() {
        return Err(EngineError::Internal("install folders must be absolute".into()));
    }
    fs::create_dir_all(programs)?;
    fs::create_dir_all(work)?;
    match engine {
        "tesseract" => install_tesseract(programs, work, ctx, progress),
        "libreoffice" => install_libreoffice(programs, work, ctx, progress),
        "verapdf" => install_verapdf(programs, work, ctx, progress),
        _ => Err(EngineError::InvalidInput(format!("{engine} cannot be installed by PDF Studio"))),
    }
}

/// Remove an engine PDF Studio installed (only folders carrying the marker file).
pub fn remove(engine: &str, programs: &Path, ctx: &JobContext) -> Result<()> {
    if !INSTALLABLE.contains(&engine) {
        return Err(EngineError::InvalidInput(format!("{engine} cannot be removed by PDF Studio")));
    }
    let target = target_dir(engine, programs);
    if !marked(&target) {
        return Err(EngineError::InvalidInput("this engine was not installed by PDF Studio".into()));
    }
    if engine == "tesseract" {
        // Run Tesseract's own uninstaller in place (`_?=` keeps it from copying itself
        // and returning early) so its entry in Windows' app list is removed too.
        let un = target.join("tesseract-uninstall.exe");
        if un.is_file() {
            let params = format!("/S _?={}", target.display());
            let _ = process::run_elevatable("tesseract-uninstaller", &un, &params, ctx, Duration::from_secs(600))?;
        }
    }
    fs::remove_dir_all(&target)?;
    if engine == "verapdf" {
        let jre = jre_dir(programs);
        if marked(&jre) {
            fs::remove_dir_all(&jre)?;
        }
    }
    Ok(())
}

fn ensure_free(target: &Path, what: &str) -> Result<()> {
    if target.exists() && fs::read_dir(target)?.next().is_some() {
        return Err(EngineError::InvalidInput(format!(
            "the folder Programs\\{} already exists; remove it or choose the program manually",
            target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| what.to_string())
        )));
    }
    Ok(())
}

fn mark(dir: &Path, engine: &str, version: &str) -> Result<()> {
    let mut f = File::create(dir.join(MARKER))?;
    writeln!(f, "{engine} {version}\r\nInstalled by PDF Studio. Remove it from the Engines page.")?;
    Ok(())
}

#[cfg(windows)]
fn system_dir() -> Result<PathBuf> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    // SAFETY: the buffer length passed is the buffer's real length.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err(EngineError::Internal("system folder not found".into()));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

#[cfg(not(windows))]
fn system_dir() -> Result<PathBuf> {
    Ok(PathBuf::from("/usr/bin"))
}

#[cfg(windows)]
fn free_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut avail = 0u64;
    // SAFETY: `w` is NUL-terminated; the out pointer is valid; optional outputs are null.
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(avail)
}

#[cfg(not(windows))]
fn free_bytes(_dir: &Path) -> Option<u64> {
    None
}

fn check_space(dir: &Path, need: u64) -> Result<()> {
    match free_bytes(dir) {
        Some(f) if f < need => Err(EngineError::ResourceLimit(format!(
            "not enough free disk space: {} MB needed, {} MB free",
            need / 1_000_000,
            f / 1_000_000
        ))),
        _ => Ok(()),
    }
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = BufReader::new(File::open(path)?);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Check size and SHA-256; a file that does not match is deleted.
pub fn verify_artifact(path: &Path, a: &Artifact) -> Result<()> {
    let len = fs::metadata(path)?.len();
    let ok = len == a.size && sha256_file(path)? == a.sha256;
    if !ok {
        let _ = fs::remove_file(path);
        return Err(EngineError::OutputInvalid(format!("{} failed its checksum check (download corrupted or altered)", a.file)));
    }
    Ok(())
}

/// Download a pinned artifact into `work` and verify it (size and SHA-256).
pub fn download(a: &Artifact, work: &Path, ctx: &JobContext, progress: ProgressSink<'_>) -> Result<PathBuf> {
    let out = work.join(a.file);
    let curl = system_dir()?.join("curl.exe");
    let args: Vec<std::ffi::OsString> = vec![
        "--fail".into(),
        "--location".into(),
        "--proto".into(),
        "=https".into(),
        "--proto-redir".into(),
        "=https".into(),
        "--max-redirs".into(),
        "10".into(),
        "--silent".into(),
        "--show-error".into(),
        "--retry".into(),
        "3".into(),
        "--connect-timeout".into(),
        "30".into(),
        "--max-filesize".into(),
        a.size.to_string().into(),
        "--output".into(),
        out.clone().into_os_string(),
        a.url.into(),
    ];
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut tick = || -> Result<()> {
        if last.elapsed() >= Duration::from_millis(250) {
            last = Instant::now();
            let n = fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            if n > a.size {
                return Err(EngineError::OutputInvalid(format!("{} is larger than expected", a.file)));
            }
            progress(InstallProgress { phase: "download", item: a.file, done: n, total: a.size });
        }
        Ok(())
    };
    let spec = ProcessSpec { engine: "download", exe: &curl, args, cwd: Some(work), timeout: Duration::from_secs(3 * 3600), env: vec![] };
    let o = process::run_with_tick(spec, ctx, &mut tick).inspect_err(|_| {
        let _ = fs::remove_file(&out);
    })?;
    if o.code != Some(0) {
        let _ = fs::remove_file(&out);
        let msg = process::redact(o.stderr_str().trim());
        return Err(EngineError::failed(
            "download",
            format!("{}: {}", host(a.url), if msg.is_empty() { "download failed".into() } else { msg }),
        ));
    }
    progress(InstallProgress { phase: "verify", item: a.file, done: a.size, total: a.size });
    verify_artifact(&out, a)?;
    Ok(out)
}

/// Extract a zip into `dest`, refusing absolute paths, `..` components and links.
pub fn extract_zip(zip_path: &Path, dest: &Path, ctx: &JobContext, progress: ProgressSink<'_>, name: &'static str) -> Result<()> {
    const MAX_TOTAL: u64 = 4_000_000_000;
    let mut ar = zip::ZipArchive::new(BufReader::new(File::open(zip_path)?)).map_err(|e| EngineError::failed("zip", e))?;
    let n = ar.len() as u64;
    let mut written = 0u64;
    fs::create_dir_all(dest)?;
    for i in 0..ar.len() {
        ctx.check_cancelled()?;
        let mut e = ar.by_index(i).map_err(|e| EngineError::failed("zip", e))?;
        if e.is_symlink() {
            return Err(EngineError::InvalidInput("archive contains a link".into()));
        }
        let Some(rel) = e.enclosed_name() else {
            return Err(EngineError::InvalidInput("archive contains an unsafe path".into()));
        };
        let p = dest.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&p)?;
        } else {
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create_new(&p)?;
            let copied = std::io::copy(&mut (&mut e).take(MAX_TOTAL - written + 1), &mut out)?;
            written += copied;
            if written > MAX_TOTAL {
                return Err(EngineError::ResourceLimit("archive expands too much".into()));
            }
        }
        if i % 50 == 0 {
            progress(InstallProgress { phase: "extract", item: name, done: i as u64, total: n });
        }
    }
    Ok(())
}

/// Java major version from `java -version` (for example 21), if it runs.
fn java_major(java: &Path, ctx: &JobContext) -> Option<u32> {
    let spec =
        ProcessSpec { engine: "java", exe: java, args: vec!["-version".into()], cwd: None, timeout: Duration::from_secs(30), env: vec![] };
    let o = process::run(spec, ctx).ok()?;
    let text = o.stderr_str();
    let v = text.split('"').nth(1)?;
    let mut parts = v.split('.');
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok() // 1.8 -> 8
    } else {
        Some(first)
    }
}

/// Install the Temurin JRE into `programs\Temurin` (or return the one already there).
pub fn install_java(programs: &Path, work: &Path, ctx: &JobContext, progress: ProgressSink<'_>) -> Result<PathBuf> {
    let final_dir = jre_dir(programs);
    let java = final_dir.join("bin").join("java.exe");
    if java.is_file() {
        return Ok(java);
    }
    ensure_free(&final_dir, JRE_DIR)?;
    let zip = download(&JRE, work, ctx, progress)?;
    let root = programs.join("Temurin");
    fs::create_dir_all(&root)?;
    let stage = root.join(format!(".pdfstudio-{}", uuid::Uuid::new_v4().simple()));
    let r = (|| {
        extract_zip(&zip, &stage, ctx, progress, JRE.file)?;
        let inner = stage.join(JRE_DIR);
        if !inner.join("bin").join("java.exe").is_file() {
            return Err(EngineError::OutputInvalid("the Java archive has an unexpected layout".into()));
        }
        if final_dir.exists() {
            fs::remove_dir(&final_dir)?; // empty (checked above)
        }
        fs::rename(&inner, &final_dir)?;
        mark(&final_dir, "java", "21.0.13.1+2")
    })();
    let _ = fs::remove_dir_all(&stage);
    r?;
    Ok(java)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// IzPack automated-install description: CLI only, into `target`.
pub fn verapdf_auto_install_xml(target: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<AutomatedInstallation langpack="eng">
    <com.izforge.izpack.panels.htmlhello.HTMLHelloPanel id="welcome"/>
    <com.izforge.izpack.panels.target.TargetPanel id="install_dir">
        <installpath>{}</installpath>
    </com.izforge.izpack.panels.target.TargetPanel>
    <com.izforge.izpack.panels.packs.PacksPanel id="sdk_pack_select">
        <pack index="0" name="veraPDF GUI" selected="false"/>
        <pack index="1" name="veraPDF CLI" selected="true"/>
        <pack index="2" name="veraPDF Documentation" selected="false"/>
        <pack index="3" name="veraPDF Sample Plugins" selected="false"/>
    </com.izforge.izpack.panels.packs.PacksPanel>
    <com.izforge.izpack.panels.install.InstallPanel id="install"/>
    <com.izforge.izpack.panels.finish.FinishPanel id="finish"/>
</AutomatedInstallation>
"#,
        xml_escape(&target.display().to_string())
    )
}

fn find_file(dir: &Path, pred: &dyn Fn(&str) -> bool, depth: u32) -> Option<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(dir).ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in &entries {
        let p = e.path();
        if p.is_file() && pred(&e.file_name().to_string_lossy()) {
            return Some(p);
        }
    }
    if depth == 0 {
        return None;
    }
    entries.iter().filter(|e| e.path().is_dir()).find_map(|e| find_file(&e.path(), pred, depth - 1))
}

fn install_verapdf(programs: &Path, work: &Path, ctx: &JobContext, progress: ProgressSink<'_>) -> Result<()> {
    let target = target_dir("verapdf", programs);
    ensure_free(&target, "veraPDF")?;
    check_space(programs, 400_000_000)?;
    let java = match engines::find_java().filter(|j| java_major(j, ctx).is_some_and(|m| m >= 11)) {
        Some(j) => j,
        None => install_java(programs, work, ctx, progress)?,
    };
    let zip = download(&VERAPDF, work, ctx, progress)?;
    let stage = work.join("verapdf");
    extract_zip(&zip, &stage, ctx, progress, VERAPDF.file)?;
    let jar = find_file(&stage, &|n| n.starts_with("verapdf-izpack-installer") && n.ends_with(".jar"), 2)
        .ok_or_else(|| EngineError::OutputInvalid("the veraPDF archive has an unexpected layout".into()))?;
    let auto = work.join("verapdf-auto-install.xml");
    fs::write(&auto, verapdf_auto_install_xml(&target))?;
    progress(InstallProgress { phase: "install", item: VERAPDF.file, done: 0, total: 0 });
    let spec = ProcessSpec {
        engine: "verapdf-installer",
        exe: &java,
        args: vec!["-jar".into(), jar.into_os_string(), auto.into_os_string()],
        cwd: Some(work),
        timeout: Duration::from_secs(900),
        env: vec![],
    };
    let o = process::run(spec, ctx).inspect_err(|_| {
        let _ = fs::remove_dir_all(&target);
    })?;
    if o.code != Some(0) || engines::verapdf_version(&target).is_none() {
        let _ = fs::remove_dir_all(&target);
        return Err(EngineError::failed(
            "verapdf-installer",
            process::redact(o.stderr_str().lines().last().unwrap_or("installation failed")),
        ));
    }
    progress(InstallProgress { phase: "finish", item: VERAPDF.file, done: 1, total: 1 });
    mark(&target, "verapdf", "1.30.4")
}

fn install_tesseract(programs: &Path, work: &Path, ctx: &JobContext, progress: ProgressSink<'_>) -> Result<()> {
    let target = target_dir("tesseract", programs);
    ensure_free(&target, "Tesseract-OCR")?;
    check_space(programs, 400_000_000)?;
    // In silent mode the Tesseract installer uninstalls any registered Tesseract first.
    // Never let it touch an existing installation.
    if tesseract_registered(ctx)? {
        return Err(EngineError::InvalidInput(
            "Tesseract is already registered on this computer; use Choose program to select its tesseract.exe".into(),
        ));
    }
    let exe = download(&TESSERACT, work, ctx, progress)?;
    progress(InstallProgress { phase: "install", item: TESSERACT.file, done: 0, total: 0 });
    // NSIS: silent, current-user mode, target folder (must be last and unquoted).
    let params = format!("/S /CurrentUser /D={}", target.display());
    // The folder was empty or absent before, so anything left after a failure is ours.
    let cleanup = || {
        let _ = fs::remove_dir_all(&target);
    };
    let code = process::run_elevatable("tesseract-installer", &exe, &params, ctx, Duration::from_secs(1800)).inspect_err(|_| cleanup())?;
    if code != 0 {
        cleanup();
        return Err(EngineError::failed("tesseract-installer", format!("the installer ended with code {code}")));
    }
    if !target.join("tesseract.exe").is_file() {
        cleanup();
        return Err(EngineError::OutputInvalid("Tesseract was not installed in the expected folder".into()));
    }
    mark(&target, "tesseract", "5.4.0")?;
    let tessdata = target.join("tessdata");
    fs::create_dir_all(&tessdata)?;
    for lang in &TESS_LANGS {
        let dest = tessdata.join(lang.file);
        // Keep language data the installer already put there.
        if fs::metadata(&dest).map(|m| m.len() > 100_000).unwrap_or(false) {
            continue;
        }
        progress(InstallProgress { phase: "languages", item: lang.file, done: 0, total: lang.size });
        let f = download(lang, work, ctx, progress)?;
        let tmp = tessdata.join(format!("{}.partial", lang.file));
        fs::copy(&f, &tmp)?;
        if dest.exists() {
            fs::remove_file(&dest)?;
        }
        fs::rename(&tmp, &dest)?;
    }
    progress(InstallProgress { phase: "finish", item: TESSERACT.file, done: 1, total: 1 });
    Ok(())
}

/// True when Windows has a Tesseract installation registered (machine or user).
fn tesseract_registered(ctx: &JobContext) -> Result<bool> {
    let reg = system_dir()?.join("reg.exe");
    for key in [
        r"HKLM\SOFTWARE\Tesseract-OCR",
        r"HKCU\SOFTWARE\Tesseract-OCR",
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Tesseract-OCR",
        r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Tesseract-OCR",
    ] {
        let spec = ProcessSpec {
            engine: "reg",
            exe: &reg,
            args: vec!["query".into(), key.into(), "/reg:64".into()],
            cwd: None,
            timeout: Duration::from_secs(30),
            env: vec![],
        };
        if process::run(spec, ctx)?.code == Some(0) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn install_libreoffice(programs: &Path, work: &Path, ctx: &JobContext, progress: ProgressSink<'_>) -> Result<()> {
    let target = target_dir("libreoffice", programs);
    ensure_free(&target, "LibreOffice")?;
    check_space(programs, 1_700_000_000)?;
    let msi = download(&LIBREOFFICE, work, ctx, progress)?;
    progress(InstallProgress { phase: "install", item: LIBREOFFICE.file, done: 0, total: 0 });
    let msiexec = system_dir()?.join("msiexec.exe");
    // Administrative install: unpacks the program into the target folder for this user,
    // without registering it system-wide.
    let params = format!("/a \"{}\" /qn TARGETDIR=\"{}\"", msi.display(), target.display());
    let code = process::run_elevatable("libreoffice-installer", &msiexec, &params, ctx, Duration::from_secs(3600)).inspect_err(|_| {
        let _ = fs::remove_dir_all(&target);
    })?;
    if code != 0 && code != 3010 {
        let _ = fs::remove_dir_all(&target);
        return Err(EngineError::failed("libreoffice-installer", format!("Windows Installer ended with code {code}")));
    }
    if engines::find_soffice_under(&target).is_none() {
        let _ = fs::remove_dir_all(&target);
        return Err(EngineError::OutputInvalid("LibreOffice was not installed in the expected folder".into()));
    }
    // The administrative install leaves a copy of the package in the folder; it is not needed.
    if let Some(copy) = find_file(&target, &|n| n.eq_ignore_ascii_case(LIBREOFFICE.file), 0) {
        let _ = fs::remove_file(copy);
    }
    progress(InstallProgress { phase: "finish", item: LIBREOFFICE.file, done: 1, total: 1 });
    mark(&target, "libreoffice", "26.8.3")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_artifacts_are_https_and_well_formed() {
        let mut all = vec![JRE, VERAPDF, TESSERACT, LIBREOFFICE];
        all.extend(TESS_LANGS);
        for a in all {
            assert!(a.url.starts_with("https://"), "{}", a.url);
            assert!(a.url.ends_with(a.file) || a.url.contains("%2B"), "{}", a.url);
            assert_eq!(a.sha256.len(), 64);
            assert!(a.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert!(a.size > 1_000_000);
        }
    }

    #[test]
    fn checksum_mismatch_deletes_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.bin");
        fs::write(&p, vec![7u8; 1234]).unwrap();
        let a = Artifact { file: "x.bin", url: "https://example.invalid/x.bin", size: 1234, sha256: "00", license: "" };
        assert!(matches!(verify_artifact(&p, &a), Err(EngineError::OutputInvalid(_))));
        assert!(!p.exists());
        fs::write(&p, vec![7u8; 1234]).unwrap();
        let good = sha256_file(&p).unwrap();
        let a = Artifact { sha256: Box::leak(good.into_boxed_str()), ..a };
        verify_artifact(&p, &a).unwrap();
        assert!(p.exists());
    }

    #[test]
    fn zip_extraction_refuses_traversal() {
        use zip::write::SimpleFileOptions;
        let d = tempfile::tempdir().unwrap();
        let zp = d.path().join("evil.zip");
        let mut z = zip::ZipWriter::new(File::create(&zp).unwrap());
        z.start_file("ok/a.txt", SimpleFileOptions::default()).unwrap();
        z.write_all(b"fine").unwrap();
        z.start_file("../escape.txt", SimpleFileOptions::default()).unwrap();
        z.write_all(b"bad").unwrap();
        z.finish().unwrap();
        let dest = d.path().join("out");
        let ctx = JobContext::new(d.path());
        let r = extract_zip(&zp, &dest, &ctx, &|_| {}, "evil.zip");
        assert!(matches!(r, Err(EngineError::InvalidInput(_))));
        assert!(!d.path().join("escape.txt").exists());
    }

    #[test]
    fn auto_install_xml_escapes_path() {
        let x = verapdf_auto_install_xml(Path::new(r"C:\Users\A&B <x>\Programs\veraPDF"));
        assert!(x.contains(r"C:\Users\A&amp;B &lt;x&gt;\Programs\veraPDF"));
        assert!(x.contains(r#"name="veraPDF CLI" selected="true""#));
    }

    #[test]
    fn existing_folders_are_not_overwritten_and_unmarked_cannot_be_removed() {
        let d = tempfile::tempdir().unwrap();
        let programs = d.path().join("Programs");
        let t = programs.join("veraPDF");
        fs::create_dir_all(&t).unwrap();
        fs::write(t.join("user-file.txt"), "keep").unwrap();
        let ctx = JobContext::new(d.path());
        let work = d.path().join("work");
        let r = install("verapdf", &programs, &work, &ctx, &|_| {});
        assert!(matches!(r, Err(EngineError::InvalidInput(_))), "{r:?}");
        assert!(matches!(remove("verapdf", &programs, &ctx), Err(EngineError::InvalidInput(_))));
        assert!(t.join("user-file.txt").exists());
        assert!(matches!(install("ghostscript", &programs, &work, &ctx, &|_| {}), Err(EngineError::InvalidInput(_))));
    }

    #[test]
    fn plans_list_downloads_and_state() {
        let d = tempfile::tempdir().unwrap();
        let p = plans(d.path(), &EngineSet::default());
        assert_eq!(p.len(), 3);
        assert!(p.iter().all(|x| x.installable && !x.removable));
        let lo = p.iter().find(|x| x.engine == "libreoffice").unwrap();
        assert_eq!(lo.download_bytes, LIBREOFFICE.size);
        assert_eq!(lo.items[0].host, "download.documentfoundation.org");
        let t = p.iter().find(|x| x.engine == "tesseract").unwrap();
        assert_eq!(t.items.len(), 3);
        assert!(t.may_prompt);
    }
}
