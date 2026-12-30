//! ScreenVault desktop shell (Tauri v2).
//!
//! Thin layer over `screenvault-core`: a capture worker thread running
//! the core pipeline on the configured interval, a system tray
//! (close-to-tray), a global search hotkey with fallback chord, and
//! the IPC commands in `commands.rs` wiring the SvelteKit Dark Glass
//! UI to SQLite+FTS5 search.
//!
//! Modes:
//! - Windows (production): xcap capture, native Windows OCR
//!   (Arabic + English from the user's language packs), Win32
//!   foreground detection, privacy guard before pixels.
//! - Non-Windows or `SCREENVAULT_DEMO=1`: demo providers + seeded
//!   synthetic frames, clearly logged. No real screen is read.
//!
//! Zero network at runtime: no HTTP client is linked, fonts are system
//! stacks, and frame images reach the webview through the asset
//! protocol scoped to the app data directory.

mod autostart;
mod commands;
mod hotkey;
mod providers;
mod seed;
mod state;

use screenvault_core::pipeline::{CapturePipeline, TickOutcome};
use screenvault_core::storage::{FrameStore, SqliteStore};
use screenvault_core::types::now_ms;
use state::{AppState, HotkeyStatus, Runtime};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// Show + focus the main window and ask the frontend to focus search.
/// Shared by the global hotkey and tray "Open ScreenVault".
pub fn summon_main_window(app: &AppHandle, focus_search: bool) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    if focus_search {
        let _ = app.emit("focus-search", ());
    }
}

