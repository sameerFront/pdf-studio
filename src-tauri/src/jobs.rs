//! Job manager: typed requests (one tagged variant per tool), bounded concurrency,
//! cancellation, real progress, staging, verification and commit.
//!
//! State machine: created -> validating -> queued -> running -> verifying -> committing
//! -> completed; failed / cancelled are reachable from any state before commit. Events
//! carry a monotonically increasing sequence; `get_job` returns the latest snapshot so a
//! UI that missed events can recover.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tauri::ipc::Channel;
use tokio::sync::Semaphore;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobStatus {
    Created,
    Validating,
    Queued,
    Running,
    Verifying,
    Committing,
    Completed,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(self, JobStatus::Completed | JobStatus::Failed | JobStatus::Cancelled)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    pub index: usize,
    pub name: String,
    pub size_bytes: u64,
    pub folder_hint: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobEvent {
    pub job_id: String,
    pub tool: String,
    pub sequence: u64,
    pub status: JobStatus,
    /// 0..1 from real processed units, or null when indeterminate.
    pub progress: Option<f64>,
    pub message_key: String,
    pub completed_units: Option<u64>,
    pub total_units: Option<u64>,
    pub outputs: Vec<OutputInfo>,
    pub warnings: Vec<String>,
    pub error: Option<AppError>,
    pub report: Option<serde_json::Value>,
    pub retryable: bool,
}

struct JobRecord {
    event: JobEvent,
    cancel: Arc<AtomicBool>,
    output_paths: Vec<PathBuf>,
    channel: Option<Channel<JobEvent>>,
    /// Request JSON with all password fields removed, for retry.
    sanitized_request: serde_json::Value,
}

pub struct JobManager {
    jobs: Mutex<HashMap<String, JobRecord>>,
    semaphore: Arc<Semaphore>,
}

impl JobManager {
    pub fn new(concurrency: u32) -> Self {
        JobManager { jobs: Mutex::new(HashMap::new()), semaphore: Arc::new(Semaphore::new(concurrency.clamp(1, 4) as usize)) }
    }

    pub fn semaphore(&self) -> Arc<Semaphore> {
        self.semaphore.clone()
    }

    pub fn create(
        &self,
        tool: &str,
        channel: Option<Channel<JobEvent>>,
        sanitized_request: serde_json::Value,
    ) -> (String, Arc<AtomicBool>) {
        let id = uuid::Uuid::new_v4().to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let event = JobEvent {
            job_id: id.clone(),
            tool: tool.to_string(),
            sequence: 0,
            status: JobStatus::Created,
            progress: None,
            message_key: "jobs.created".into(),
            completed_units: None,
            total_units: None,
            outputs: vec![],
            warnings: vec![],
            error: None,
            report: None,
            retryable: false,
        };
        let rec = JobRecord { event, cancel: cancel.clone(), output_paths: vec![], channel, sanitized_request };
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        // keep memory bounded: drop the oldest terminal jobs beyond 200
        if jobs.len() > 200 {
            let mut terminal: Vec<(String, u64)> =
                jobs.iter().filter(|(_, r)| r.event.status.is_terminal()).map(|(k, r)| (k.clone(), r.event.sequence)).collect();
            terminal.sort_by_key(|t| t.1);
            for (k, _) in terminal.into_iter().take(50) {
                jobs.remove(&k);
            }
        }
        jobs.insert(id.clone(), rec);
        (id, cancel)
    }

    /// Update the snapshot and push the event to the subscriber. Terminal states are final.
    pub fn update(&self, id: &str, f: impl FnOnce(&mut JobEvent)) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(rec) = jobs.get_mut(id) {
            if rec.event.status.is_terminal() {
                return;
            }
            f(&mut rec.event);
            rec.event.sequence += 1;
            if let Some(ch) = &rec.channel {
                let _ = ch.send(rec.event.clone());
            }
        }
    }

    pub fn set_status(&self, id: &str, status: JobStatus, key: &str) {
        self.update(id, |e| {
            e.status = status;
            e.message_key = key.into();
        });
    }

    pub fn progress(&self, id: &str, done: u64, total: u64) {
        self.update(id, |e| {
            e.completed_units = Some(done);
            e.total_units = Some(total);
            // never report 100% before verification + commit
            e.progress = if total > 0 { Some(((done as f64 / total as f64) * 0.95).min(0.95)) } else { None };
        });
    }

    pub fn set_outputs(&self, id: &str, paths: Vec<PathBuf>) {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(rec) = jobs.get_mut(id) {
            rec.output_paths = paths;
        }
    }

    pub fn snapshot(&self, id: &str) -> AppResult<JobEvent> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.get(id).map(|r| r.event.clone()).ok_or_else(|| AppError::new("INVALID_INPUT", "errors.unknownJob"))
    }

    pub fn list(&self) -> Vec<JobEvent> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<JobEvent> = jobs.values().map(|r| r.event.clone()).collect();
        v.sort_by(|a, b| a.job_id.cmp(&b.job_id));
        v
    }

    pub fn cancel(&self, id: &str) -> AppResult<()> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let rec = jobs.get(id).ok_or_else(|| AppError::new("INVALID_INPUT", "errors.unknownJob"))?;
        if !rec.event.status.is_terminal() {
            rec.cancel.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    pub fn output_path(&self, id: &str, index: usize) -> AppResult<PathBuf> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let rec = jobs.get(id).ok_or_else(|| AppError::new("INVALID_INPUT", "errors.unknownJob"))?;
        if rec.event.status != JobStatus::Completed {
            return Err(AppError::new("INVALID_INPUT", "errors.jobNotCompleted"));
        }
        rec.output_paths.get(index).cloned().ok_or_else(|| AppError::new("INVALID_INPUT", "errors.unknownOutput"))
    }

    pub fn sanitized_request(&self, id: &str) -> AppResult<serde_json::Value> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.get(id).map(|r| r.sanitized_request.clone()).ok_or_else(|| AppError::new("INVALID_INPUT", "errors.unknownJob"))
    }

    pub fn finish_ok(&self, id: &str, outputs: Vec<OutputInfo>, warnings: Vec<String>, report: Option<serde_json::Value>) {
        self.update(id, |e| {
            e.status = JobStatus::Completed;
            e.message_key = "jobs.completed".into();
            e.progress = Some(1.0);
            e.outputs = outputs;
            e.warnings = warnings;
            e.report = report;
        });
    }

    pub fn finish_err(&self, id: &str, err: AppError, committed: Vec<OutputInfo>) {
        self.update(id, |e| {
            if err.code == "CANCELLED" {
                e.status = JobStatus::Cancelled;
                e.message_key = "jobs.cancelled".into();
            } else {
                e.status = JobStatus::Failed;
                e.message_key = err.message_key.clone();
            }
            e.retryable = err.code != "CANCELLED";
            e.outputs = committed;
            e.error = Some(err);
        });
    }
}

