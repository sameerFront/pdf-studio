//! Safe output commit: verified staging files are moved next to the destination under a
//! temporary name and then committed without clobbering (hard link = atomic no-replace on
//! NTFS), unless the user explicitly confirmed replacement in the save dialog. An existing
//! destination is never removed before the validated replacement is in place.

use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

fn temp_beside(dest: &Path) -> PathBuf {
    let name = dest.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    dest.with_file_name(format!(".{name}.pdfstudio-{}.tmp", uuid::Uuid::new_v4().simple()))
}

/// Move `staged` into the destination directory as a temporary file (copy when the
/// staging area is on another volume).
fn stage_beside(staged: &Path, dest: &Path) -> AppResult<PathBuf> {
    let tmp = temp_beside(dest);
    if std::fs::rename(staged, &tmp).is_err() {
        std::fs::copy(staged, &tmp).map_err(map_io)?;
        let _ = std::fs::remove_file(staged);
    }
    Ok(tmp)
}

fn map_io(e: std::io::Error) -> AppError {
    match e.kind() {
        std::io::ErrorKind::StorageFull => AppError::new("DISK_FULL", "errors.diskFull"),
        std::io::ErrorKind::PermissionDenied => AppError::new("FILE_ACCESS_DENIED", "errors.accessDenied"),
        _ => AppError::internal(e),
    }
}

/// Commit to an exact path. With `overwrite == false`, fails with OUTPUT_EXISTS if the
/// destination exists (checked atomically where the filesystem supports hard links).
pub fn commit_exact(staged: &Path, dest: &Path, overwrite: bool) -> AppResult<PathBuf> {
    if !overwrite && dest.exists() {
        return Err(AppError::new("OUTPUT_EXISTS", "errors.outputExists"));
    }
    let tmp = stage_beside(staged, dest)?;
    let result = if overwrite {
        // MoveFileEx(REPLACE_EXISTING): the old file is replaced only once the new one is
        // complete; there is no window without a file at `dest`.
        std::fs::rename(&tmp, dest).map_err(map_io)
    } else {
        match std::fs::hard_link(&tmp, dest) {
            Ok(()) => {
                let _ = std::fs::remove_file(&tmp);
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(AppError::new("OUTPUT_EXISTS", "errors.outputExists")),
            Err(_) => {
                // Filesystems without hard links (FAT/exFAT): best-effort no-clobber.
                if dest.exists() {
                    Err(AppError::new("OUTPUT_EXISTS", "errors.outputExists"))
                } else {
                    std::fs::rename(&tmp, dest).map_err(map_io)
                }
            }
        }
    };
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map(|_| dest.to_path_buf())
}

/// Commit choosing a free name ("name (1).ext") when the destination exists.
pub fn commit_rename(staged: &Path, dest: &Path) -> AppResult<PathBuf> {
    let stem = dest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
    let ext = dest.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    // Keep the staged file in place until a name is free.
    let mut candidate = dest.to_path_buf();
    for i in 1..10_000 {
        if !candidate.exists() {
            let copy = staged.with_extension(format!("try{i}"));
            std::fs::copy(staged, &copy).map_err(map_io)?;
            match commit_exact(&copy, &candidate, false) {
                Ok(p) => {
                    let _ = std::fs::remove_file(staged);
                    return Ok(p);
                }
                Err(e) if e.code == "OUTPUT_EXISTS" => {
                    let _ = std::fs::remove_file(&copy);
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&copy);
                    return Err(e);
                }
            }
        }
        candidate = dest.with_file_name(format!("{stem} ({i}){ext}"));
    }
    Err(AppError::new("OUTPUT_EXISTS", "errors.outputExists"))
}

/// Sanitize a file name proposed from an input name.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let cleaned = cleaned.trim().trim_end_matches('.').to_string();
    let upper = cleaned.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    let cleaned = if reserved.contains(&upper.as_str()) { format!("_{cleaned}") } else { cleaned };
    let mut out: String = cleaned.chars().take(150).collect();
    if out.is_empty() {
        out = "output".into();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_clobber_and_rename() {
        let d = tempfile::tempdir().unwrap();
        let staged = d.path().join("s1");
        std::fs::write(&staged, b"new").unwrap();
        let dest = d.path().join("out.pdf");
        std::fs::write(&dest, b"old").unwrap();
        assert_eq!(commit_exact(&staged, &dest, false).unwrap_err().code, "OUTPUT_EXISTS");
        assert_eq!(std::fs::read(&dest).unwrap(), b"old", "existing file untouched");
        assert!(staged.exists(), "staging kept on refusal");
        let p = commit_rename(&staged, &dest).unwrap();
        assert_eq!(p.file_name().unwrap().to_string_lossy(), "out (1).pdf");
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        assert!(!staged.exists());
        // explicit overwrite
        let s2 = d.path().join("s2");
        std::fs::write(&s2, b"newer").unwrap();
        commit_exact(&s2, &dest, true).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"newer");
        // no stray temp files
        let leftovers: Vec<_> =
            std::fs::read_dir(d.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(safe_file_name("a/b:c*?.pdf"), "a_b_c__.pdf");
        assert_eq!(safe_file_name("CON.pdf"), "_CON.pdf");
        assert_eq!(safe_file_name("   "), "output");
        assert_eq!(safe_file_name("تقرير.pdf"), "تقرير.pdf");
    }
}
