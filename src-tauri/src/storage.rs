//! SQLite persistence: settings, favorites, opt-in history and recent files.
//! No document content, passwords or job option JSON is ever stored.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
    CREATE TABLE favorites (tool_id TEXT PRIMARY KEY, sort_order INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
    CREATE TABLE jobs (
        id TEXT PRIMARY KEY,
        tool_id TEXT NOT NULL,
        status TEXT NOT NULL CHECK (status IN ('created','validating','queued','running','verifying','committing','completed','failed','cancelled')),
        error_code TEXT,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        started_at TEXT,
        completed_at TEXT,
        duration_ms INTEGER
    );
    CREATE TABLE job_files (
        id INTEGER PRIMARY KEY,
        job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
        role TEXT NOT NULL CHECK (role IN ('input','output')),
        file_path TEXT NOT NULL,
        size_bytes INTEGER CHECK (size_bytes >= 0)
    );
    CREATE INDEX idx_job_files_job_id ON job_files(job_id);
    CREATE INDEX idx_jobs_created_at ON jobs(created_at);
    CREATE TABLE recent_files (file_path TEXT PRIMARY KEY, last_opened_at TEXT NOT NULL);
    CREATE TABLE engines (id TEXT PRIMARY KEY, version TEXT, installed_path TEXT, status TEXT NOT NULL, checked_at TEXT);
    "#,
];

pub fn open(path: &Path) -> AppResult<Connection> {
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

#[cfg(test)]
pub fn open_in_memory() -> AppResult<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> AppResult<()> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // Rollback journal (no WAL side files) keeps the data directory simple.
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(())
}

fn migrate(conn: &Connection) -> AppResult<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let v = i as i64 + 1;
        if v > version {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", v)?;
            tx.commit()?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub collision_policy: String,
    pub history_enabled: bool,
    pub recent_enabled: bool,
    pub concurrency: u32,
    pub ocr_languages: String,
    pub ocr_dpi: u32,
    pub default_output_folder: Option<String>,
    pub tesseract_path: Option<String>,
    pub libreoffice_path: Option<String>,
    pub reduced_motion: bool,
    /// Automatic update checks: "ask" until the user decides, then "on" or "off".
    pub update_check: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: "en".into(),
            theme: "system".into(),
            collision_policy: "rename".into(),
            history_enabled: false,
            recent_enabled: false,
            concurrency: 2,
            ocr_languages: "eng+ara".into(),
            ocr_dpi: 300,
            default_output_folder: None,
            tesseract_path: None,
            libreoffice_path: None,
            reduced_motion: false,
            update_check: "ask".into(),
        }
    }
}

