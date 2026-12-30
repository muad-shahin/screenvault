//! Shared data types: frame records, OCR word boxes, and user settings.
//!
//! Everything here is plain serde data with backward-compatible defaults:
//! a settings JSON written by an older build (missing newer fields) must
//! still deserialize, filling the gaps from [`Settings::default`].

use serde::{Deserialize, Serialize};

/// One OCR word with its bounding box normalized to `0.0..=1.0` relative
/// to the stored (downscaled) frame image, so the UI can overlay boxes at
/// any display size. `x`/`y` are the top-left corner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordBox {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl WordBox {
    /// Clamp coordinates into the valid normalized range. OCR engines can
    /// report boxes a hair outside the image; the UI should never have to
    /// defend against that.
    pub fn clamped(mut self) -> Self {
        self.x = self.x.clamp(0.0, 1.0);
        self.y = self.y.clamp(0.0, 1.0);
        self.width = self.width.clamp(0.0, 1.0 - self.x);
        self.height = self.height.clamp(0.0, 1.0 - self.y);
        self
    }
}

/// One captured, stored frame. `image_rel_path` is relative to the app
/// data directory (e.g. `frames/2026-12-29/21-10-27-123.webp`).
///
/// `image_bytes` is an addition to the original spec columns: retention
/// pruning by disk budget needs per-frame sizes without stat-ing every
/// file, and the storage stats UI needs the total.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameRecord {
    /// Database row id; `0` before insertion.
    #[serde(default)]
    pub id: i64,
    /// Capture time, Unix epoch milliseconds (UTC).
    pub captured_at_ms: i64,
    /// Foreground process image name, e.g. `chrome.exe` (empty if unknown).
    #[serde(default)]
    pub app_process: String,
    /// Human-friendly app name derived from the process, e.g. `Chrome`.
    #[serde(default)]
    pub app_display_name: String,
    /// Foreground window title. Collected deliberately: searching "what
    /// was that document/tab called" is a core ScreenVault use case. The
    /// privacy guard runs before capture so sensitive titles are never
    /// stored (see `privacy` module).
    #[serde(default)]
    pub window_title: String,
    pub image_rel_path: String,
    pub image_width: u32,
    pub image_height: u32,
    /// Size of the encoded WebP file in bytes.
    #[serde(default)]
    pub image_bytes: u64,
    #[serde(default)]
    pub ocr_text: String,
    #[serde(default)]
    pub word_boxes: Vec<WordBox>,
}

impl FrameRecord {
    /// Approximate word count of the OCR text (whitespace split; works for
    /// Arabic and English alike).
    pub fn word_count(&self) -> usize {
        self.ocr_text.split_whitespace().count()
    }
}

fn default_capture_interval_secs() -> u32 {
    3
}
fn default_webp_quality() -> u8 {
    75
}
fn default_diff_threshold_pct() -> f32 {
    1.5
}
fn default_retention_days() -> u32 {
    30
}
fn default_max_disk_bytes() -> u64 {
    10 * 1024 * 1024 * 1024
}
fn default_hotkey() -> String {
    "Ctrl+Shift+R".to_string()
}
fn default_true() -> bool {
    true
}

/// User settings. Every field has a serde default so old/partial JSON
/// loads cleanly; call [`Settings::clamped`] after loading to force values
/// into their supported ranges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Seconds between capture attempts, 1..=10.
    #[serde(default = "default_capture_interval_secs")]
    pub capture_interval_secs: u32,
    /// Lossy WebP quality, 60..=90.
    #[serde(default = "default_webp_quality")]
    pub webp_quality: u8,
    /// Frame-diff skip threshold: mean luma delta (percent of 255) below
    /// which a frame is considered unchanged. Supported 0.1..=20.0.
    #[serde(default = "default_diff_threshold_pct")]
    pub diff_threshold_pct: f32,
    /// Delete frames older than this many days. One of 7/14/30/90.
    #[serde(default = "default_retention_days")]
    pub retention_days: u32,
    /// Disk budget for stored frames, 2..=50 GiB. Oldest frames are
    /// pruned first when exceeded.
    #[serde(default = "default_max_disk_bytes")]
    pub max_disk_bytes: u64,
    /// Global hotkey that opens search (parsed by the desktop shell).
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default)]
    pub launch_at_startup: bool,
    /// Capture paused (tray toggle). Persisted so a pause survives restart.
    #[serde(default)]
    pub paused: bool,
    /// User blacklist: case-insensitive substrings matched against the
    /// foreground process name and window title. Always enforced, even
    /// when the built-in sensitive guard is disabled.
    #[serde(default)]
    pub custom_blacklist: Vec<String>,
    /// Built-in sensitive-app guard (password managers, private browsing,
    /// banking, ...). See `privacy::BUILTIN_SENSITIVE`.
    #[serde(default = "default_true")]
    pub sensitive_guard_enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            capture_interval_secs: default_capture_interval_secs(),
            webp_quality: default_webp_quality(),
            diff_threshold_pct: default_diff_threshold_pct(),
            retention_days: default_retention_days(),
            max_disk_bytes: default_max_disk_bytes(),
            hotkey: default_hotkey(),
            launch_at_startup: false,
            paused: false,
            custom_blacklist: Vec::new(),
            sensitive_guard_enabled: true,
        }
    }
}

/// Retention choices offered by the UI.
pub const RETENTION_DAY_CHOICES: [u32; 4] = [7, 14, 30, 90];
pub const MIN_DISK_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_DISK_BYTES: u64 = 50 * 1024 * 1024 * 1024;

