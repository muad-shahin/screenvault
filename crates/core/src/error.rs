//! Core error type. Messages must never contain OCR text or window titles:
//! errors end up in logs, and ScreenVault's promise is that captured
//! content stays in the local database/files only.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid image buffer: {0}")]
    InvalidImage(String),

    #[error("webp encode failed: {0}")]
    Encode(String),

    #[error("screen capture failed: {0}")]
    Capture(String),

    /// No OCR engine for the user's profile languages (e.g. the Arabic or
    /// English language pack / OCR feature is not installed on Windows).
    /// Typed separately so the UI can show install guidance instead of a
    /// generic failure.
    #[error("OCR engine unavailable: {0}")]
    OcrUnavailable(String),

    #[error("OCR failed: {0}")]
    Ocr(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("invalid settings: {0}")]
    Settings(String),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

#[cfg(feature = "storage")]
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Storage(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
