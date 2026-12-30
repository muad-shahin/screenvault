//! Screen capture providers.
//!
//! Production capture is [`XcapCaptureProvider`] (feature `capture`):
//! primary monitor via the `xcap` crate. It is feature-gated because
//! xcap's Linux backend needs system libraries (X11/PipeWire); the
//! default Linux build and test suite use [`MockCaptureProvider`], which
//! synthesizes gradient frames with a varying seed so diff/encode/OCR/
//! storage can be exercised end-to-end headlessly.

use crate::error::Result;
#[cfg(feature = "capture")]
use crate::types::now_ms;
use std::cell::Cell;

/// One raw captured frame: tightly packed RGBA, row-major.
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub captured_at_ms: i64,
}

pub trait CaptureProvider {
    fn capture_primary(&self) -> Result<CapturedFrame>;
}

/// Synthetic capture for tests/demo. Each call renders a gradient whose
/// hue rotates by `seed_step`; a step of 0 yields identical frames
/// (diff-skip path), a large step yields obviously-changed frames.
/// `captured_at_ms` advances by `time_step_ms` per call from a fixed
/// start so file paths/ordering in tests are deterministic.
#[derive(Debug)]
pub struct MockCaptureProvider {
    width: u32,
    height: u32,
    seed_step: u32,
    start_ms: i64,
    time_step_ms: i64,
    calls: Cell<u64>,
}

impl Default for MockCaptureProvider {
    fn default() -> Self {
        Self::new(640, 360)
    }
}

impl MockCaptureProvider {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            seed_step: 40,
            start_ms: 1_798_578_627_000, // 2026-12-29T21:10:27Z
            time_step_ms: 3_000,
            calls: Cell::new(0),
        }
    }

    /// Hue rotation per capture. `0` = static screen.
    pub fn with_seed_step(mut self, seed_step: u32) -> Self {
        self.seed_step = seed_step;
        self
    }

    pub fn with_timing(mut self, start_ms: i64, time_step_ms: i64) -> Self {
        self.start_ms = start_ms;
        self.time_step_ms = time_step_ms;
        self
    }

    pub fn call_count(&self) -> u64 {
        self.calls.get()
    }
}

impl CaptureProvider for MockCaptureProvider {
    fn capture_primary(&self) -> Result<CapturedFrame> {
        let n = self.calls.get();
        self.calls.set(n + 1);
        let seed = (n as u32).wrapping_mul(self.seed_step);
        let (w, h) = (self.width, self.height);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = (x * 255 / w.max(1)).wrapping_add(seed) as u8;
                rgba[i + 1] = (y * 255 / h.max(1)).wrapping_add(seed / 2) as u8;
                rgba[i + 2] = seed as u8;
                rgba[i + 3] = 255;
            }
        }
        Ok(CapturedFrame {
            rgba,
            width: w,
            height: h,
            captured_at_ms: self.start_ms + (n as i64) * self.time_step_ms,
        })
    }
}

/// Real primary-monitor capture via `xcap`.
///
/// Monitor selection: the monitor reporting `is_primary()`, falling back
/// to the first enumerated monitor (some Linux/Wayland setups report no
/// primary). Errors are mapped to [`crate::Error::Capture`] with xcap's
/// message; no pixels or titles are included.
#[cfg(feature = "capture")]
#[derive(Debug, Default)]
pub struct XcapCaptureProvider;

#[cfg(feature = "capture")]
impl CaptureProvider for XcapCaptureProvider {
    fn capture_primary(&self) -> Result<CapturedFrame> {
        use crate::error::Error;
        let monitors = xcap::Monitor::all()
            .map_err(|e| Error::Capture(format!("Monitor::all failed: {e}")))?;
        if monitors.is_empty() {
            return Err(Error::Capture("no monitors found".into()));
        }
        let monitor = monitors
            .iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .unwrap_or(&monitors[0]);
        let image = monitor
            .capture_image()
            .map_err(|e| Error::Capture(format!("capture_image failed: {e}")))?;
        let (width, height) = (image.width(), image.height());
        Ok(CapturedFrame {
            rgba: image.into_raw(),
            width,
            height,
            captured_at_ms: now_ms(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_frames_vary_and_time_advances() {
        let mock = MockCaptureProvider::new(64, 36);
        let a = mock.capture_primary().unwrap();
        let b = mock.capture_primary().unwrap();
        assert_eq!((a.width, a.height), (64, 36));
        assert_eq!(a.rgba.len(), 64 * 36 * 4);
        assert_ne!(a.rgba, b.rgba);
        assert_eq!(b.captured_at_ms - a.captured_at_ms, 3_000);
        assert_eq!(mock.call_count(), 2);
    }

    #[test]
    fn mock_static_screen_is_identical() {
        let mock = MockCaptureProvider::new(64, 36).with_seed_step(0);
        let a = mock.capture_primary().unwrap();
        let b = mock.capture_primary().unwrap();
        assert_eq!(a.rgba, b.rgba);
    }
}
