//! Tauri commands (typed IPC). Paths never cross the IPC boundary from the webview; all
//! file access goes through grants created by native dialogs or the native drop handler.

use std::path::PathBuf;
use std::sync::Arc;

use pdf_engine::qpdf::Secret;
use pdf_engine::JobContext;
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::commit;
use crate::error::{AppError, AppResult};
use crate::grants::{display_name, FileRef};
use crate::jobs::{self, JobEvent, JobStatus, OutputInfo};
use crate::state::AppState;
use crate::storage::{self, HistoryEntry, RecentFile, Settings};
use crate::tools::{self, JobRequest, OutKind, Target};

type S<'a> = State<'a, Arc<AppState>>;

fn filters_for(kind: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    match kind {
        "pdf" => vec![("PDF", vec!["pdf"])],
        "images" => vec![("Images", vec!["jpg", "jpeg", "png", "webp", "tif", "tiff", "bmp", "gif"])],
        "text" => vec![("Text", vec!["txt", "text", "md", "csv", "log"])],
        "word" => vec![("Documents", vec!["doc", "docx", "odt", "rtf"])],
        "excel" => vec![("Spreadsheets", vec!["xls", "xlsx", "ods"])],
        "powerpoint" => vec![("Presentations", vec!["ppt", "pptx", "odp"])],
        "html" => vec![("HTML", vec!["html", "htm"])],
        "executable" => vec![("Programs", vec!["exe", "com"])],
        "certificate" => vec![("Certificates (PKCS#12)", vec!["pfx", "p12"])],
        _ => vec![],
    }
}

#[tauri::command]
pub async fn select_input_files(app: AppHandle, state: S<'_>, kind: String, multiple: bool) -> AppResult<Vec<FileRef>> {
    #[cfg(feature = "e2e")]
    if let Some(p) = crate::e2e::take_input() {
        return grant_paths(&state, &[p]);
    }
    let mut b = app.dialog().file();
    for (name, exts) in filters_for(&kind) {
        b = b.add_filter(name, &exts);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    if multiple {
        b.pick_files(move |r| {
            let _ = tx.send(r.map(|v| v.into_iter().filter_map(|p| p.into_path().ok()).collect::<Vec<_>>()));
        });
    } else {
        b.pick_file(move |r| {
            let _ = tx.send(r.and_then(|p| p.into_path().ok()).map(|p| vec![p]));
        });
    }
    let paths = rx.await.map_err(AppError::internal)?.unwrap_or_default();
    grant_paths(&state, &paths)
}

pub fn grant_paths(state: &AppState, paths: &[PathBuf]) -> AppResult<Vec<FileRef>> {
    let mut out = Vec::new();
    let recent = state.settings().recent_enabled;
    for p in paths.iter().take(500) {
        let r = state.grants.lock().unwrap_or_else(|e| e.into_inner()).grant_read(p)?;
        if recent {
            let _ = storage::add_recent(&state.db.lock().unwrap_or_else(|e| e.into_inner()), &p.to_string_lossy());
        }
        out.push(r);
    }
    Ok(out)
}

#[tauri::command]
pub async fn select_output_file(app: AppHandle, state: S<'_>, default_name: String, extension: String) -> AppResult<Option<FileRef>> {
    let ext = extension.trim_start_matches('.').to_ascii_lowercase();
    if ext.is_empty() || ext.len() > 8 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(AppError::new("INVALID_INPUT", "errors.invalidInput"));
    }
    let mut name = commit::safe_file_name(&default_name);
    if !name.to_ascii_lowercase().ends_with(&format!(".{ext}")) {
        name = format!("{name}.{ext}");
    }
    #[cfg(feature = "e2e")]
    if let Some(p) = crate::e2e::take_output(&name) {
        return Ok(Some(state.grants.lock().unwrap_or_else(|e| e.into_inner()).grant_output_file(&p)?));
    }
    let mut b = app.dialog().file().add_filter(ext.to_uppercase(), &[ext.as_str()]).set_file_name(name).set_can_create_directories(true);
    if let Some(d) = state.settings().default_output_folder {
        b = b.set_directory(d);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    b.save_file(move |r| {
        let _ = tx.send(r.and_then(|p| p.into_path().ok()));
    });
    let Some(mut path) = rx.await.map_err(AppError::internal)? else { return Ok(None) };
    if path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) != Some(ext.clone()) {
        path.set_extension(&ext);
    }
    Ok(Some(state.grants.lock().unwrap_or_else(|e| e.into_inner()).grant_output_file(&path)?))
}

