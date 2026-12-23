//! Desktop E2E test adapter — compiled ONLY with `--features e2e` (never in release
//! builds; `scripts/build-windows.ps1` and `tauri build` do not enable it).
//!
//! It replaces the native file dialogs (which WebDriver cannot drive) with a fixture-
//! scoped equivalent: files can only come from the directory named by the
//! `PDFSTUDIO_E2E_FIXTURES` environment variable, by plain file name (no separators,
//! no `..`). Input files are delivered through the same `files-dropped` event as a real
//! native drop; outputs are queued for the next save/folder dialog call.

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};

use crate::error::{AppError, AppResult};

static NEXT_OUTPUT: Mutex<Option<PathBuf>> = Mutex::new(None);
static NEXT_FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
static NEXT_INPUT: Mutex<Option<PathBuf>> = Mutex::new(None);

fn fixture_dir() -> AppResult<PathBuf> {
    let d = std::env::var_os("PDFSTUDIO_E2E_FIXTURES")
        .map(PathBuf::from)
        .ok_or_else(|| AppError::new("FILE_ACCESS_DENIED", "errors.accessDenied"))?;
    if !d.is_absolute() || !d.is_dir() {
        return Err(AppError::new("FILE_ACCESS_DENIED", "errors.accessDenied"));
    }
    Ok(d)
}

fn plain(name: &str) -> AppResult<&str> {
    if name.is_empty() || name.contains(['/', '\\', ':']) || name.contains("..") {
        return Err(AppError::new("FILE_ACCESS_DENIED", "errors.accessDenied"));
    }
    Ok(name)
}

/// Simulate a native drop of fixture files (same event and grants as a real drop).
#[tauri::command]
pub fn e2e_drop_files(app: AppHandle, names: Vec<String>) -> AppResult<usize> {
    let dir = fixture_dir()?;
    let paths: Vec<PathBuf> = names.iter().map(|n| plain(n).map(|n| dir.join(n))).collect::<AppResult<_>>()?;
    let st = crate::commands::app_handle_state(&app);
    let refs = crate::commands::grant_paths(&st, &paths)?;
    let n = refs.len();
    if let Some(w) = app.get_webview_window("main") {
        w.emit("files-dropped", refs).map_err(AppError::internal)?;
    }
    Ok(n)
}

/// Queue the path returned by the next save-file dialog (inside the fixture dir).
#[tauri::command]
pub fn e2e_next_output(name: String) -> AppResult<()> {
    let p = fixture_dir()?.join(plain(&name)?);
    *NEXT_OUTPUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    Ok(())
}

/// Queue the folder returned by the next folder dialog (a sub-folder of the fixture dir).
#[tauri::command]
pub fn e2e_next_folder(name: String) -> AppResult<()> {
    let p = fixture_dir()?.join(plain(&name)?);
    std::fs::create_dir_all(&p)?;
    *NEXT_FOLDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    Ok(())
}

/// Queue the file returned by the next open-file dialog (inside the fixture dir).
#[tauri::command]
pub fn e2e_next_input(name: String) -> AppResult<()> {
    let p = fixture_dir()?.join(plain(&name)?);
    *NEXT_INPUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
    Ok(())
}

pub fn take_input() -> Option<PathBuf> {
    NEXT_INPUT.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn take_output(_suggested: &str) -> Option<PathBuf> {
    NEXT_OUTPUT.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn take_folder() -> Option<PathBuf> {
    NEXT_FOLDER.lock().unwrap_or_else(|e| e.into_inner()).take()
}
