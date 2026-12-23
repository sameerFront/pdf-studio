//! File grants. The webview never sends paths: native dialogs and the native drop handler
//! (trusted, Rust-side) create grants and return opaque IDs. Read and output grants are
//! separate kinds; a grant never implies access to its parent directory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GrantKind {
    /// A file the user chose to read.
    Read,
    /// An output file the user chose in a save dialog.
    OutputFile,
    /// An output folder the user chose (multi-file results).
    OutputFolder,
}

#[derive(Debug, Clone)]
pub struct Grant {
    pub id: String,
    pub kind: GrantKind,
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// For OutputFile: the user confirmed replacement in the native save dialog.
    pub overwrite_confirmed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRef {
    pub id: String,
    pub display_name: String,
    pub size_bytes: u64,
    pub extension: String,
    pub kind: GrantKind,
    /// Parent folder name only (never the full path) for display.
    pub folder_hint: String,
}

#[derive(Default)]
pub struct Grants {
    map: HashMap<String, Grant>,
}

pub fn display_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

impl Grants {
    /// Create a read grant after validating the path is a regular file (not a directory,
    /// device or reparse-point escape) and recording its identity (size + mtime).
    pub fn grant_read(&mut self, path: &Path) -> AppResult<FileRef> {
        let canon = dunce_canonical(path)?;
        let meta = std::fs::metadata(&canon).map_err(|_| AppError::new("FILE_NOT_FOUND", "errors.fileNotFound"))?;
        if !meta.is_file() {
            return Err(AppError::new("INVALID_INPUT", "errors.notAFile"));
        }
        // Re-use an existing grant for the same file.
        if let Some(g) = self.map.values().find(|g| g.kind == GrantKind::Read && g.path == canon) {
            let g = g.clone();
            return Ok(self.file_ref(&g));
        }
        let g = Grant {
            id: uuid::Uuid::new_v4().to_string(),
            kind: GrantKind::Read,
            path: canon,
            size: meta.len(),
            modified: meta.modified().ok(),
            overwrite_confirmed: false,
        };
        let r = self.file_ref(&g);
        self.map.insert(g.id.clone(), g);
        Ok(r)
    }

    pub fn grant_output_file(&mut self, path: &Path) -> AppResult<FileRef> {
        if !path.is_absolute() {
            return Err(AppError::new("FILE_ACCESS_DENIED", "errors.accessDenied"));
        }
        let parent = path.parent().ok_or_else(|| AppError::new("FILE_ACCESS_DENIED", "errors.accessDenied"))?;
        let parent = dunce_canonical(parent)?;
        let path = parent.join(path.file_name().ok_or_else(|| AppError::new("INVALID_INPUT", "errors.invalidName"))?);
        let exists = path.exists();
        let g = Grant {
            id: uuid::Uuid::new_v4().to_string(),
            kind: GrantKind::OutputFile,
            overwrite_confirmed: exists, // the native save dialog asked for confirmation
            size: 0,
            modified: None,
            path,
        };
        let r = self.file_ref(&g);
        self.map.insert(g.id.clone(), g);
        Ok(r)
    }

    pub fn grant_output_folder(&mut self, path: &Path) -> AppResult<FileRef> {
        let canon = dunce_canonical(path)?;
        if !canon.is_dir() {
            return Err(AppError::new("INVALID_INPUT", "errors.notAFolder"));
        }
        let g = Grant {
            id: uuid::Uuid::new_v4().to_string(),
            kind: GrantKind::OutputFolder,
            path: canon,
            size: 0,
            modified: None,
            overwrite_confirmed: false,
        };
        let r = self.file_ref(&g);
        self.map.insert(g.id.clone(), g);
        Ok(r)
    }

    fn file_ref(&self, g: &Grant) -> FileRef {
        FileRef {
            id: g.id.clone(),
            display_name: display_name(&g.path),
            size_bytes: g.size,
            extension: g.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default(),
            kind: g.kind,
            folder_hint: g.path.parent().map(display_name).unwrap_or_default(),
        }
    }

    pub fn get(&self, id: &str, kind: GrantKind) -> AppResult<Grant> {
        match self.map.get(id) {
            Some(g) if g.kind == kind => Ok(g.clone()),
            Some(_) => Err(AppError::new("FILE_ACCESS_DENIED", "errors.wrongGrant")),
            None => Err(AppError::new("FILE_ACCESS_DENIED", "errors.grantExpired")),
        }
    }

    /// Resolve a read grant and verify the file has not changed since it was granted.
    pub fn resolve_read(&self, id: &str) -> AppResult<PathBuf> {
        let g = self.get(id, GrantKind::Read)?;
        let meta = std::fs::metadata(&g.path).map_err(|_| AppError::new("FILE_NOT_FOUND", "errors.fileNotFound"))?;
        if meta.len() != g.size || meta.modified().ok() != g.modified {
            return Err(AppError::new("FILE_CHANGED", "errors.fileChanged"));
        }
        Ok(g.path)
    }

    pub fn release(&mut self, id: &str) {
        self.map.remove(id);
    }

    pub fn refresh_read(&mut self, id: &str) -> AppResult<FileRef> {
        let g = self.get(id, GrantKind::Read)?;
        self.map.remove(id);
        let r = self.grant_read(&g.path)?;
        Ok(r)
    }
}

/// Canonicalize without the `\\?\` prefix where possible, resolving symlinks/junctions.
pub fn dunce_canonical(p: &Path) -> AppResult<PathBuf> {
    let c = std::fs::canonicalize(p).map_err(|_| AppError::new("FILE_NOT_FOUND", "errors.fileNotFound"))?;
    let s = c.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if !rest.starts_with("UNC\\") && rest.len() < 250 {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_grants_detect_changes_and_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.pdf");
        std::fs::write(&p, b"%PDF-1.7 test").unwrap();
        let mut g = Grants::default();
        let r = g.grant_read(&p).unwrap();
        assert_eq!(r.display_name, "a.pdf");
        assert!(g.resolve_read(&r.id).is_ok());
        // wrong kind
        assert_eq!(g.get(&r.id, GrantKind::OutputFile).unwrap_err().code, "FILE_ACCESS_DENIED");
        // unknown id
        assert_eq!(g.resolve_read("../../etc/passwd").unwrap_err().code, "FILE_ACCESS_DENIED");
        // change content -> FILE_CHANGED
        std::fs::write(&p, b"%PDF-1.7 changed content").unwrap();
        assert_eq!(g.resolve_read(&r.id).unwrap_err().code, "FILE_CHANGED");
        // directories are rejected
        assert!(g.grant_read(dir.path()).is_err());
        g.release(&r.id);
        assert!(g.resolve_read(&r.id).is_err());
    }

    #[test]
    fn output_grants() {
        let dir = tempfile::tempdir().unwrap();
        let mut g = Grants::default();
        let f = g.grant_output_file(&dir.path().join("out.pdf")).unwrap();
        assert!(!g.get(&f.id, GrantKind::OutputFile).unwrap().overwrite_confirmed);
        assert!(g.grant_output_file(Path::new("relative.pdf")).is_err());
        let d = g.grant_output_folder(dir.path()).unwrap();
        assert!(g.get(&d.id, GrantKind::OutputFolder).is_ok());
        assert!(g.get(&d.id, GrantKind::Read).is_err());
    }
}
