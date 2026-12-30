//! Shared app state: the capture pipeline (which owns the SQLite store)
//! behind one mutex, plus runtime-only status that is not persisted.
//!
//! One mutex for pipeline + store is deliberate: ticks, searches, and
//! deletes can never interleave halfway. The cost is that a search
//! issued mid-tick waits for that tick (capture+OCR, typically well
//! under a second) — acceptable for a local single-user app, and WAL
//! mode means the wait is about our lock, not SQLite's.

use crate::providers::{CaptureImpl, ForegroundImpl, OcrImpl};
use screenvault_core::pipeline::CapturePipeline;
use screenvault_core::storage::SqliteStore;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri_plugin_global_shortcut::Shortcut;

pub type Pipeline = CapturePipeline<CaptureImpl, OcrImpl, ForegroundImpl, SqliteStore>;

/// Hotkey registration outcome, shown as a badge in Settings and the
/// header. `registered` is the chord actually live (may be the
/// fallback); `requested` is what settings ask for.
#[derive(Debug, Clone, Default, Serialize)]
pub struct HotkeyStatus {
    pub requested: String,
    pub registered: Option<String>,
    pub using_fallback: bool,
    pub error: Option<String>,
}

/// Runtime-only state (never persisted): timed pause, last tick info,
/// the currently-registered shortcut handle.
#[derive(Default)]
pub struct Runtime {
    /// Pause-until timestamp (epoch ms). Manual pause lives in
    /// persisted settings; a timed pause is session-only by design —
    /// restarting the app should not silently stay paused for an hour.
    pub paused_until_ms: Option<i64>,
    pub last_frame_id: Option<i64>,
    pub last_capture_ms: Option<i64>,
    pub last_error: Option<String>,
    pub hotkey_status: HotkeyStatus,
    pub registered_shortcut: Option<Shortcut>,
}

pub struct AppState {
    pub pipeline: Mutex<Pipeline>,
    pub runtime: Mutex<Runtime>,
    /// App data dir: `screenvault.db` + `frames/` live here.
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    /// Demo providers + seeded data (non-Windows, or SCREENVAULT_DEMO=1).
    pub demo_mode: bool,
}

impl AppState {
    pub fn settings_snapshot(&self) -> screenvault_core::types::Settings {
        self.pipeline
            .lock()
            .map(|p| p.settings().clone())
            .unwrap_or_default()
    }

    /// Effective pause: manual (persisted) OR timed (runtime, unexpired).
    pub fn effective_paused(&self, now_ms: i64) -> (bool, Option<i64>) {
        let manual = self.settings_snapshot().paused;
        let until = self
            .runtime
            .lock()
            .ok()
            .and_then(|r| r.paused_until_ms)
            .filter(|&until| until > now_ms);
        (manual || until.is_some(), until)
    }
}