#[tauri::command]
pub async fn select_output_folder(app: AppHandle, state: S<'_>) -> AppResult<Option<FileRef>> {
    #[cfg(feature = "e2e")]
    if let Some(p) = crate::e2e::take_folder() {
        return Ok(Some(state.grants.lock().unwrap_or_else(|e| e.into_inner()).grant_output_folder(&p)?));
    }
    let mut b = app.dialog().file().set_can_create_directories(true);
    if let Some(d) = state.settings().default_output_folder {
        b = b.set_directory(d);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    b.pick_folder(move |r| {
        let _ = tx.send(r.and_then(|p| p.into_path().ok()));
    });
    let Some(path) = rx.await.map_err(AppError::internal)? else { return Ok(None) };
    Ok(Some(state.grants.lock().unwrap_or_else(|e| e.into_inner()).grant_output_folder(&path)?))
}

#[tauri::command]
pub fn release_file_grant(state: S<'_>, id: String) {
    state.grants.lock().unwrap_or_else(|e| e.into_inner()).release(&id);
}

/// Re-read a granted file's identity after the user confirms the file changed on purpose.
#[tauri::command]
pub fn refresh_file_grant(state: S<'_>, id: String) -> AppResult<FileRef> {
    state.grants.lock().unwrap_or_else(|e| e.into_inner()).refresh_read(&id)
}

fn read_path(state: &AppState, id: &str) -> AppResult<PathBuf> {
    state.grants.lock().unwrap_or_else(|e| e.into_inner()).resolve_read(id)
}

fn qpdf(state: &AppState) -> AppResult<pdf_engine::qpdf::Qpdf> {
    state.engines().qpdf.ok_or_else(|| AppError::new("ENGINE_MISSING", "errors.engineMissing").with_detail("QPDF"))
}

fn scratch_ctx(state: &AppState) -> AppResult<(JobContext, PathBuf)> {
    let dir = state.paths.jobs.join(format!("q-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir)?;
    Ok((JobContext::new(&dir), dir))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(AppError::internal)?
}

#[tauri::command]
pub async fn get_pdf_info(state: S<'_>, file_id: String, password: Option<Secret>) -> AppResult<pdf_engine::ops::info::DocumentInfo> {
    let st = state.inner().clone();
    blocking(move || {
        let path = read_path(&st, &file_id)?;
        let q = qpdf(&st)?;
        let (ctx, dir) = scratch_ctx(&st)?;
        let r = pdf_engine::ops::info::inspect(&q, &path, password.as_ref(), &ctx);
        let _ = std::fs::remove_dir_all(dir);
        Ok(r?)
    })
    .await
}

#[tauri::command]
pub async fn get_pdf_thumbnail(state: S<'_>, file_id: String, page: u32, max_px: u32, password: Option<Secret>) -> AppResult<Response> {
    let st = state.inner().clone();
    blocking(move || {
        let path = read_path(&st, &file_id)?;
        let png = pdf_engine::pdfium::with(|p| {
            let doc = pdf_engine::pdfium::open(p, &path, password.as_ref())?;
            let n = pdf_engine::pdfium::page_count(&doc);
            if page == 0 || page > n {
                return Err(pdf_engine::EngineError::InvalidPageRange(format!("page {page} does not exist")));
            }
            let img = pdf_engine::pdfium::render_thumbnail(&doc, (page - 1) as i32, max_px.clamp(32, 2048) as u16)?;
            let mut buf = std::io::Cursor::new(Vec::new());
            img.write_to(&mut buf, image::ImageFormat::Png)?;
            Ok(buf.into_inner())
        })?;
        Ok(Response::new(png))
    })
    .await
}

pub const MAX_VIEW_BYTES: u64 = 1024 * 1024 * 1024;

/// Bounded binary transfer of a granted file (PDF viewer, image previews).
#[tauri::command]
pub async fn read_granted_file(state: S<'_>, file_id: String) -> AppResult<Response> {
    let st = state.inner().clone();
    blocking(move || {
        let path = read_path(&st, &file_id)?;
        let len = std::fs::metadata(&path)?.len();
        if len > MAX_VIEW_BYTES {
            return Err(AppError::new("RESOURCE_LIMIT", "errors.resourceLimit"));
        }
        Ok(Response::new(std::fs::read(&path)?))
    })
    .await
}

#[tauri::command]
pub async fn get_form_fields(state: S<'_>, file_id: String, password: Option<Secret>) -> AppResult<pdf_engine::ops::forms::FormInfo> {
    let st = state.inner().clone();
    blocking(move || Ok(pdf_engine::ops::forms::list(&read_path(&st, &file_id)?, password.as_ref())?)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareInput {
    pub file_id: String,
    pub password: Option<Secret>,
}

#[tauri::command]
pub async fn compare_pdfs(state: S<'_>, a: CompareInput, b: CompareInput) -> AppResult<pdf_engine::ops::compare::CompareReport> {
    let st = state.inner().clone();
    blocking(move || {
        let pa = read_path(&st, &a.file_id)?;
        let pb = read_path(&st, &b.file_id)?;
        let (ctx, dir) = scratch_ctx(&st)?;
        let r = pdf_engine::ops::compare::compare(&pa, a.password.as_ref(), &pb, b.password.as_ref(), &ctx);
        let _ = std::fs::remove_dir_all(dir);
        Ok(r?)
    })
    .await
}

/// Text runs of one page for the "edit original text" screen (read-only).
#[tauri::command]
pub async fn list_text_runs(
    state: S<'_>,
    file_id: String,
    page: u32,
    password: Option<Secret>,
) -> AppResult<pdf_engine::ops::textedit::PageRuns> {
    let st = state.inner().clone();
    blocking(move || {
        let path = read_path(&st, &file_id)?;
        Ok(pdf_engine::ops::textedit::list_runs(&path, password.as_ref(), page)?)
    })
    .await
}

/// Tables of one page for PDF to Excel (read-only): detected, or cut as the user marked them.
#[tauri::command]
pub async fn list_tables(
    state: S<'_>,
    file_id: String,
    page: u32,
    password: Option<Secret>,
    manual: Option<Vec<pdf_engine::ops::reconstruct::ManualTable>>,
) -> AppResult<Vec<pdf_engine::ops::reconstruct::DetectedTable>> {
    let st = state.inner().clone();
    blocking(move || {
        let path = read_path(&st, &file_id)?;
        Ok(pdf_engine::ops::reconstruct::list_tables(&path, password.as_ref(), page, manual)?)
    })
    .await
}

/// Check every certificate signature of a PDF against the Windows trusted roots.
/// Read-only. The network is used only with `check_revocation`, to ask the issuers of
/// trusted certificates whether they were revoked.
#[tauri::command]
pub async fn verify_signatures(
    state: S<'_>,
    file_id: String,
    password: Option<Secret>,
    check_revocation: bool,
) -> AppResult<pdf_engine::ops::signature::verify::VerifyReport> {
    let st = state.inner().clone();
    blocking(move || {
        let path = read_path(&st, &file_id)?;
        if std::fs::metadata(&path)?.len() > 512 * 1024 * 1024 {
            return Err(AppError::new("RESOURCE_LIMIT", "errors.resourceLimit"));
        }
        let trust = pdf_engine::ops::signature::verify::Trust {
            revocation: check_revocation,
            ..pdf_engine::ops::signature::verify::Trust::system()
        };
        Ok(pdf_engine::ops::signature::verify::verify_file(&path, password.as_ref(), &trust, crate::tools::unix_now())?)
    })
    .await
}

#[tauri::command]
pub async fn start_job(state: S<'_>, request: serde_json::Value, on_event: Channel<JobEvent>) -> AppResult<String> {
    let parsed: JobRequest = serde_json::from_value(request.clone())
        .map_err(|e| AppError::new("INVALID_INPUT", "errors.invalidRequest").with_detail(e.to_string()))?;
    let st = state.inner().clone();
    let (id, cancel) = st.jobs.create(parsed.tool_id(), Some(on_event), jobs::sanitize(&request));
    st.jobs.set_status(&id, JobStatus::Validating, "jobs.validating");
    let prepared = match tools::prepare(&st, parsed) {
        Ok(p) => p,
        Err(e) => {
            st.jobs.finish_err(&id, e, vec![]);
            return Ok(id);
        }
    };
    st.jobs.set_status(&id, JobStatus::Queued, "jobs.queued");
    let job_id = id.clone();
    tauri::async_runtime::spawn(async move {
        let sem = st.jobs.semaphore();
        let permit = sem.acquire_owned().await;
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            st.jobs.finish_err(&job_id, AppError::new("CANCELLED", "errors.cancelled"), vec![]);
            return;
        }
        let st2 = st.clone();
        let jid = job_id.clone();
        let res = tauri::async_runtime::spawn_blocking(move || execute(&st2, &jid, prepared, cancel)).await;
        drop(permit);
        if let Err(e) = res {
            st.jobs.finish_err(&job_id, AppError::internal(e), vec![]);
        }
    });
    Ok(id)
}

pub(crate) fn execute(st: &Arc<AppState>, id: &str, p: tools::Prepared, cancel: Arc<std::sync::atomic::AtomicBool>) {
    let timer = jobs::Timer::start();
    let stage = st.paths.jobs.join(id);
    let tool = p.request.tool_id().to_string();
    let result = (|| -> AppResult<(Vec<OutputInfo>, Vec<String>, Option<serde_json::Value>)> {
        std::fs::create_dir_all(stage.join("work"))?;
        st.jobs.set_status(id, JobStatus::Running, "jobs.running");
        let q = qpdf(st)?;
        let jm = st.clone();
        let jid = id.to_string();
        let ctx = JobContext::new(stage.join("work"))
            .with_cancel(cancel.clone())
            .with_progress(Arc::new(move |d, t| jm.jobs.progress(&jid, d, t)));
        let run = tools::run(&p, &q, &ctx, &stage, st)?;
        ctx.check_cancelled()?;
        // Verify every output independently.
        st.jobs.set_status(id, JobStatus::Verifying, "jobs.verifying");
        let mut warnings = run.warnings.clone();
        for (path, kind, pages) in &run.files {
            match kind {
                OutKind::Pdf => {
                    let expected = if *pages > 0 { Some(*pages) } else { None };
                    let v = pdf_engine::verify::verify_pdf(&q, path, run.verify_password.as_ref(), expected, &ctx)?;
                    warnings.extend(v.warnings);
                }
                OutKind::Image(f) => {
                    pdf_engine::verify::verify_image(path, *f)?;
                }
                OutKind::Text => {
                    pdf_engine::verify::verify_text(path)?;
                }
                OutKind::Any => {
                    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) == 0 {
                        return Err(AppError::new("OUTPUT_INVALID", "errors.outputInvalid"));
                    }
                }
            }
        }
        if run.files.is_empty() {
            return Err(AppError::new("OUTPUT_INVALID", "errors.noOutput").with_detail(warnings.join("; ")));
        }
        ctx.check_cancelled()?;
        // Commit. Cancellation is no longer honoured from here on (reported honestly).
        st.jobs.set_status(id, JobStatus::Committing, "jobs.committing");
        let names = tools::final_names(&p, &run);
        let mut committed = Vec::new();
        let mut infos = Vec::new();
        for (i, (path, _, _)) in run.files.iter().enumerate() {
            let res = match &p.target {
                Target::File { path: dest, overwrite } => {
                    if *overwrite {
                        commit::commit_exact(path, dest, true)
                    } else if p.collision_rename {
                        commit::commit_rename(path, dest)
                    } else {
                        commit::commit_exact(path, dest, false)
                    }
                }
                Target::Folder { dir } => {
                    let name = names.get(i).cloned().unwrap_or_else(|| display_name(path));
                    commit::commit_rename(path, &dir.join(commit::safe_file_name(&name)))
                }
            };
            match res {
                Ok(final_path) => {
                    let size = std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
                    infos.push(OutputInfo {
                        index: i,
                        name: display_name(&final_path),
                        size_bytes: size,
                        folder_hint: final_path.parent().map(display_name).unwrap_or_default(),
                    });
                    committed.push(final_path);
                }
                Err(e) => {
                    st.jobs.set_outputs(id, committed.clone());
                    return Err(AppError {
                        detail: Some(format!("{} of {} files were saved before the error", committed.len(), run.files.len())),
                        ..e
                    });
                }
            }
        }
        st.jobs.set_outputs(id, committed.clone());
        if st.settings().history_enabled {
            let db = st.db.lock().unwrap_or_else(|e| e.into_inner());
            let ins: Vec<String> = p.inputs.iter().map(|x| x.to_string_lossy().into_owned()).collect();
            let outs: Vec<(String, u64)> =
                committed.iter().zip(infos.iter()).map(|(c, i)| (c.to_string_lossy().into_owned(), i.size_bytes)).collect();
            let _ = storage::record_job(&db, id, &tool, "completed", None, timer.ms(), &ins, &outs);
        }
        Ok((infos, warnings, run.report))
    })();
    match result {
        Ok((outs, warnings, report)) => st.jobs.finish_ok(id, outs, warnings, report),
        Err(e) => {
            let partial = st.jobs.snapshot(id).map(|s| s.outputs).unwrap_or_default();
            if st.settings().history_enabled && e.code != "CANCELLED" {
                let db = st.db.lock().unwrap_or_else(|e| e.into_inner());
                let _ = storage::record_job(&db, id, &tool, "failed", Some(&e.code), timer.ms(), &[], &[]);
            }
            st.jobs.finish_err(id, e, partial);
        }
    }
    let _ = std::fs::remove_dir_all(&stage);
}

#[tauri::command]
pub fn get_job(state: S<'_>, id: String) -> AppResult<JobEvent> {
    state.jobs.snapshot(&id)
}

#[tauri::command]
pub fn list_jobs(state: S<'_>) -> Vec<JobEvent> {
    state.jobs.list()
}

#[tauri::command]
pub fn cancel_job(state: S<'_>, id: String) -> AppResult<()> {
    state.jobs.cancel(&id)
}

/// The retry snapshot of a job (passwords removed) so the UI can re-submit it after
/// re-authorization; grants are revalidated by `start_job`.
#[tauri::command]
pub fn get_retry_request(state: S<'_>, id: String) -> AppResult<serde_json::Value> {
    state.jobs.sanitized_request(&id)
}

#[tauri::command]
pub fn open_result(app: AppHandle, state: S<'_>, job_id: String, index: usize) -> AppResult<()> {
    let p = state.jobs.output_path(&job_id, index)?;
    app.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(AppError::internal)
}

#[tauri::command]
pub fn reveal_result(app: AppHandle, state: S<'_>, job_id: String, index: usize) -> AppResult<()> {
    let p = state.jobs.output_path(&job_id, index)?;
    app.opener().reveal_item_in_dir(&p).map_err(AppError::internal)
}

/// Grant read access to a just-produced output (e.g. "open in viewer").
#[tauri::command]
pub fn grant_result(state: S<'_>, job_id: String, index: usize) -> AppResult<FileRef> {
    let p = state.jobs.output_path(&job_id, index)?;
    state.grants.lock().unwrap_or_else(|e| e.into_inner()).grant_read(&p)
}

#[tauri::command]
pub async fn list_engines(state: S<'_>) -> AppResult<Vec<pdf_engine::engines::EngineInfo>> {
    let st = state.inner().clone();
    blocking(move || {
        let (ctx, dir) = scratch_ctx(&st)?;
        let r = st.engines().health(&ctx);
        let _ = std::fs::remove_dir_all(dir);
        Ok(r)
    })
    .await
}

fn programs_dir() -> AppResult<PathBuf> {
    pdf_engine::engines::user_programs_dir().ok_or_else(|| AppError::internal("LOCALAPPDATA is not set"))
}

/// What each Install button would download (shown before anything happens).
#[tauri::command]
pub fn engine_install_plans(state: S<'_>) -> AppResult<Vec<pdf_engine::install::InstallPlan>> {
    Ok(pdf_engine::install::plans(&programs_dir()?, &state.engines()))
}

/// Download, verify and install an engine for the current user. Started only from the
/// Install button after the user confirmed the plan. Progress goes to `on_event`.
#[tauri::command]
pub async fn install_engine(state: S<'_>, engine: String, on_event: Channel<pdf_engine::install::InstallProgress>) -> AppResult<()> {
    if !pdf_engine::install::INSTALLABLE.contains(&engine.as_str()) {
        return Err(AppError::new("INVALID_INPUT", "errors.invalidInput"));
    }
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut slot = state.install.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(AppError::new("INVALID_INPUT", "errors.installRunning"));
        }
        *slot = Some(cancel.clone());
    }
    let st = state.inner().clone();
    let r = blocking(move || {
        let programs = programs_dir()?;
        let work = st.paths.cache.join(format!("engine-install-{}", uuid::Uuid::new_v4().simple()));
        let ctx = JobContext::new(&work).with_cancel(cancel);
        tracing::info!(engine = %engine, "engine install started");
        let r = pdf_engine::install::install(&engine, &programs, &work, &ctx, &|p| {
            let _ = on_event.send(p);
        });
        let _ = std::fs::remove_dir_all(&work);
        st.rediscover_engines();
        match &r {
            Ok(()) => tracing::info!(engine = %engine, "engine install finished"),
            Err(e) => tracing::warn!(engine = %engine, code = e.code(), "engine install failed"),
        }
        Ok(r?)
    })
    .await;
    *state.install.lock().unwrap_or_else(|e| e.into_inner()) = None;
    r
}

#[tauri::command]
pub fn cancel_engine_install(state: S<'_>) {
    if let Some(c) = state.install.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        c.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Remove an engine that PDF Studio installed (folders carrying its marker file only).
#[tauri::command]
pub async fn remove_engine(state: S<'_>, engine: String) -> AppResult<()> {
    if state.install.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return Err(AppError::new("INVALID_INPUT", "errors.installRunning"));
    }
    let st = state.inner().clone();
    blocking(move || {
        let (ctx, dir) = scratch_ctx(&st)?;
        let r = pdf_engine::install::remove(&engine, &programs_dir()?, &ctx);
        let _ = std::fs::remove_dir_all(dir);
        st.rediscover_engines();
        Ok(r?)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAvailability {
    pub id: String,
    pub available: bool,
    pub reason_key: Option<String>,
}

#[tauri::command]
pub fn tool_availability(state: S<'_>) -> Vec<ToolAvailability> {
    crate::availability::compute(&state.engines())
}

#[tauri::command]
pub async fn choose_engine_path(app: AppHandle, state: S<'_>, engine: String) -> AppResult<bool> {
    if engine != "tesseract" && engine != "libreoffice" {
        return Err(AppError::new("INVALID_INPUT", "errors.invalidInput"));
    }
    let expected = if engine == "tesseract" { "tesseract.exe" } else { "soffice.com" };
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().add_filter(expected, &["exe", "com"]).pick_file(move |r| {
        let _ = tx.send(r.and_then(|p| p.into_path().ok()));
    });
    let Some(path) = rx.await.map_err(AppError::internal)? else { return Ok(false) };
    if !path.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(expected)).unwrap_or(false) {
        return Err(AppError::new("INVALID_INPUT", "errors.wrongEngineFile").with_detail(expected));
    }
    let mut s = state.settings();
    if engine == "tesseract" {
        s.tesseract_path = Some(path.to_string_lossy().into_owned());
    } else {
        s.libreoffice_path = Some(path.to_string_lossy().into_owned());
    }
    storage::save_settings(&state.db.lock().unwrap_or_else(|e| e.into_inner()), &s)?;
    state.set_settings(s);
    state.rediscover_engines();
    Ok(true)
}

#[tauri::command]
pub fn get_settings(state: S<'_>) -> Settings {
    state.settings()
}

#[tauri::command]
pub fn update_settings(state: S<'_>, settings: Settings) -> AppResult<Settings> {
    let mut s = settings;
    // paths are only set through native dialogs
    let cur = state.settings();
    s.tesseract_path = cur.tesseract_path;
    s.libreoffice_path = cur.libreoffice_path;
    s.default_output_folder = cur.default_output_folder;
    s.validate();
    storage::save_settings(&state.db.lock().unwrap_or_else(|e| e.into_inner()), &s)?;
    state.set_settings(s.clone());
    Ok(s)
}

#[tauri::command]
pub async fn choose_default_output_folder(app: AppHandle, state: S<'_>, clear: bool) -> AppResult<Settings> {
    let mut s = state.settings();
    if clear {
        s.default_output_folder = None;
    } else {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog().file().pick_folder(move |r| {
            let _ = tx.send(r.and_then(|p| p.into_path().ok()));
        });
        match rx.await.map_err(AppError::internal)? {
            Some(p) => s.default_output_folder = Some(p.to_string_lossy().into_owned()),
            None => return Ok(s),
        }
    }
    storage::save_settings(&state.db.lock().unwrap_or_else(|e| e.into_inner()), &s)?;
    state.set_settings(s.clone());
    Ok(s)
}

#[tauri::command]
pub fn clear_cache(state: S<'_>) -> AppResult<u64> {
    let mut removed = 0;
    for dir in [&state.paths.cache] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let r = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                if r.is_ok() {
                    removed += 1;
                }
            }
        }
    }
    Ok(removed)
}