/// Remove every "password"-like field from a JSON request (for retry snapshots).
pub fn sanitize(v: &serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Object(m) => serde_json::Value::Object(
            m.iter().filter(|(k, _)| !k.to_ascii_lowercase().contains("password")).map(|(k, v)| (k.clone(), sanitize(v))).collect(),
        ),
        serde_json::Value::Array(a) => serde_json::Value::Array(a.iter().map(sanitize).collect()),
        other => other.clone(),
    }
}

pub struct Timer(Instant);
impl Timer {
    pub fn start() -> Self {
        Timer(Instant::now())
    }
    pub fn ms(&self) -> i64 {
        self.0.elapsed().as_millis() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_machine_and_sequence() {
        let m = JobManager::new(2);
        let (id, cancel) = m.create("merge-pdf", None, serde_json::json!({}));
        m.set_status(&id, JobStatus::Queued, "jobs.queued");
        m.progress(&id, 1, 2);
        let s = m.snapshot(&id).unwrap();
        assert_eq!(s.sequence, 2);
        assert!(s.progress.unwrap() < 0.96, "never 100% before commit");
        m.cancel(&id).unwrap();
        assert!(cancel.load(Ordering::SeqCst));
        m.finish_err(&id, AppError::new("CANCELLED", "errors.cancelled"), vec![]);
        assert_eq!(m.snapshot(&id).unwrap().status, JobStatus::Cancelled);
        // terminal states are final
        m.finish_ok(&id, vec![], vec![], None);
        assert_eq!(m.snapshot(&id).unwrap().status, JobStatus::Cancelled);
        assert!(m.output_path(&id, 0).is_err());
    }

    #[test]
    fn sanitizes_passwords() {
        let v = serde_json::json!({"tool":"protect-pdf","userPassword":"x","input":{"fileId":"a","password":"y"},"inputs":[{"password":"z","fileId":"b"}]});
        let s = sanitize(&v).to_string();
        assert!(!s.contains("\"x\"") && !s.contains("\"y\"") && !s.contains("\"z\""), "{s}");
        assert!(s.contains("fileId"));
    }
}
