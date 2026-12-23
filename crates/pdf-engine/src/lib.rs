//! PDF Studio engine crate.
//!
//! Contains the native engine adapters (QPDF CLI, PDFium, Tesseract, LibreOffice,
//! Edge headless), the document operations used by every tool and the independent
//! output verification helpers. Nothing in this crate knows about Tauri; the desktop
//! application wraps these functions behind file grants and the job manager.

pub mod context;
pub mod engines;
pub mod error;
pub mod fixtures;
pub mod install;
pub mod ops;
pub mod pdfium;
pub mod process;
pub mod qpdf;
pub mod range;
pub mod text_layout;
pub mod verify;
pub mod winocr;

pub use context::JobContext;
pub use error::{EngineError, Result};