#[tauri::command]
pub fn list_history(state: S<'_>) -> AppResult<Vec<HistoryEntry>> {
    storage::list_history(&state.db.lock().unwrap_or_else(|e| e.into_inner()), 500)
}

#[tauri::command]
pub fn clear_history(state: S<'_>) -> AppResult<()> {
    storage::clear_history(&state.db.lock().unwrap_or_else(|e| e.into_inner()))
}

#[tauri::command]
pub fn open_history_output(app: AppHandle, state: S<'_>, job_id: String, index: usize, reveal: bool) -> AppResult<()> {
    let p = storage::history_output_path(&state.db.lock().unwrap_or_else(|e| e.into_inner()), &job_id, index)?
        .ok_or_else(|| AppError::new("FILE_NOT_FOUND", "errors.fileNotFound"))?;
    let p = PathBuf::from(p);
    if !p.is_file() {
        return Err(AppError::new("FILE_NOT_FOUND", "errors.fileNotFound"));
    }
    if reveal {
        app.opener().reveal_item_in_dir(&p).map_err(AppError::internal)
    } else {
        app.opener().open_path(p.to_string_lossy(), None::<&str>).map_err(AppError::internal)
    }
}

#[tauri::command]
pub fn list_recent_files(state: S<'_>) -> AppResult<Vec<RecentFile>> {
    let rows = storage::list_recent(&state.db.lock().unwrap_or_else(|e| e.into_inner()))?;
    Ok(rows
        .into_iter()
        .enumerate()
        .map(|(i, (p, t))| {
            let path = PathBuf::from(&p);
            RecentFile {
                index: i,
                name: display_name(&path),
                folder: path.parent().map(display_name).unwrap_or_default(),
                exists: path.is_file(),
                last_opened_at: t,
            }
        })
        .collect())
}

