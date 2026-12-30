//! IPC command contract between the SvelteKit UI and the Rust backend.
//! Command names and argument keys match `src/lib/api.ts` exactly
//! (Tauri maps camelCase JS keys to snake_case Rust params). All
//! commands return serde structs; errors are plain strings safe to
//! show in the UI (they never contain OCR text or window titles).

use crate::state::{AppState, HotkeyStatus};
use screenvault_core::privacy::BUILTIN_SENSITIVE;
use screenvault_core::storage::{AppStat, FrameStore, HourlyActivity, SortOrder, Totals};
use screenvault_core::types::{now_ms, FrameRecord, Settings};
use serde::Serialize;
use std::path::Path;
use tauri::{AppHandle, Emitter, Manager, State};

fn err(e: screenvault_core::Error) -> String {
    e.to_string()
}

/// A frame plus its absolute image path, so the frontend can
/// `convertFileSrc(image_abs_path)` through the asset protocol.
#[derive(Serialize)]
pub struct FrameDto {
    #[serde(flatten)]
    pub frame: FrameRecord,
    pub image_abs_path: String,
}

fn frame_dto(data_dir: &Path, frame: FrameRecord) -> FrameDto {
    let image_abs_path = data_dir
        .join(&frame.image_rel_path)
        .to_string_lossy()
        .to_string();
    FrameDto {
        frame,
        image_abs_path,
    }
}

#[derive(Clone, Serialize)]
pub struct StatusDto {
    pub paused: bool,
    pub paused_until_ms: Option<i64>,
    pub capture_interval_secs: u32,
    pub demo_mode: bool,
    pub platform: String,
    pub frame_count: i64,
    pub last_frame_id: Option<i64>,
    pub last_capture_ms: Option<i64>,
    pub last_error: Option<String>,
    pub hotkey: HotkeyStatus,
    pub data_dir: String,
}

pub fn status_dto(state: &AppState) -> StatusDto {
    let now = now_ms();
    let (paused, paused_until_ms) = state.effective_paused(now);
    let settings = state.settings_snapshot();
    let frame_count = state
        .pipeline
        .lock()
        .ok()
        .and_then(|p| p.store().totals().ok())
        .map(|t| t.frame_count)
        .unwrap_or(0);
    let runtime = state.runtime.lock().unwrap_or_else(|p| p.into_inner());
    StatusDto {
        paused,
        paused_until_ms,
        capture_interval_secs: settings.capture_interval_secs,
        demo_mode: state.demo_mode,
        platform: std::env::consts::OS.to_string(),
        frame_count,
        last_frame_id: runtime.last_frame_id,
        last_capture_ms: runtime.last_capture_ms,
        last_error: runtime.last_error.clone(),
        hotkey: runtime.hotkey_status.clone(),
        data_dir: state.data_dir.to_string_lossy().to_string(),
    }
}

pub fn emit_status(app: &AppHandle) {
    let state = app.state::<AppState>();
    let _ = app.emit("status-changed", status_dto(&state));
}

#[tauri::command]
pub fn get_status(state: State<'_, AppState>) -> StatusDto {
    status_dto(&state)
}

/// Persist settings through the pipeline + store. Shared by pause
/// toggles and save_settings so every path live-reloads the worker.
fn persist_settings(state: &AppState, settings: Settings) -> Result<Settings, String> {
    let settings = settings.clamped();
    let mut pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    pipeline.store_mut().save_settings(&settings).map_err(err)?;
    pipeline.update_settings(settings.clone());
    Ok(settings)
}

#[tauri::command]
pub fn set_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    paused: bool,
) -> Result<StatusDto, String> {
    let mut settings = state.settings_snapshot();
    settings.paused = paused;
    persist_settings(&state, settings)?;
    if !paused {
        // Resume clears any timed pause too.
        if let Ok(mut runtime) = state.runtime.lock() {
            runtime.paused_until_ms = None;
        }
    }
    emit_status(&app);
    Ok(status_dto(&state))
}

#[tauri::command]
pub fn pause_for(
    app: AppHandle,
    state: State<'_, AppState>,
    minutes: u32,
) -> Result<StatusDto, String> {
    let until = now_ms() + minutes.clamp(1, 24 * 60) as i64 * 60_000;
    if let Ok(mut runtime) = state.runtime.lock() {
        runtime.paused_until_ms = Some(until);
    }
    emit_status(&app);
    Ok(status_dto(&state))
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings_snapshot()
}

