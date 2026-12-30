//! Capture pipeline: one tick = foreground → privacy → capture → diff →
//! encode+write → OCR → store.
//!
//! Ordering invariants:
//! - Privacy is checked from foreground info BEFORE any pixels are
//!   captured, so a sensitive window is never even read from the screen.
//! - Diff compares against the last *captured* frame, so gradual change
//!   accumulates across skipped ticks until it crosses the threshold.
//! - OCR runs on the downscaled pixels that were stored, so word boxes
//!   align with the saved image. OCR failure is non-fatal: the frame is
//!   still stored (searchable by app/title/time) and the error is
//!   reported in the outcome — e.g. a missing Windows OCR language pack
//!   must not silently stop screen memory.
//!
//! Stage timings are returned and logged as
//! `[CAPTURE] ..ms [DIFF] ..ms [ENCODE] ..ms [OCR] ..ms [STORE] ..ms`.
//! Logs never contain OCR text or window titles.

use crate::capture::CaptureProvider;
use crate::diff::{fingerprint, should_capture, Fingerprint, PixelFormat};
use crate::encode::{encode_webp, frame_rel_path};
use crate::error::Result;
use crate::foreground::ForegroundProvider;
use crate::ocr::OcrProvider;
use crate::privacy::{PrivacyDecision, PrivacyGuard};
use crate::storage::FrameStore;
use crate::types::{FrameRecord, Settings};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub enum TickOutcome {
    Paused,
    /// Foreground window matched the privacy guard; nothing captured.
    /// Reason names the rule, never the title.
    SkippedPrivacy(String),
    /// Screen unchanged since last captured frame (delta below threshold).
    SkippedStatic {
        delta_pct: f32,
    },
    Captured {
        frame_id: i64,
        /// Set when OCR failed but the frame was stored anyway.
        ocr_error: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StageTimings {
    pub capture_ms: f64,
    pub diff_ms: f64,
    pub encode_ms: f64,
    pub ocr_ms: f64,
    pub store_ms: f64,
}

impl StageTimings {
    pub fn total_ms(&self) -> f64 {
        self.capture_ms + self.diff_ms + self.encode_ms + self.ocr_ms + self.store_ms
    }

    /// One-line log summary, e.g.
    /// `[CAPTURE] 12.3ms [DIFF] 4.1ms [ENCODE] 38.0ms [OCR] 210.5ms [STORE] 2.2ms`
    pub fn log_line(&self) -> String {
        format!(
            "[CAPTURE] {:.1}ms [DIFF] {:.1}ms [ENCODE] {:.1}ms [OCR] {:.1}ms [STORE] {:.1}ms",
            self.capture_ms, self.diff_ms, self.encode_ms, self.ocr_ms, self.store_ms
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TickReport {
    pub outcome: TickOutcome,
    pub timings: StageTimings,
}

pub struct CapturePipeline<C, O, F, S>
where
    C: CaptureProvider,
    O: OcrProvider,
    F: ForegroundProvider,
    S: FrameStore,
{
    capture: C,
    ocr: O,
    foreground: F,
    store: S,
    /// App data directory; frame files live under `data_dir/frames/...`
    /// and the DB stores paths relative to here.
    data_dir: PathBuf,
    settings: Settings,
    guard: PrivacyGuard,
    last_captured_fingerprint: Option<Fingerprint>,
}

impl<C, O, F, S> CapturePipeline<C, O, F, S>
where
    C: CaptureProvider,
    O: OcrProvider,
    F: ForegroundProvider,
    S: FrameStore,
{
    pub fn new(
        capture: C,
        ocr: O,
        foreground: F,
        store: S,
        data_dir: PathBuf,
        settings: Settings,
    ) -> Self {
        let settings = settings.clamped();
        let guard = PrivacyGuard::from_settings(&settings);
        Self {
            capture,
            ocr,
            foreground,
            store,
            data_dir,
            settings,
            guard,
            last_captured_fingerprint: None,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Apply new settings (clamped) and rebuild the privacy guard.
    pub fn update_settings(&mut self, settings: Settings) {
        self.settings = settings.clamped();
        self.guard = PrivacyGuard::from_settings(&self.settings);
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut S {
        &mut self.store
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Run one capture tick.
    pub fn tick(&mut self) -> Result<TickReport> {
        let mut timings = StageTimings::default();

        if self.settings.paused {
            return Ok(TickReport {
                outcome: TickOutcome::Paused,
                timings,
            });
        }

        // 1) Foreground + privacy, before touching pixels.
        let window = self.foreground.foreground();
        if let PrivacyDecision::Skip(reason) = self.guard.check(window.as_ref()) {
            return Ok(TickReport {
                outcome: TickOutcome::SkippedPrivacy(reason),
                timings,
            });
        }

        // 2) Capture.
        let started = Instant::now();
        let frame = self.capture.capture_primary()?;
        timings.capture_ms = elapsed_ms(started);

        // 3) Diff against last captured frame.
        let started = Instant::now();
        let print = fingerprint(&frame.rgba, frame.width, frame.height, PixelFormat::Rgba)?;
        let delta = self
            .last_captured_fingerprint
            .as_ref()
            .map(|prev| crate::diff::delta_pct(prev, &print))
            .unwrap_or(f32::INFINITY);
        let capture_it = should_capture(
            self.last_captured_fingerprint.as_ref(),
            &print,
            self.settings.diff_threshold_pct,
        );
        timings.diff_ms = elapsed_ms(started);
        if !capture_it {
            return Ok(TickReport {
                outcome: TickOutcome::SkippedStatic { delta_pct: delta },
                timings,
            });
        }

        // 4) Encode + write file. Same-millisecond collisions get a
        // numeric suffix so a fast tick loop can never overwrite a frame.
        let started = Instant::now();
        let encoded = encode_webp(
            &frame.rgba,
            frame.width,
            frame.height,
            self.settings.webp_quality,
        )?;
        let (rel_path, abs_path) = self.unique_frame_path(frame.captured_at_ms);
        if let Some(parent) = abs_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&abs_path, &encoded.bytes)?;
        timings.encode_ms = elapsed_ms(started);

        // 5) OCR the stored (downscaled) pixels. Non-fatal on failure.
        let started = Instant::now();
        let (ocr_text, word_boxes, ocr_error) =
            match self
                .ocr
                .recognize(&encoded.rgba, encoded.width, encoded.height)
            {
                Ok(result) => (result.text, result.words, None),
                Err(e) => (String::new(), Vec::new(), Some(e.to_string())),
            };
        timings.ocr_ms = elapsed_ms(started);

        // 6) Store. If this fails, remove the orphan file so disk usage
        // always matches the database.
        let started = Instant::now();
        let record = FrameRecord {
            id: 0,
            captured_at_ms: frame.captured_at_ms,
            app_process: window
                .as_ref()
                .map(|w| w.process_name.clone())
                .unwrap_or_default(),
            app_display_name: window
                .as_ref()
                .map(|w| w.display_name.clone())
                .unwrap_or_default(),
            window_title: window
                .as_ref()
                .map(|w| w.window_title.clone())
                .unwrap_or_default(),
            image_rel_path: rel_path.to_string_lossy().replace('\\', "/"),
            image_width: encoded.width,
            image_height: encoded.height,
            image_bytes: encoded.bytes.len() as u64,
            ocr_text,
            word_boxes,
        };
        let frame_id = match self.store.insert_frame(&record) {
            Ok(id) => id,
            Err(e) => {
                let _ = std::fs::remove_file(&abs_path);
                return Err(e);
            }
        };
        timings.store_ms = elapsed_ms(started);

        self.last_captured_fingerprint = Some(print);
        eprintln!("[screenvault] {}", timings.log_line());
        Ok(TickReport {
            outcome: TickOutcome::Captured {
                frame_id,
                ocr_error,
            },
            timings,
        })
    }

    /// Retention pruning: delete expired/over-budget frames from the
    /// store and remove their files. Returns how many frames were
    /// deleted. Called periodically by the backend (not every tick).
    pub fn prune(&mut self, now_ms: i64) -> Result<usize> {
        let deleted = self.store.prune(
            self.settings.retention_days,
            self.settings.max_disk_bytes,
            now_ms,
        )?;
        for rel in &deleted {
            // Missing files are fine (already cleaned); other errors are
            // ignored too — the DB is the source of truth and a stray
            // file is reclaimed by wipe/manual cleanup.
            let _ = std::fs::remove_file(self.data_dir.join(rel));
        }
        Ok(deleted.len())
    }

    fn unique_frame_path(&self, captured_at_ms: i64) -> (PathBuf, PathBuf) {
        let rel = frame_rel_path(captured_at_ms);
        let abs = self.data_dir.join(&rel);
        if !abs.exists() {
            return (rel, abs);
        }
        let stem = rel.file_stem().unwrap_or_default().to_string_lossy();
        for n in 1.. {
            let candidate = rel.with_file_name(format!("{stem}-{n}.webp"));
            let candidate_abs = self.data_dir.join(&candidate);
            if !candidate_abs.exists() {
                return (candidate, candidate_abs);
            }
        }
        unreachable!("unbounded suffix search")
    }
}

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::MockCaptureProvider;
    use crate::foreground::MockForegroundProvider;
    use crate::ocr::MockOcrProvider;
    use crate::storage::InMemoryStore;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("screenvault-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pipeline(
        dir: &Path,
        capture: MockCaptureProvider,
        foreground: MockForegroundProvider,
        settings: Settings,
    ) -> CapturePipeline<MockCaptureProvider, MockOcrProvider, MockForegroundProvider, InMemoryStore>
    {
        CapturePipeline::new(
            capture,
            MockOcrProvider::default(),
            foreground,
            InMemoryStore::new(),
            dir.to_path_buf(),
            settings,
        )
    }

    #[test]
    fn captures_changed_frames_and_stores_everything() {
        let dir = temp_dir("capture");
        let mut pipe = pipeline(
            &dir,
            MockCaptureProvider::new(320, 180),
            MockForegroundProvider::with_app("Code.exe", "main.rs - screenvault"),
            Settings::default(),
        );
        let report = pipe.tick().unwrap();
        let TickOutcome::Captured {
            frame_id,
            ocr_error,
        } = report.outcome
        else {
            panic!("expected capture, got {:?}", report.outcome);
        };
        assert!(ocr_error.is_none());
        assert!(report.timings.total_ms() > 0.0);

        let stored = pipe.store().get_frame(frame_id).unwrap().unwrap();
        assert_eq!(stored.app_process, "Code.exe");
        assert_eq!(stored.app_display_name, "Code");
        assert_eq!(stored.window_title, "main.rs - screenvault");
        assert!(stored.ocr_text.contains("مرحبا"));
        assert_eq!(stored.word_boxes.len(), 5);
        assert!(stored.image_rel_path.starts_with("frames/2026-12-29/"));
        let file = dir.join(&stored.image_rel_path);
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(bytes.len() as u64, stored.image_bytes);

        // Next tick: gradient rotated enough to capture again.
        assert!(matches!(
            pipe.tick().unwrap().outcome,
            TickOutcome::Captured { .. }
        ));
        assert_eq!(pipe.store().totals().unwrap().frame_count, 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn static_screen_skips_after_first_capture() {
        let dir = temp_dir("static");
        let mut pipe = pipeline(
            &dir,
            MockCaptureProvider::new(320, 180).with_seed_step(0),
            MockForegroundProvider::default(),
            Settings::default(),
        );
        assert!(matches!(
            pipe.tick().unwrap().outcome,
            TickOutcome::Captured { .. }
        ));
        match pipe.tick().unwrap().outcome {
            TickOutcome::SkippedStatic { delta_pct } => assert_eq!(delta_pct, 0.0),
            other => panic!("expected static skip, got {other:?}"),
        }
        assert_eq!(pipe.store().totals().unwrap().frame_count, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn privacy_skip_happens_before_capture() {
        let dir = temp_dir("privacy");
        let capture = MockCaptureProvider::new(320, 180);
        let mut pipe = pipeline(
            &dir,
            capture,
            MockForegroundProvider::with_app("1Password.exe", "1Password"),
            Settings::default(),
        );
        match pipe.tick().unwrap().outcome {
            TickOutcome::SkippedPrivacy(reason) => {
                assert!(reason.contains("1password"), "{reason}");
            }
            other => panic!("expected privacy skip, got {other:?}"),
        }
        // Capture provider was never called; nothing stored, no files.
        assert_eq!(pipe.store().totals().unwrap().frame_count, 0);
        assert!(!dir.join("frames").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn paused_skips_everything() {
        let dir = temp_dir("paused");
        let settings = Settings {
            paused: true,
            ..Settings::default()
        };
        let mut pipe = pipeline(
            &dir,
            MockCaptureProvider::new(320, 180),
            MockForegroundProvider::default(),
            settings,
        );
        assert_eq!(pipe.tick().unwrap().outcome, TickOutcome::Paused);
        assert_eq!(pipe.store().totals().unwrap().frame_count, 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ocr_failure_still_stores_frame() {
        struct FailingOcr;
        impl OcrProvider for FailingOcr {
            fn recognize(&self, _: &[u8], _: u32, _: u32) -> Result<crate::ocr::OcrResult> {
                Err(crate::error::Error::OcrUnavailable(
                    "no language pack".into(),
                ))
            }
        }
        let dir = temp_dir("ocr-fail");
        let mut pipe = CapturePipeline::new(
            MockCaptureProvider::new(320, 180),
            FailingOcr,
            MockForegroundProvider::with_app("notepad.exe", "notes"),
            InMemoryStore::new(),
            dir.clone(),
            Settings::default(),
        );
        match pipe.tick().unwrap().outcome {
            TickOutcome::Captured {
                frame_id,
                ocr_error,
            } => {
                assert!(ocr_error.unwrap().contains("OCR engine unavailable"));
                let stored = pipe.store().get_frame(frame_id).unwrap().unwrap();
                assert!(stored.ocr_text.is_empty());
                assert_eq!(stored.window_title, "notes");
            }
            other => panic!("expected capture despite OCR failure, got {other:?}"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn prune_removes_files_and_rows() {
        let dir = temp_dir("prune");
        let mut pipe = pipeline(
            &dir,
            MockCaptureProvider::new(320, 180),
            MockForegroundProvider::default(),
            Settings::default(),
        );
        pipe.tick().unwrap();
        let stored = pipe.store().list_frames(None, None, 1, 0).unwrap()[0].clone();
        assert!(dir.join(&stored.image_rel_path).exists());

        // 31 days later with 30-day retention.
        let deleted = pipe.prune(stored.captured_at_ms + 31 * 86_400_000).unwrap();
        assert_eq!(deleted, 1);
        assert!(!dir.join(&stored.image_rel_path).exists());
        assert_eq!(pipe.store().totals().unwrap().frame_count, 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn same_millisecond_frames_do_not_overwrite() {
        let dir = temp_dir("collision");
        // time_step 0: every capture has the same timestamp.
        let capture = MockCaptureProvider::new(320, 180).with_timing(1_798_578_627_000, 0);
        let mut pipe = pipeline(
            &dir,
            capture,
            MockForegroundProvider::default(),
            Settings::default(),
        );
        pipe.tick().unwrap();
        pipe.tick().unwrap();
        let frames = pipe.store().list_frames(None, None, 10, 0).unwrap();
        assert_eq!(frames.len(), 2);
        assert_ne!(frames[0].image_rel_path, frames[1].image_rel_path);
        for f in &frames {
            assert!(dir.join(&f.image_rel_path).exists(), "{}", f.image_rel_path);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