/// Re-open a recent file: an explicit user action re-creates the read grant.
#[tauri::command]
pub fn open_recent_file(state: S<'_>, index: usize) -> AppResult<FileRef> {
    let rows = storage::list_recent(&state.db.lock().unwrap_or_else(|e| e.into_inner()))?;
    let (p, _) = rows.get(index).ok_or_else(|| AppError::new("FILE_NOT_FOUND", "errors.fileNotFound"))?;
    state.grants.lock().unwrap_or_else(|e| e.into_inner()).grant_read(&PathBuf::from(p))
}

#[tauri::command]
pub fn clear_recent_files(state: S<'_>) -> AppResult<()> {
    storage::clear_recent(&state.db.lock().unwrap_or_else(|e| e.into_inner()))
}

#[tauri::command]
pub fn list_favorites(state: S<'_>) -> AppResult<Vec<String>> {
    storage::list_favorites(&state.db.lock().unwrap_or_else(|e| e.into_inner()))
}

#[tauri::command]
pub fn set_favorites(state: S<'_>, ids: Vec<String>) -> AppResult<Vec<String>> {
    let db = state.db.lock().unwrap_or_else(|e| e.into_inner());
    storage::set_favorites(&db, &ids)?;
    storage::list_favorites(&db)
}

/// Open an external link from a PDF after the user confirmed it in the UI.
/// Only http(s) and mailto URLs are accepted; file:, javascript:, custom schemes and
/// anything with control characters are rejected.
#[tauri::command]
pub fn open_external_url(app: AppHandle, url: String) -> AppResult<()> {
    if !is_safe_external_url(&url) {
        return Err(AppError::new("INVALID_INPUT", "errors.invalidInput"));
    }
    app.opener().open_url(url, None::<&str>).map_err(AppError::internal)
}

pub fn is_safe_external_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    url.len() <= 2048
        && !url.chars().any(|c| c.is_control() || c == ' ')
        && (lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub data_location: String,
}

#[tauri::command]
pub fn get_app_info(app: AppHandle, state: S<'_>) -> AppInfo {
    AppInfo {
        name: app.package_info().name.clone(),
        version: app.package_info().version.to_string(),
        platform: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        data_location: state.paths.data.display().to_string(),
    }
}

pub fn app_handle_state(app: &AppHandle) -> Arc<AppState> {
    app.state::<Arc<AppState>>().inner().clone()
}

#[cfg(test)]
mod tests {
    #[test]
    fn external_url_allowlist() {
        assert!(super::is_safe_external_url("https://example.org/a?b=c"));
        assert!(super::is_safe_external_url("mailto:someone@example.org"));
        assert!(!super::is_safe_external_url("file:///C:/Windows/system32/calc.exe"));
        assert!(!super::is_safe_external_url("javascript:alert(1)"));
        assert!(!super::is_safe_external_url("ms-settings:"));
        assert!(!super::is_safe_external_url("https://a b"));
    }
}
