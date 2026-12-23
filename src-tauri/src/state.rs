use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use pdf_engine::engines::EngineSet;
use rusqlite::Connection;

use crate::grants::Grants;
use crate::jobs::JobManager;
use crate::storage::{self, Settings};

pub struct AppPaths {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub jobs: PathBuf,
    pub resources: PathBuf,
}

pub struct AppState {
    pub grants: Mutex<Grants>,
    pub jobs: JobManager,
    engines: RwLock<EngineSet>,
    pub db: Mutex<Connection>,
    settings: RwLock<Settings>,
    pub paths: AppPaths,
    /// Cancel flag of the engine installation in progress (at most one at a time).
    pub install: Mutex<Option<Arc<AtomicBool>>>,
}

impl AppState {
    pub fn new(paths: AppPaths) -> Result<Self, crate::error::AppError> {
        std::fs::create_dir_all(paths.data.join("database"))?;
        std::fs::create_dir_all(&paths.jobs)?;
        std::fs::create_dir_all(&paths.cache)?;
        let db = storage::open(&paths.data.join("database").join("app.db"))?;
        let _ = storage::mark_interrupted(&db);
        let settings = storage::load_settings(&db)?;
        // Clean staging folders of previous runs (owned by us: only direct children of jobs/).
        if let Ok(rd) = std::fs::read_dir(&paths.jobs) {
            for e in rd.flatten() {
                if e.file_type().map(|t| t.is_dir() && !t.is_symlink()).unwrap_or(false) {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        let engines = EngineSet::discover(
            &paths.resources,
            settings.tesseract_path.clone().map(PathBuf::from),
            settings.libreoffice_path.clone().map(PathBuf::from),
        );
        if let Some(p) = &engines.pdfium_dll {
            if let Err(e) = pdf_engine::pdfium::init(p) {
                tracing::warn!("pdfium unavailable: {}", e.code());
            }
        }
        Ok(AppState {
            grants: Mutex::new(Grants::default()),
            jobs: JobManager::new(settings.concurrency),
            engines: RwLock::new(engines),
            db: Mutex::new(db),
            settings: RwLock::new(settings),
            paths,
            install: Mutex::new(None),
        })
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_settings(&self, s: Settings) {
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = s;
    }

    pub fn engines(&self) -> EngineSet {
        self.engines.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn rediscover_engines(&self) {
        let s = self.settings();
        let set = EngineSet::discover(&self.paths.resources, s.tesseract_path.map(PathBuf::from), s.libreoffice_path.map(PathBuf::from));
        *self.engines.write().unwrap_or_else(|e| e.into_inner()) = set;
    }

    /// Local date (YYYY-MM-DD) for header/footer {date}, computed from the OS clock.
    pub fn today(&self) -> String {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let offset = local_offset_seconds();
        civil_date((secs + offset).div_euclid(86_400))
    }
}

#[cfg(windows)]
fn local_offset_seconds() -> i64 {
    #[repr(C)]
    struct TimeZoneInfo {
        bias: i32,
        _rest: [u8; 168],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(tz: *mut TimeZoneInfo) -> u32;
    }
    let mut tz = TimeZoneInfo { bias: 0, _rest: [0; 168] };
    // SAFETY: the buffer is at least sizeof(TIME_ZONE_INFORMATION) (172 bytes).
    let r = unsafe { GetTimeZoneInformation(&mut tz) };
    if r == u32::MAX {
        0
    } else {
        // Bias is minutes to add to local time to get UTC (DST bias ignored: date only).
        -(tz.bias as i64) * 60
    }
}

#[cfg(not(windows))]
fn local_offset_seconds() -> i64 {
    0
}

/// Days since 1970-01-01 to YYYY-MM-DD (Howard Hinnant's civil_from_days).
pub fn civil_date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    #[test]
    fn civil_dates() {
        assert_eq!(super::civil_date(0), "1970-01-01");
        assert_eq!(super::civil_date(20_785), "2026-11-28");
    }
}
