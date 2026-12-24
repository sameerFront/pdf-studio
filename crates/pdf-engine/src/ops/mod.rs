//! Document operations, grouped by tool category.

use std::path::{Path, PathBuf};

pub mod compare;
pub mod convert;
pub mod forms;
pub mod html;
pub mod image_text;
pub mod info;
pub mod ocr;
mod ocr_arabic;
pub mod office;
pub mod optimize;
pub mod organize;
pub mod outline;
pub mod overlay;
pub mod pdfa;
pub mod reconstruct;
pub mod redact;
pub mod security;
pub mod signature;
pub mod textedit;

/// Result of an operation: produced staging files (with page counts where meaningful,
/// 0 for non-PDF outputs) and warnings that must be shown to the user.
#[derive(Debug, Clone, Default)]
pub struct OpOutput {
    pub files: Vec<(PathBuf, u32)>,
    pub warnings: Vec<String>,
}

impl OpOutput {
    pub fn single(path: &Path, warnings: Vec<String>, pages: u32) -> Self {
        OpOutput { files: vec![(path.to_path_buf(), pages)], warnings }
    }
}