impl Settings {
    /// Force every field into its supported range. Retention snaps to the
    /// nearest offered choice (ties snap up, keeping data longer).
    pub fn clamped(mut self) -> Self {
        self.capture_interval_secs = self.capture_interval_secs.clamp(1, 10);
        self.webp_quality = self.webp_quality.clamp(60, 90);
        if !self.diff_threshold_pct.is_finite() {
            self.diff_threshold_pct = default_diff_threshold_pct();
        }
        self.diff_threshold_pct = self.diff_threshold_pct.clamp(0.1, 20.0);
        self.retention_days = RETENTION_DAY_CHOICES.iter().copied().fold(30, |best, c| {
            let dist = (c as i64 - self.retention_days as i64).abs();
            let best_dist = (best as i64 - self.retention_days as i64).abs();
            // Nearest choice; ties snap up (keep data longer).
            if dist < best_dist || (dist == best_dist && c > best) {
                c
            } else {
                best
            }
        });
        self.max_disk_bytes = self.max_disk_bytes.clamp(MIN_DISK_BYTES, MAX_DISK_BYTES);
        if self.hotkey.trim().is_empty() {
            self.hotkey = default_hotkey();
        }
        self.custom_blacklist = self
            .custom_blacklist
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self
    }

    /// Strict validation for values coming from the UI: returns a list of
    /// human-readable problems (empty = valid). Unlike `clamped`, this
    /// never silently rewrites user input.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if !(1..=10).contains(&self.capture_interval_secs) {
            problems.push(format!(
                "capture_interval_secs {} outside 1..=10",
                self.capture_interval_secs
            ));
        }
        if !(60..=90).contains(&self.webp_quality) {
            problems.push(format!(
                "webp_quality {} outside 60..=90",
                self.webp_quality
            ));
        }
        if !self.diff_threshold_pct.is_finite() || !(0.1..=20.0).contains(&self.diff_threshold_pct)
        {
            problems.push(format!(
                "diff_threshold_pct {} outside 0.1..=20.0",
                self.diff_threshold_pct
            ));
        }
        if !RETENTION_DAY_CHOICES.contains(&self.retention_days) {
            problems.push(format!(
                "retention_days {} not one of {:?}",
                self.retention_days, RETENTION_DAY_CHOICES
            ));
        }
        if !(MIN_DISK_BYTES..=MAX_DISK_BYTES).contains(&self.max_disk_bytes) {
            problems.push(format!(
                "max_disk_bytes {} outside 2..=50 GiB",
                self.max_disk_bytes
            ));
        }
        if self.hotkey.trim().is_empty() {
            problems.push("hotkey must not be empty".to_string());
        }
        problems
    }
}

/// Current time as Unix epoch milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let s = Settings::default();
        assert_eq!(s.capture_interval_secs, 3);
        assert_eq!(s.webp_quality, 75);
        assert_eq!(s.diff_threshold_pct, 1.5);
        assert_eq!(s.retention_days, 30);
        assert_eq!(s.max_disk_bytes, 10 * 1024 * 1024 * 1024);
        assert_eq!(s.hotkey, "Ctrl+Shift+R");
        assert!(!s.launch_at_startup);
        assert!(!s.paused);
        assert!(s.custom_blacklist.is_empty());
        assert!(s.sensitive_guard_enabled);
        assert!(s.validate().is_empty());
    }

    #[test]
    fn partial_json_gets_defaults() {
        // Settings written by an older build with only two fields.
        let s: Settings = serde_json::from_str(r#"{"capture_interval_secs":5,"paused":true}"#)
            .expect("partial settings must load");
        assert_eq!(s.capture_interval_secs, 5);
        assert!(s.paused);
        assert_eq!(s.webp_quality, 75);
        assert_eq!(s.hotkey, "Ctrl+Shift+R");
        assert!(s.sensitive_guard_enabled);
    }

    #[test]
    fn clamped_forces_ranges() {
        let s = Settings {
            capture_interval_secs: 99,
            webp_quality: 10,
            diff_threshold_pct: f32::NAN,
            retention_days: 45,
            max_disk_bytes: 1,
            hotkey: "  ".into(),
            custom_blacklist: vec!["  Foo ".into(), "".into()],
            ..Settings::default()
        }
        .clamped();
        assert_eq!(s.capture_interval_secs, 10);
        assert_eq!(s.webp_quality, 60);
        assert_eq!(s.diff_threshold_pct, 1.5);
        assert_eq!(s.retention_days, 30);
        assert_eq!(s.max_disk_bytes, MIN_DISK_BYTES);
        assert_eq!(s.hotkey, "Ctrl+Shift+R");
        assert_eq!(s.custom_blacklist, vec!["Foo".to_string()]);
        assert!(s.validate().is_empty());
    }

    #[test]
    fn retention_snaps_to_nearest_choice() {
        for (input, want) in [(1, 7), (10, 7), (11, 14), (22, 30), (60, 90), (365, 90)] {
            let s = Settings {
                retention_days: input,
                ..Settings::default()
            }
            .clamped();
            assert_eq!(s.retention_days, want, "input {input}");
        }
    }

    #[test]
    fn validate_reports_problems() {
        let s = Settings {
            capture_interval_secs: 0,
            webp_quality: 100,
            retention_days: 3,
            ..Settings::default()
        };
        assert_eq!(s.validate().len(), 3);
    }

    #[test]
    fn word_box_clamps() {
        let b = WordBox {
            text: "x".into(),
            x: 0.9,
            y: -0.5,
            width: 0.5,
            height: 2.0,
        }
        .clamped();
        assert_eq!(b.x, 0.9);
        assert_eq!(b.y, 0.0);
        assert!((b.width - 0.1).abs() < 1e-6);
        assert_eq!(b.height, 1.0);
    }
}
