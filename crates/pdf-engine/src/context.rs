use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::error::{EngineError, Result};

/// Progress callback: (completed units, total units). Units are real processed items
/// (pages, files); operations that cannot measure progress never call it.
pub type ProgressFn = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// Per-job execution context: cancellation flag, progress sink and an owned staging
/// workspace directory that the caller deletes after the job finishes.
#[derive(Clone)]
pub struct JobContext {
    cancel: Arc<AtomicBool>,
    progress: Option<ProgressFn>,
    work_dir: PathBuf,
}

impl JobContext {
    pub fn new(work_dir: impl Into<PathBuf>) -> Self {
        Self { cancel: Arc::new(AtomicBool::new(false)), progress: None, work_dir: work_dir.into() }
    }

    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = cancel;
        self
    }

    pub fn with_progress(mut self, progress: ProgressFn) -> Self {
        self.progress = Some(progress);
        self
    }

    pub fn work_dir(&self) -> &Path {
        &self.work_dir
    }

    /// Unique path inside the job workspace.
    pub fn temp_path(&self, stem: &str, ext: &str) -> PathBuf {
        self.work_dir.join(format!("{stem}-{}.{ext}", uuid::Uuid::new_v4().simple()))
    }

    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn check_cancelled(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(EngineError::Cancelled)
        } else {
            Ok(())
        }
    }

    pub fn progress(&self, done: u64, total: u64) {
        if let Some(p) = &self.progress {
            p(done, total);
        }
    }
}
