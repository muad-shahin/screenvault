//! Provider selection: real backends on Windows, deterministic demo
//! backends everywhere else (and on Windows when `SCREENVAULT_DEMO=1`).
//!
//! Enum wrappers (rather than cfg type aliases) let demo mode be a
//! runtime decision on Windows too, and let a missing Windows OCR
//! language pack degrade to "frames stored without OCR text, error
//! surfaced in status" instead of fake text or a dead app.

use crate::seed::{gradient_rgba, layout_words, DEMO_APPS};
use screenvault_core::capture::{CaptureProvider, CapturedFrame};
use screenvault_core::error::{Error, Result};
use screenvault_core::foreground::{ForegroundProvider, ForegroundWindow};
use screenvault_core::ocr::{OcrProvider, OcrResult};
use screenvault_core::types::now_ms;
use std::cell::Cell;

pub enum CaptureImpl {
    #[cfg(windows)]
    Real(screenvault_core::capture::XcapCaptureProvider),
    Demo(DemoCaptureProvider),
}

impl CaptureProvider for CaptureImpl {
    fn capture_primary(&self) -> Result<CapturedFrame> {
        match self {
            #[cfg(windows)]
            CaptureImpl::Real(p) => p.capture_primary(),
            CaptureImpl::Demo(p) => p.capture_primary(),
        }
    }
}

/// Synthetic capture: gradient frames stamped with the real clock, hue
/// rotating per call so the diff stage sees change (like
/// `MockCaptureProvider`, but timestamps track wall time).
#[derive(Debug, Default)]
pub struct DemoCaptureProvider {
    calls: Cell<u64>,
}

impl CaptureProvider for DemoCaptureProvider {
    fn capture_primary(&self) -> Result<CapturedFrame> {
        let n = self.calls.get();
        self.calls.set(n + 1);
        let app = &DEMO_APPS[(n as usize / 5) % DEMO_APPS.len()];
        Ok(CapturedFrame {
            rgba: gradient_rgba(960, 540, app.accent, n as u32 * 3),
            width: 960,
            height: 540,
            captured_at_ms: now_ms(),
        })
    }
}

pub enum OcrImpl {
    #[cfg(windows)]
    Real(screenvault_core::ocr::WindowsOcrProvider),
    /// Windows OCR engine could not be created (no OCR language pack).
    /// Every recognize() returns the typed error; the pipeline stores
    /// frames anyway and reports the error in the tick outcome.
    #[cfg_attr(not(windows), allow(dead_code))]
    Unavailable(String),
    Demo(DemoOcrProvider),
}

impl OcrProvider for OcrImpl {
    fn recognize(&self, rgba: &[u8], width: u32, height: u32) -> Result<OcrResult> {
        match self {
            #[cfg(windows)]
            OcrImpl::Real(p) => p.recognize(rgba, width, height),
            OcrImpl::Unavailable(msg) => Err(Error::OcrUnavailable(msg.clone())),
            OcrImpl::Demo(p) => p.recognize(rgba, width, height),
        }
    }
}

/// Rotating synthetic OCR matching the demo foreground rotation, so new
/// demo frames carry varied Arabic/English text with word boxes.
#[derive(Debug, Default)]
pub struct DemoOcrProvider {
    calls: Cell<u64>,
}

impl OcrProvider for DemoOcrProvider {
    fn recognize(&self, _rgba: &[u8], _width: u32, _height: u32) -> Result<OcrResult> {
        let n = self.calls.get();
        self.calls.set(n + 1);
        let app = &DEMO_APPS[(n as usize / 5) % DEMO_APPS.len()];
        let text = app.texts[(n as usize) % app.texts.len()];
        Ok(OcrResult {
            text: text.to_string(),
            words: layout_words(text),
        })
    }
}

pub enum ForegroundImpl {
    #[cfg(windows)]
    Real(screenvault_core::foreground::WindowsForegroundProvider),
    Demo(DemoForegroundProvider),
}

impl ForegroundProvider for ForegroundImpl {
    fn foreground(&self) -> Option<ForegroundWindow> {
        match self {
            #[cfg(windows)]
            ForegroundImpl::Real(p) => p.foreground(),
            ForegroundImpl::Demo(p) => p.foreground(),
        }
    }
}

/// Rotates through the demo apps, switching every 5 ticks so the
/// timeline shows app segments.
#[derive(Debug, Default)]
pub struct DemoForegroundProvider {
    calls: Cell<u64>,
}

impl ForegroundProvider for DemoForegroundProvider {
    fn foreground(&self) -> Option<ForegroundWindow> {
        let n = self.calls.get();
        self.calls.set(n + 1);
        let app = &DEMO_APPS[(n as usize / 5) % DEMO_APPS.len()];
        Some(ForegroundWindow {
            process_name: app.process.to_string(),
            display_name: app.display.to_string(),
            window_title: app.titles[(n as usize) % app.titles.len()].to_string(),
        })
    }
}

/// Build the provider set for the mode. `demo` is true on non-Windows
/// builds and when `SCREENVAULT_DEMO=1`.
pub fn build_providers(demo: bool) -> (CaptureImpl, OcrImpl, ForegroundImpl) {
    if demo {
        eprintln!(
            "[screenvault] DEMO MODE: synthetic capture/OCR/foreground providers; \
             no real screen is read"
        );
        return (
            CaptureImpl::Demo(DemoCaptureProvider::default()),
            OcrImpl::Demo(DemoOcrProvider::default()),
            ForegroundImpl::Demo(DemoForegroundProvider::default()),
        );
    }
    #[cfg(windows)]
    {
        let ocr = match screenvault_core::ocr::WindowsOcrProvider::new() {
            Ok(p) => {
                eprintln!(
                    "[screenvault] Windows OCR ready (language: {})",
                    p.recognizer_language().unwrap_or_else(|| "unknown".into())
                );
                OcrImpl::Real(p)
            }
            Err(e) => {
                eprintln!("[screenvault] Windows OCR unavailable: {e}");
                OcrImpl::Unavailable(e.to_string())
            }
        };
        (
            CaptureImpl::Real(screenvault_core::capture::XcapCaptureProvider),
            ocr,
            ForegroundImpl::Real(screenvault_core::foreground::WindowsForegroundProvider),
        )
    }
    #[cfg(not(windows))]
    {
        // Unreachable in practice (non-Windows always demos), but keeps
        // the function total without panicking.
        (
            CaptureImpl::Demo(DemoCaptureProvider::default()),
            OcrImpl::Demo(DemoOcrProvider::default()),
            ForegroundImpl::Demo(DemoForegroundProvider::default()),
        )
    }
}
