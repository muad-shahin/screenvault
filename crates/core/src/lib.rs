//! ScreenVault core: 100% local visual screen memory.
//!
//! Pipeline: capture the primary monitor every few seconds, skip
//! unchanged frames by perceptual diff, skip sensitive windows by
//! privacy guard *before* capture, store lossy WebP, OCR with the native
//! Windows engine (Arabic + English, no model downloads), and search
//! everything through SQLite FTS5. Zero network at runtime.
//!
//! Platform/native pieces sit behind traits ([`capture::CaptureProvider`],
//! [`ocr::OcrProvider`], [`foreground::ForegroundProvider`],
//! [`storage::FrameStore`]) with deterministic mocks, so the whole
//! pipeline is testable headlessly on Linux. Real backends:
//! `xcap` capture (feature `capture`), `Windows.Media.Ocr` +
//! Win32 foreground (cfg(windows)), SQLite (feature `storage`).

pub mod capture;
pub mod diff;
pub mod encode;
pub mod error;
pub mod foreground;
pub mod ocr;
pub mod pipeline;
pub mod privacy;
pub mod storage;
pub mod types;

pub use error::{Error, Result};
pub use types::{FrameRecord, Settings, WordBox};