#[derive(Serialize)]
pub struct SaveSettingsResult {
    pub settings: Settings,
    pub hotkey: HotkeyStatus,
    /// Non-fatal problems (e.g. autostart registry write failed).
    pub warnings: Vec<String>,
}

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<SaveSettingsResult, String> {
    // Validate strictly first so the UI hears about bad values instead
    // of silently clamping them; clamped() still runs as a backstop.
    let problems = settings.validate();
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let previous = state.settings_snapshot();
    let saved = persist_settings(&state, settings)?;
    let mut warnings = Vec::new();
    if saved.launch_at_startup != previous.launch_at_startup {
        if let Err(e) = crate::autostart::set_launch_at_startup(saved.launch_at_startup) {
            warnings.push(e);
        }
    }
    if saved.hotkey != previous.hotkey {
        crate::register_hotkey(&app);
    }
    let hotkey = state
        .runtime
        .lock()
        .map(|r| r.hotkey_status.clone())
        .unwrap_or_default();
    emit_status(&app);
    Ok(SaveSettingsResult {
        settings: saved,
        hotkey,
        warnings,
    })
}

#[derive(Serialize)]
pub struct SearchHitDto {
    pub frame: FrameDto,
    pub snippet: String,
}

#[derive(Serialize)]
pub struct SearchResultsDto {
    pub results: Vec<SearchHitDto>,
    pub total: i64,
    pub elapsed_ms: f64,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn search_frames(
    state: State<'_, AppState>,
    query: String,
    app: Option<String>,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
    sort: String,
    limit: u32,
) -> Result<SearchResultsDto, String> {
    let sort = if sort == "relevance" {
        SortOrder::Relevance
    } else {
        SortOrder::Newest
    };
    let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    let results = pipeline
        .store()
        .search(&query, app.as_deref(), since_ms, until_ms, limit, sort)
        .map_err(err)?;
    Ok(SearchResultsDto {
        total: results.total,
        elapsed_ms: results.elapsed_ms,
        results: results
            .results
            .into_iter()
            .map(|hit| SearchHitDto {
                frame: frame_dto(&state.data_dir, hit.frame),
                snippet: hit.snippet,
            })
            .collect(),
    })
}

#[tauri::command]
pub fn list_frames(
    state: State<'_, AppState>,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
    limit: u32,
    offset: u32,
) -> Result<Vec<FrameDto>, String> {
    let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    let frames = pipeline
        .store()
        .list_frames(since_ms, until_ms, limit.clamp(1, 2000), offset)
        .map_err(err)?;
    Ok(frames
        .into_iter()
        .map(|f| frame_dto(&state.data_dir, f))
        .collect())
}

/// Lightweight timeline rows for the filmstrip (no OCR text/word boxes),
/// oldest first so the UI can lay out time left→right directly.
#[derive(Serialize)]
pub struct TimelineFrameDto {
    pub id: i64,
    pub captured_at_ms: i64,
    pub app_process: String,
    pub app_display_name: String,
    pub window_title: String,
    pub image_abs_path: String,
}

#[tauri::command]
pub fn get_timeline(
    state: State<'_, AppState>,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
    limit: u32,
) -> Result<Vec<TimelineFrameDto>, String> {
    let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    let mut frames = pipeline
        .store()
        .list_frames(since_ms, until_ms, limit.clamp(1, 5000), 0)
        .map_err(err)?;
    frames.reverse();
    Ok(frames
        .into_iter()
        .map(|f| TimelineFrameDto {
            image_abs_path: state
                .data_dir
                .join(&f.image_rel_path)
                .to_string_lossy()
                .to_string(),
            id: f.id,
            captured_at_ms: f.captured_at_ms,
            app_process: f.app_process,
            app_display_name: f.app_display_name,
            window_title: f.window_title,
        })
        .collect())
}

#[tauri::command]
pub fn get_frame(state: State<'_, AppState>, id: i64) -> Result<Option<FrameDto>, String> {
    let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    let frame = pipeline.store().get_frame(id).map_err(err)?;
    Ok(frame.map(|f| frame_dto(&state.data_dir, f)))
}

#[tauri::command]
pub fn delete_frame(app: AppHandle, state: State<'_, AppState>, id: i64) -> Result<bool, String> {
    let rel_path = {
        let mut pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
        pipeline.store_mut().delete_frame(id).map_err(err)?
    };
    match rel_path {
        Some(rel) => {
            let _ = std::fs::remove_file(state.data_dir.join(rel));
            emit_status(&app);
            Ok(true)
        }
        None => Ok(false),
    }
}

#[tauri::command]
pub fn get_apps(state: State<'_, AppState>) -> Result<Vec<AppStat>, String> {
    let interval = state.settings_snapshot().capture_interval_secs;
    let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    pipeline.store().app_stats(interval).map_err(err)
}

#[derive(Serialize)]
pub struct ActivityDto {
    pub totals: Totals,
    pub apps: Vec<AppStat>,
    pub hourly: Vec<HourlyActivity>,
    /// Frames captured in the last 24h (search-browse total).
    pub frames_last_24h: i64,
    /// Estimated active screen time today: frames × capture interval.
    /// A floor — static-screen time is diff-skipped and uncounted.
    pub estimated_active_today_ms: i64,
    pub capture_interval_secs: u32,
}

#[tauri::command]
pub fn get_activity(state: State<'_, AppState>) -> Result<ActivityDto, String> {
    let interval = state.settings_snapshot().capture_interval_secs;
    let now = now_ms();
    let day_start_utc = now - now.rem_euclid(86_400_000);
    let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    let store = pipeline.store();
    let totals = store.totals().map_err(err)?;
    let apps = store.app_stats(interval).map_err(err)?;
    let hourly = store.hourly_activity(Some(now - 86_400_000)).map_err(err)?;
    let frames_last_24h = store
        .search("", None, Some(now - 86_400_000), None, 1, SortOrder::Newest)
        .map_err(err)?
        .total;
    let frames_today = store
        .search("", None, Some(day_start_utc), None, 1, SortOrder::Newest)
        .map_err(err)?
        .total;
    Ok(ActivityDto {
        totals,
        apps,
        hourly,
        frames_last_24h,
        estimated_active_today_ms: frames_today * interval as i64 * 1000,
        capture_interval_secs: interval,
    })
}

#[derive(Serialize)]
pub struct StorageStatsDto {
    pub frame_count: i64,
    pub approx_words: i64,
    /// Sum of stored WebP bytes (from the DB, no stat-ing files).
    pub image_bytes: i64,
    /// Database file size on disk (main file; WAL excluded).
    pub db_bytes: u64,
    pub data_dir: String,
    pub db_path: String,
    pub retention_days: u32,
    pub max_disk_bytes: u64,
}

#[tauri::command]
pub fn get_storage_stats(state: State<'_, AppState>) -> Result<StorageStatsDto, String> {
    let settings = state.settings_snapshot();
    let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
    let totals = pipeline.store().totals().map_err(err)?;
    Ok(StorageStatsDto {
        frame_count: totals.frame_count,
        approx_words: totals.approx_words,
        image_bytes: totals.image_bytes,
        db_bytes: std::fs::metadata(&state.db_path)
            .map(|m| m.len())
            .unwrap_or(0),
        data_dir: state.data_dir.to_string_lossy().to_string(),
        db_path: state.db_path.to_string_lossy().to_string(),
        retention_days: settings.retention_days,
        max_disk_bytes: settings.max_disk_bytes,
    })
}

#[tauri::command]
pub fn prune_now(app: AppHandle, state: State<'_, AppState>) -> Result<usize, String> {
    let deleted = {
        let mut pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
        pipeline.prune(now_ms()).map_err(err)?
    };
    emit_status(&app);
    Ok(deleted)
}

/// Panic wipe. The UI enforces a two-step confirm (checkbox + typed
/// WIPE); the backend independently requires `confirm == true` so a
/// stray invoke can never erase the vault.
#[tauri::command]
pub fn wipe_all(
    app: AppHandle,
    state: State<'_, AppState>,
    confirm: bool,
) -> Result<usize, String> {
    if !confirm {
        return Err("wipe requires confirm=true".to_string());
    }
    let paths = {
        let mut pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
        pipeline.store_mut().wipe_all().map_err(err)?
    };
    let count = paths.len();
    for rel in &paths {
        let _ = std::fs::remove_file(state.data_dir.join(rel));
    }
    if let Ok(mut runtime) = state.runtime.lock() {
        runtime.last_frame_id = None;
        runtime.last_capture_ms = None;
    }
    emit_status(&app);
    Ok(count)
}

/// Built-in sensitive patterns, for the Privacy view list.
#[tauri::command]
pub fn get_sensitive_patterns() -> Vec<String> {
    BUILTIN_SENSITIVE.iter().map(|s| s.to_string()).collect()
}

/// Fallback image route if the asset protocol is unavailable (e.g.
/// scope misconfiguration): base64 data URL of the frame WebP. The UI
/// tries convertFileSrc first and only calls this on <img> error.
#[tauri::command]
pub fn get_frame_image_data_url(state: State<'_, AppState>, id: i64) -> Result<String, String> {
    let frame = {
        let pipeline = state.pipeline.lock().map_err(|_| "state poisoned")?;
        pipeline.store().get_frame(id).map_err(err)?
    }
    .ok_or_else(|| format!("frame {id} not found"))?;
    let bytes = std::fs::read(state.data_dir.join(&frame.image_rel_path))
        .map_err(|e| format!("could not read frame image: {e}"))?;
    Ok(format!("data:image/webp;base64,{}", base64_encode(&bytes)))
}

/// Minimal standard-alphabet base64 (avoids a dependency for one call).
fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Open the data directory in the OS file manager.
#[tauri::command]
pub fn open_data_dir(state: State<'_, AppState>) -> Result<(), String> {
    let dir = &state.data_dir;
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(dir);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(dir);
        c
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(dir);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open data dir: {e}"))
}

#[cfg(test)]
mod tests {
    use super::base64_encode;

    #[test]
    fn base64_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }
}
