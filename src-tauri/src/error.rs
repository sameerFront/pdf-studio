use serde::Serialize;

/// Serializable error sent to the UI. Messages are localization keys; `detail` is a
/// redacted, non-sensitive explanation (no full paths, passwords or document text).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: String,
    pub message_key: String,
    pub retryable: bool,
    pub detail: Option<String>,
}

impl AppError {
    pub fn new(code: &str, key: &str) -> Self {
        AppError { code: code.into(), message_key: key.into(), retryable: false, detail: None }
    }
    pub fn with_detail(mut self, d: impl Into<String>) -> Self {
        self.detail = Some(d.into());
        self
    }
    pub fn internal(d: impl std::fmt::Display) -> Self {
        AppError::new("INTERNAL_ERROR", "errors.internal").with_detail(pdf_engine::process::redact(&d.to_string()))
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.code)
    }
}

impl From<pdf_engine::EngineError> for AppError {
    fn from(e: pdf_engine::EngineError) -> Self {
        let code = e.code();
        let key = match &e {
            pdf_engine::EngineError::EngineFailed { engine, .. } if engine == "timestamp" => "errors.timestampFailed".into(),
            _ => format!("errors.{}", code_to_key(code)),
        };
        let detail = match &e {
            pdf_engine::EngineError::PasswordRequired | pdf_engine::EngineError::InvalidPassword | pdf_engine::EngineError::Cancelled => {
                None
            }
            other => Some(pdf_engine::process::redact(&other.to_string())),
        };
        AppError { code: code.into(), message_key: key, retryable: e.retryable(), detail }
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::internal(format!("storage: {e}"))
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        pdf_engine::EngineError::Io(e).into()
    }
}

fn code_to_key(code: &str) -> String {
    // INVALID_PAGE_RANGE -> invalidPageRange
    let mut out = String::new();
    let mut upper = false;
    for (i, c) in code.chars().enumerate() {
        if c == '_' {
            upper = true;
        } else if i == 0 {
            out.push(c.to_ascii_lowercase());
        } else if upper {
            out.push(c);
            upper = false;
        } else {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_engine_errors() {
        let e: AppError = pdf_engine::EngineError::InvalidPageRange("x".into()).into();
        assert_eq!(e.code, "INVALID_PAGE_RANGE");
        assert_eq!(e.message_key, "errors.invalidPageRange");
        let e: AppError = pdf_engine::EngineError::InvalidPassword.into();
        assert!(e.detail.is_none());
    }
}