impl Settings {
    pub fn validate(&mut self) {
        if !matches!(self.language.as_str(), "en" | "ar") {
            self.language = "en".into();
        }
        if !matches!(self.theme.as_str(), "light" | "dark" | "system" | "pink" | "blue") {
            self.theme = "system".into();
        }
        if !matches!(self.collision_policy.as_str(), "rename" | "ask") {
            self.collision_policy = "rename".into();
        }
        if !matches!(self.update_check.as_str(), "ask" | "on" | "off") {
            self.update_check = "ask".into();
        }
        self.concurrency = self.concurrency.clamp(1, 4);
        self.ocr_dpi = self.ocr_dpi.clamp(150, 600);
        if !self
            .ocr_languages
            .split('+')
            .all(|l| !l.is_empty() && l.len() <= 16 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        {
            self.ocr_languages = "eng".into();
        }
    }
}

pub fn load_settings(conn: &Connection) -> AppResult<Settings> {
    let v: Option<String> = conn.query_row("SELECT value_json FROM settings WHERE key = 'app'", [], |r| r.get(0)).optional()?;
    let mut s = v.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
    Settings::validate(&mut s);
    Ok(s)
}

pub fn save_settings(conn: &Connection, s: &Settings) -> AppResult<()> {
    let json = serde_json::to_string(s).map_err(crate::error::AppError::internal)?;
    conn.execute(
        "INSERT INTO settings(key, value_json, updated_at) VALUES('app', ?1, CURRENT_TIMESTAMP)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = CURRENT_TIMESTAMP",
        params![json],
    )?;
    Ok(())
}

pub fn list_favorites(conn: &Connection) -> AppResult<Vec<String>> {
    let mut st = conn.prepare("SELECT tool_id FROM favorites ORDER BY sort_order, created_at")?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn set_favorites(conn: &Connection, ids: &[String]) -> AppResult<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM favorites", [])?;
    for (i, id) in ids.iter().enumerate().take(100) {
        if id.len() <= 64 && id.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
            tx.execute("INSERT OR IGNORE INTO favorites(tool_id, sort_order) VALUES(?1, ?2)", params![id, i as i64])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub tool_id: String,
    pub status: String,
    pub error_code: Option<String>,
    pub created_at: String,
    pub duration_ms: Option<i64>,
    pub inputs: Vec<String>,
    pub outputs: Vec<HistoryFile>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryFile {
    pub name: String,
    pub exists: bool,
    pub size_bytes: Option<i64>,
}

#[allow(clippy::too_many_arguments)]
pub fn record_job(
    conn: &Connection,
    id: &str,
    tool: &str,
    status: &str,
    error_code: Option<&str>,
    duration_ms: i64,
    inputs: &[String],
    outputs: &[(String, u64)],
) -> AppResult<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO jobs(id, tool_id, status, error_code, completed_at, duration_ms) VALUES(?1, ?2, ?3, ?4, CURRENT_TIMESTAMP, ?5)",
        params![id, tool, status, error_code, duration_ms],
    )?;
    for p in inputs {
        tx.execute("INSERT INTO job_files(job_id, role, file_path) VALUES(?1, 'input', ?2)", params![id, p])?;
    }
    for (p, size) in outputs {
        tx.execute(
            "INSERT INTO job_files(job_id, role, file_path, size_bytes) VALUES(?1, 'output', ?2, ?3)",
            params![id, p, *size as i64],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn list_history(conn: &Connection, limit: u32) -> AppResult<Vec<HistoryEntry>> {
    let mut st = conn.prepare(
        "SELECT id, tool_id, status, error_code, created_at, duration_ms FROM jobs ORDER BY created_at DESC, rowid DESC LIMIT ?1",
    )?;
    let rows = st
        .query_map(params![limit.min(1000)], |r| {
            Ok(HistoryEntry {
                id: r.get(0)?,
                tool_id: r.get(1)?,
                status: r.get(2)?,
                error_code: r.get(3)?,
                created_at: r.get(4)?,
                duration_ms: r.get(5)?,
                inputs: vec![],
                outputs: vec![],
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for mut e in rows {
        let mut fs = conn.prepare("SELECT role, file_path, size_bytes FROM job_files WHERE job_id = ?1 ORDER BY id")?;
        let files = fs.query_map(params![e.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?)))?;
        for f in files {
            let (role, path, size) = f?;
            let p = std::path::Path::new(&path);
            let name = crate::grants::display_name(p);
            if role == "input" {
                e.inputs.push(name);
            } else {
                e.outputs.push(HistoryFile { name, exists: p.exists(), size_bytes: size });
            }
        }
        out.push(e);
    }
    Ok(out)
}

pub fn history_output_path(conn: &Connection, job_id: &str, index: usize) -> AppResult<Option<String>> {
    let mut st = conn.prepare("SELECT file_path FROM job_files WHERE job_id = ?1 AND role = 'output' ORDER BY id")?;
    let v = st.query_map(params![job_id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(v.get(index).cloned())
}

pub fn clear_history(conn: &Connection) -> AppResult<()> {
    conn.execute_batch("DELETE FROM job_files; DELETE FROM jobs;")?;
    Ok(())
}

pub fn add_recent(conn: &Connection, path: &str) -> AppResult<()> {
    conn.execute(
        "INSERT INTO recent_files(file_path, last_opened_at) VALUES(?1, CURRENT_TIMESTAMP) ON CONFLICT(file_path) DO UPDATE SET last_opened_at = CURRENT_TIMESTAMP",
        params![path],
    )?;
    conn.execute(
        "DELETE FROM recent_files WHERE file_path NOT IN (SELECT file_path FROM recent_files ORDER BY last_opened_at DESC LIMIT 30)",
        [],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentFile {
    pub index: usize,
    pub name: String,
    pub folder: String,
    pub exists: bool,
    pub last_opened_at: String,
}

pub fn list_recent(conn: &Connection) -> AppResult<Vec<(String, String)>> {
    let mut st = conn.prepare("SELECT file_path, last_opened_at FROM recent_files ORDER BY last_opened_at DESC LIMIT 30")?;
    let v = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(v)
}

pub fn clear_recent(conn: &Connection) -> AppResult<()> {
    conn.execute("DELETE FROM recent_files", [])?;
    Ok(())
}

/// On startup, mark interrupted non-terminal jobs as failed.
pub fn mark_interrupted(conn: &Connection) -> AppResult<usize> {
    Ok(conn.execute(
        "UPDATE jobs SET status = 'failed', error_code = 'INTERRUPTED' WHERE status NOT IN ('completed','failed','cancelled')",
        [],
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_settings_favorites_history() {
        let c = open_in_memory().unwrap();
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 1);
        let fk: i64 = c.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 1);
        let mut s = load_settings(&c).unwrap();
        assert_eq!(s, Settings::default());
        assert!(!s.history_enabled, "history is opt-in");
        s.language = "ar".into();
        s.concurrency = 99;
        s.validate();
        save_settings(&c, &s).unwrap();
        let s2 = load_settings(&c).unwrap();
        assert_eq!(s2.language, "ar");
        assert_eq!(s2.concurrency, 4);
        set_favorites(&c, &["merge-pdf".into(), "bad id; drop".into(), "split-pdf".into()]).unwrap();
        assert_eq!(list_favorites(&c).unwrap(), vec!["merge-pdf", "split-pdf"]);
        record_job(&c, "j1", "merge-pdf", "completed", None, 12, &["C:/a.pdf".into()], &[("C:/out.pdf".into(), 10)]).unwrap();
        let h = list_history(&c, 10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].outputs[0].name, "out.pdf");
        clear_history(&c).unwrap();
        assert!(list_history(&c, 10).unwrap().is_empty());
        let n: i64 = c.query_row("SELECT COUNT(*) FROM job_files", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        // migration is idempotent
        migrate(&c).unwrap();
    }

    #[test]
    fn invalid_ocr_languages_are_sanitized() {
        let mut s = Settings { ocr_languages: "eng; rm -rf".into(), ..Default::default() };
        s.validate();
        assert_eq!(s.ocr_languages, "eng");
    }
}
