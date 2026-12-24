//! Signed app updates. The app asks GitHub for the newest release only after the user
//! agreed (or pressed "Check now"), and installs only when the user confirms. The updater
//! rejects any download that is not signed with the project's key.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};
use tokio::sync::Notify;

use crate::error::{AppError, AppResult};
use crate::state::AppState;

#[derive(Default)]
pub struct Updates {
    /// Release found by the last check: only this one can be installed.
    found: Mutex<Option<Update>>,
    /// Wakes the running download to cancel it (at most one at a time).
    running: Mutex<Option<Arc<Notify>>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn key_for(e: &UpdaterError) -> (&'static str, &'static str) {
    match e {
        UpdaterError::Minisign(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion => ("UPDATE_SIGNATURE", "errors.updateSignature"),
        UpdaterError::Reqwest(_) | UpdaterError::Network(_) | UpdaterError::ReleaseNotFound => ("UPDATE_NETWORK", "errors.updateNetwork"),
        _ => ("UPDATE_FAILED", "errors.updateFailed"),
    }
}

fn update_error(e: UpdaterError) -> AppError {
    let (code, key) = key_for(&e);
    tracing::warn!(code, "update failed: {e}");
    AppError::new(code, key)
}

/// Work that an installation would interrupt.
fn ensure_idle(state: &AppState) -> AppResult<()> {
    let busy = state.jobs.list().iter().any(|j| !j.status.is_terminal()) || lock(&state.install).is_some();
    if busy {
        return Err(AppError::new("UPDATE_BUSY", "errors.updateBusy"));
    }
    Ok(())
}

#[tauri::command]
pub async fn check_update(app: AppHandle, updates: State<'_, Updates>) -> AppResult<Option<UpdateInfo>> {
    let found = app
        .updater_builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(update_error)?
        .check()
        .await
        .map_err(update_error)?;
    let info = found.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current_version: u.current_version.clone(),
        notes: u.body.clone().unwrap_or_default().chars().take(4000).collect(),
    });
    *lock(&updates.found) = found;
    Ok(info)
}

/// Download, verify and start the installer of the release found by `check_update`. On
/// success the app exits and the installer starts the new version.
#[tauri::command]
pub async fn install_update(
    state: State<'_, Arc<AppState>>,
    updates: State<'_, Updates>,
    on_event: Channel<UpdateProgress>,
) -> AppResult<()> {
    ensure_idle(&state)?;
    let Some(mut update) = lock(&updates.found).clone() else {
        return Err(AppError::new("INVALID_INPUT", "errors.invalidInput"));
    };
    update.timeout = Some(std::time::Duration::from_secs(1800)); // the check's short limit does not fit a download
    let cancel = Arc::new(Notify::new());
    {
        let mut slot = lock(&updates.running);
        if slot.is_some() {
            return Err(AppError::new("UPDATE_BUSY", "errors.updateBusy"));
        }
        *slot = Some(cancel.clone());
    }
    let mut done = 0u64;
    let download = update.download(
        |chunk, total| {
            done += chunk as u64;
            let _ = on_event.send(UpdateProgress { phase: "download", done, total: total.unwrap_or(0) });
        },
        || (),
    );
    let result = tokio::select! {
        r = download => r.map_err(update_error),
        _ = cancel.notified() => Err(AppError::new("CANCELLED", "errors.cancelled")),
    };
    *lock(&updates.running) = None;
    let bytes = result?;
    ensure_idle(&state)?; // a job may have started meanwhile
    let _ = on_event.send(UpdateProgress { phase: "install", done: 0, total: 0 });
    update.install(bytes).map_err(update_error)
}

#[tauri::command]
pub fn cancel_update(updates: State<'_, Updates>) {
    if let Some(c) = lock(&updates.running).as_ref() {
        c.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_problems_are_reported_as_such() {
        let e = UpdaterError::SignedVersionMismatch { signed: "0.5.0".into(), announced: "9.9.9".into() };
        assert_eq!(key_for(&e).0, "UPDATE_SIGNATURE");
        assert_eq!(key_for(&UpdaterError::MissingSignedVersion).0, "UPDATE_SIGNATURE");
        assert_eq!(key_for(&UpdaterError::ReleaseNotFound).0, "UPDATE_NETWORK");
    }

    /// The shipped configuration must stay signed, HTTPS-only and bound to the version.
    #[test]
    fn updater_configuration_is_strict() {
        let c: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let u = &c["plugins"]["updater"];
        assert!(u["pubkey"].as_str().unwrap().len() > 80);
        assert_eq!(u["requireSignedVersion"], true);
        assert!(u["endpoints"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e.as_str().unwrap().starts_with("https://github.com/sameerFront/pdf-studio/")));
        assert!(u.as_object().unwrap().keys().all(|k| !k.starts_with("dangerous")));
    }
}
