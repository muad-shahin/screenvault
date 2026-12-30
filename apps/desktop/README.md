# ScreenVault — Desktop (Tauri v2 + SvelteKit)

Dark Glass UI over `screenvault-core`: Timeline (search drawer, stage
with OCR word overlay, filmstrip), Activity, Privacy, Settings. See the
root README for features, architecture, and limitations.

## Run

```sh
npm install
npm run tauri dev    # full app (Windows: real capture/OCR; Linux: demo mode)
npm run dev          # browser only, mock backend, http://127.0.0.1:1420
npm run tauri build  # release bundle
```

Demo mode: non-Windows builds always use synthetic capture/OCR/foreground
providers and seed ~60 frames into an empty DB. On Windows, set
`SCREENVAULT_DEMO=1` for the same; production Windows never seeds.

## Verify

```sh
npm run check        # svelte-check
npm run build        # static SPA build
cargo check -p screenvault-desktop --all-targets   # backend (stub .pc on headless Linux)
cargo clippy -p screenvault-desktop --all-targets -- -D warnings
```

## IPC contract

Commands (Rust `src-tauri/src/commands.rs` ↔ TS `src/lib/api.ts`):
`get_status`, `set_paused`, `pause_for`, `get_settings`, `save_settings`
(returns hotkey registration status), `search_frames`, `list_frames`,
`get_timeline`, `get_frame`, `delete_frame`, `get_apps`, `get_activity`,
`get_storage_stats`, `prune_now`, `wipe_all` (requires `confirm=true`),
`get_sensitive_patterns`, `get_frame_image_data_url` (asset-protocol
fallback), `open_data_dir`.
Events: `frame-captured`, `status-changed`, `focus-search`,
`hotkey-status`.