/// (Re)register the configured global hotkey. On refusal (another app
/// owns the chord) try the fallback `Ctrl+Shift+V`; the outcome is
/// stored in runtime state, emitted as `hotkey-status`, and returned
/// by `save_settings`/`get_status` for the Settings badge. Stored
/// settings are never rewritten. Never panics, never blocks startup.
pub fn register_hotkey(app: &AppHandle) {
    let state = app.state::<AppState>();
    let requested = state.settings_snapshot().hotkey;

    if let Ok(mut runtime) = state.runtime.lock() {
        if let Some(previous) = runtime.registered_shortcut.take() {
            let _ = app.global_shortcut().unregister(previous);
        }
    }

    let mut status = HotkeyStatus {
        requested: requested.clone(),
        registered: None,
        using_fallback: false,
        error: None,
    };

    let attempt =
        |app: &AppHandle, chord: &str| -> Result<tauri_plugin_global_shortcut::Shortcut, String> {
            let shortcut = hotkey::parse_hotkey(chord)?;
            app.global_shortcut()
                .register(shortcut)
                .map_err(|e| e.to_string())?;
            Ok(shortcut)
        };

    match attempt(app, &requested) {
        Ok(shortcut) => {
            status.registered = Some(requested.clone());
            if let Ok(mut runtime) = state.runtime.lock() {
                runtime.registered_shortcut = Some(shortcut);
            }
        }
        Err(primary_error) => {
            if requested.eq_ignore_ascii_case(hotkey::FALLBACK_HOTKEY) {
                status.error = Some(primary_error);
            } else {
                match attempt(app, hotkey::FALLBACK_HOTKEY) {
                    Ok(shortcut) => {
                        status.registered = Some(hotkey::FALLBACK_HOTKEY.to_string());
                        status.using_fallback = true;
                        status.error = Some(primary_error);
                        if let Ok(mut runtime) = state.runtime.lock() {
                            runtime.registered_shortcut = Some(shortcut);
                        }
                    }
                    Err(fallback_error) => {
                        status.error = Some(format!(
                            "{requested} refused ({primary_error}); fallback {} also refused ({fallback_error})",
                            hotkey::FALLBACK_HOTKEY
                        ));
                    }
                }
            }
        }
    }

    eprintln!(
        "[screenvault] hotkey requested={} registered={:?} fallback={}",
        status.requested, status.registered, status.using_fallback
    );
    if let Ok(mut runtime) = state.runtime.lock() {
        runtime.hotkey_status = status.clone();
    }
    let _ = app.emit("hotkey-status", status);
    commands::emit_status(app);
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open ScreenVault", true, None::<&str>)?;
    let pause_15 = MenuItem::with_id(app, "pause_15", "Pause 15m", true, None::<&str>)?;
    let pause_60 = MenuItem::with_id(app, "pause_60", "Pause 1h", true, None::<&str>)?;
    let resume = MenuItem::with_id(app, "resume", "Resume", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open, &separator, &pause_15, &pause_60, &resume, &separator, &quit,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("ScreenVault — local screen memory")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => summon_main_window(app, true),
            "pause_15" => pause_for_minutes(app, 15),
            "pause_60" => pause_for_minutes(app, 60),
            "resume" => resume_capture(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                summon_main_window(tray.app_handle(), true);
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn pause_for_minutes(app: &AppHandle, minutes: i64) {
    let state = app.state::<AppState>();
    if let Ok(mut runtime) = state.runtime.lock() {
        runtime.paused_until_ms = Some(now_ms() + minutes * 60_000);
    }
    commands::emit_status(app);
}

fn resume_capture(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(mut runtime) = state.runtime.lock() {
        runtime.paused_until_ms = None;
    }
    // Also clear a persisted manual pause so Resume always means resume.
    let mut settings = state.settings_snapshot();
    if settings.paused {
        settings.paused = false;
        if let Ok(mut pipeline) = state.pipeline.lock() {
            let _ = pipeline.store_mut().save_settings(&settings);
            pipeline.update_settings(settings);
        }
    }
    commands::emit_status(app);
}

/// Capture worker: tick the pipeline on the configured interval
/// (settings are re-read every loop, so changes live-reload), prune on
/// startup and hourly, emit `frame-captured` / `status-changed`.
fn spawn_capture_worker(app: AppHandle) {
    std::thread::Builder::new()
        .name("screenvault-capture".into())
        .spawn(move || {
            let state = app.state::<AppState>();
            // Startup prune before the first tick.
            if let Ok(mut pipeline) = state.pipeline.lock() {
                match pipeline.prune(now_ms()) {
                    Ok(n) if n > 0 => eprintln!("[screenvault] startup prune deleted {n} frames"),
                    Ok(_) => {}
                    Err(e) => eprintln!("[screenvault] startup prune failed: {e}"),
                }
            }
            let mut last_tick = Instant::now() - Duration::from_secs(3600);
            let mut last_prune = Instant::now();
            let mut was_paused = false;
            loop {
                std::thread::sleep(Duration::from_millis(250));
                let settings = state.settings_snapshot();
                let interval = Duration::from_secs(settings.capture_interval_secs.max(1) as u64);
                let (paused, _) = state.effective_paused(now_ms());
                if paused != was_paused {
                    was_paused = paused;
                    commands::emit_status(&app);
                }
                if paused || last_tick.elapsed() < interval {
                    continue;
                }
                last_tick = Instant::now();

                let report = {
                    let Ok(mut pipeline) = state.pipeline.lock() else {
                        continue;
                    };
                    pipeline.tick()
                };
                match report {
                    Ok(report) => match report.outcome {
                        TickOutcome::Captured {
                            frame_id,
                            ocr_error,
                        } => {
                            if let Ok(mut runtime) = state.runtime.lock() {
                                runtime.last_frame_id = Some(frame_id);
                                runtime.last_capture_ms = Some(now_ms());
                                runtime.last_error = ocr_error;
                            }
                            let _ = app.emit(
                                "frame-captured",
                                serde_json::json!({ "frame_id": frame_id }),
                            );
                            commands::emit_status(&app);
                        }
                        TickOutcome::SkippedPrivacy(reason) => {
                            eprintln!("[screenvault] tick skipped (privacy): {reason}");
                        }
                        TickOutcome::SkippedStatic { .. } | TickOutcome::Paused => {}
                    },
                    Err(e) => {
                        eprintln!("[screenvault] capture tick failed: {e}");
                        if let Ok(mut runtime) = state.runtime.lock() {
                            runtime.last_error = Some(e.to_string());
                        }
                        commands::emit_status(&app);
                    }
                }

                if last_prune.elapsed() >= Duration::from_secs(3600) {
                    last_prune = Instant::now();
                    if let Ok(mut pipeline) = state.pipeline.lock() {
                        if let Err(e) = pipeline.prune(now_ms()) {
                            eprintln!("[screenvault] hourly prune failed: {e}");
                        }
                    }
                }
            }
        })
        .expect("spawn capture worker");
}

pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        summon_main_window(app, true);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let handle = app.handle().clone();
            // App data dir holds screenvault.db + frames/. (Tauri's
            // app_data_dir is already app-specific, e.g.
            // %APPDATA%\com.screenvault.desktop on Windows.)
            let data_dir = handle
                .path()
                .app_data_dir()
                .expect("app data dir must resolve");
            std::fs::create_dir_all(data_dir.join("frames"))?;
            let db_path = data_dir.join("screenvault.db");

            // Asset protocol: only this directory, recursively. The
            // static scope in tauri.conf.json ($APPDATA/**) is the
            // backstop; this runtime grant is authoritative.
            let _ = handle
                .asset_protocol_scope()
                .allow_directory(&data_dir, true);

            let demo_mode =
                cfg!(not(windows)) || std::env::var("SCREENVAULT_DEMO").is_ok_and(|v| v == "1");
            if demo_mode {
                eprintln!(
                    "[screenvault] demo mode ON ({}); data dir: {}",
                    if cfg!(windows) {
                        "SCREENVAULT_DEMO=1"
                    } else {
                        "non-Windows build"
                    },
                    data_dir.display()
                );
            }

            let mut store = SqliteStore::open(&db_path)
                .unwrap_or_else(|e| panic!("open {}: {e}", db_path.display()));
            let settings = store
                .load_settings()
                .ok()
                .flatten()
                .unwrap_or_default()
                .clamped();

            // Seed synthetic frames only into an empty demo database.
            if demo_mode {
                let empty = store.totals().map(|t| t.frame_count == 0).unwrap_or(false);
                if empty {
                    match seed::seed_demo_frames(&mut store, &data_dir, now_ms()) {
                        Ok(n) => eprintln!("[screenvault] seeded {n} demo frames"),
                        Err(e) => eprintln!("[screenvault] demo seed failed: {e}"),
                    }
                }
            }

            let (capture, ocr, foreground) = providers::build_providers(demo_mode);
            let pipeline = CapturePipeline::new(
                capture,
                ocr,
                foreground,
                store,
                data_dir.clone(),
                settings.clone(),
            );
            app.manage(AppState {
                pipeline: Mutex::new(pipeline),
                runtime: Mutex::new(Runtime::default()),
                data_dir,
                db_path,
                demo_mode,
            });

            // Re-assert the autostart preference (exe path may have
            // moved since it was set). Failure is logged, not fatal.
            if settings.launch_at_startup {
                if let Err(e) = autostart::set_launch_at_startup(true) {
                    eprintln!("[screenvault] autostart re-assert failed: {e}");
                }
            }

            build_tray(&handle)?;
            register_hotkey(&handle);
            spawn_capture_worker(handle);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Close hides to tray; Quit lives in the tray menu. Capture
            // keeps running while hidden — that is the point of the app.
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::set_paused,
            commands::pause_for,
            commands::get_settings,
            commands::save_settings,
            commands::search_frames,
            commands::list_frames,
            commands::get_timeline,
            commands::get_frame,
            commands::delete_frame,
            commands::get_apps,
            commands::get_activity,
            commands::get_storage_stats,
            commands::prune_now,
            commands::wipe_all,
            commands::get_sensitive_patterns,
            commands::get_frame_image_data_url,
            commands::open_data_dir,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ScreenVault");
}
