use std::fmt;

/// Stable engine error. `code()` values are part of the IPC contract and map 1:1 to the
/// error codes documented in the specification (section 6.1).
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("invalid page range: {0}")]
    InvalidPageRange(String),
    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),
    #[error("a password is required to open this document")]
    PasswordRequired,
    #[error("the password is not correct")]
    InvalidPassword,
    #[error("engine missing: {0}")]
    EngineMissing(String),
    #[error("engine timed out: {0}")]
    EngineTimeout(String),
    #[error("{engine} failed: {detail}")]
    EngineFailed { engine: String, detail: String },
    #[error("output failed validation: {0}")]
    OutputInvalid(String),
    #[error("resource limit exceeded: {0}")]
    ResourceLimit(String),
    #[error("operation cancelled")]
    Cancelled,
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

impl EngineError {
    pub fn code(&self) -> &'static str {
        match self {
            EngineError::InvalidInput(_) => "INVALID_INPUT",
            EngineError::InvalidPageRange(_) => "INVALID_PAGE_RANGE",
            EngineError::UnsupportedFormat(_) => "UNSUPPORTED_FORMAT",
            EngineError::PasswordRequired => "PASSWORD_REQUIRED",
            EngineError::InvalidPassword => "INVALID_PASSWORD",
            EngineError::EngineMissing(_) => "ENGINE_MISSING",
            EngineError::EngineTimeout(_) => "ENGINE_TIMEOUT",
            EngineError::EngineFailed { .. } => "ENGINE_FAILED",
            EngineError::OutputInvalid(_) => "OUTPUT_INVALID",
            EngineError::ResourceLimit(_) => "RESOURCE_LIMIT",
            EngineError::Cancelled => "CANCELLED",
            EngineError::Io(e) if e.kind() == std::io::ErrorKind::StorageFull => "DISK_FULL",
            EngineError::Io(e) if e.kind() == std::io::ErrorKind::NotFound => "FILE_NOT_FOUND",
            EngineError::Io(e) if e.kind() == std::io::ErrorKind::PermissionDenied => "FILE_ACCESS_DENIED",
            EngineError::Io(_) => "INTERNAL_ERROR",
            EngineError::Internal(_) => "INTERNAL_ERROR",
        }
    }

    pub fn failed(engine: impl Into<String>, detail: impl fmt::Display) -> Self {
        EngineError::EngineFailed { engine: engine.into(), detail: detail.to_string() }
    }

    pub fn retryable(&self) -> bool {
        matches!(self, EngineError::EngineTimeout(_) | EngineError::Io(_) | EngineError::EngineFailed { .. })
    }
}

impl From<lopdf::Error> for EngineError {
    fn from(e: lopdf::Error) -> Self {
        let msg = e.to_string();
        let lower = msg.to_ascii_lowercase();
        if lower.contains("password") || lower.contains("decrypt") {
            EngineError::PasswordRequired
        } else {
            EngineError::failed("lopdf", msg)
        }
    }
}

impl From<pdfium_render::prelude::PdfiumError> for EngineError {
    fn from(e: pdfium_render::prelude::PdfiumError) -> Self {
        use pdfium_render::prelude::{PdfiumError, PdfiumInternalError};
        match e {
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => EngineError::InvalidPassword,
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::FormatError) => {
                EngineError::UnsupportedFormat("not a readable PDF".into())
            }
            other => EngineError::failed("pdfium", format!("{other:?}")),
        }
    }
}

impl From<image::ImageError> for EngineError {
    fn from(e: image::ImageError) -> Self {
        match e {
            image::ImageError::Unsupported(u) => EngineError::UnsupportedFormat(u.to_string()),
            image::ImageError::Limits(l) => EngineError::ResourceLimit(l.to_string()),
            other => EngineError::failed("image", other),
        }
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;
