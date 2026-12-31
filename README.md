** Official Website & Live Demo:** [https://screenvault-web.vercel.app](https://screenvault-web.vercel.app)

# ScreenVault

**100% local visual screen memory.** ScreenVault periodically captures your
primary monitor, skips unchanged and sensitive frames, stores lossy WebP
images, OCRs them with the native Windows engine (Arabic + English, zero
model downloads), and makes every word you have seen searchable through
SQLite FTS5 â€” from a Dark Glass timeline UI summoned with `Ctrl+Shift+R`.

Zero network at runtime: no HTTP client is linked, no telemetry, no font or
model downloads. Your screen history never leaves the device.

## Features

- **Capture pipeline** â€” primary monitor every 2/3/5/10s (default 3s),
  perceptual frame-diff skip (32Ã—18 luma fingerprint, default 1.5%
  threshold), downscale to â‰¤1920px wide, lossy WebP (quality 60â€“90,
  default 75) via the pure-Rust `image-webp` codec.
- **Privacy guard before pixels** â€” foreground app/title is checked
  *before* capture. Built-in sensitive list (password managers, private
  browsing, banking, credential prompts) plus your own blacklist: a
  skipped window leaves no image, no OCR text, no title in the database.
- **Native OCR** â€” `Windows.Media.Ocr` from your profile languages, so
  Arabic and English work with whatever language packs you have installed.
  Word bounding boxes are stored normalized, powering match highlighting
  and click/drag Select Text copy on the screenshot.
- **Search** â€” SQLite FTS5 (`unicode61 remove_diacritics 2`) over a
  normalized shadow column: Arabic harakat/tatweel are stripped and alef
  variants folded, so unvocalized queries match vocalized text. Prefix
  terms, `"quoted phrases"`, app/date filters, Newest/Relevance sort,
  `<mark>` snippets, and the measured search time shown in the UI.
- **Timeline UI** â€” matches drawer, glass HUD (Copy All Text / Select
  Text / Delete Frame), filmstrip with per-app color segments, hover
  previews, drag scrubbing, 1h/6h/24h zoom, arrow-key stepping.
- **Activity** â€” active-time estimate, frames/words indexed, disk
  footprint, per-app breakdown, hourly chart. All computed locally.
- **Retention** â€” 7/14/30/90 days and a 2â€“50 GB disk cap (oldest pruned
  first), pruned on startup and hourly; panic wipe with two-step confirm.
- **Tray + hotkey** â€” close-to-tray, Pause 15m/1h/Resume, configurable
  global hotkey (default `Ctrl+Shift+R`, automatic `Ctrl+Shift+V`
  fallback with a visible badge if the OS refuses the chord),
  launch-at-startup via the HKCU Run key.

## Architecture

```
â”Œâ”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ apps/desktop (Tauri v2) â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”
â”‚  SvelteKit Dark Glass UI â”€â”€IPC commands/eventsâ”€â”€ Rust shell                    â”‚
â”‚  Timeline/Activity/Privacy/Settings              tray â€¢ global hotkey          â”‚
â”‚  (browser mock backend for standalone dev)       capture worker thread         â”‚
â””â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”¬â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”˜
                                                   â”‚ screenvault-core
â”Œâ”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â–¼â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”
â”‚  pipeline: foreground â†’ privacy guard â†’ capture â†’ diff â†’ encode â†’ OCR â†’ store  â”‚
â”‚  traits:   ForegroundProvider  CaptureProvider  OcrProvider  FrameStore        â”‚
â”‚  real:     Win32               xcap             Windows.Media.Ocr  SQLite+FTS5  â”‚
â”‚  demo:     rotating mock apps  gradient frames  Arabic/English mock  (same DB)  â”‚
â””â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”˜
   data dir:  screenvault.db (WAL, FTS5)  +  frames/YYYY-MM-DD/HH-MM-SS-mmm.webp
```

`crates/core` is platform-independent and fully testable headlessly; every
native piece sits behind a trait with a deterministic mock. The desktop
shell selects real providers on Windows and demo providers elsewhere (or
with `SCREENVAULT_DEMO=1`, which also seeds ~60 synthetic frames into an
empty database â€” never on a Windows production install unless set).

## Build on Windows

Prerequisites:

1. **Visual Studio Build Tools** with the "Desktop development with C++"
   workload (MSVC + Windows SDK).
2. **WebView2 Runtime** (preinstalled on Windows 11).
3. **Rust** via rustup with the MSVC toolchain: `rustup default stable-msvc`.
4. **Node 20+**: `winget install OpenJS.NodeJS.LTS`.

```powershell
cd apps\desktop
npm install
npm run tauri dev      # development
npm run tauri build    # release bundle (MSI/NSIS)
```

**Arabic OCR:** install the Arabic language pack with OCR support in
Windows **Settings â†’ Time & language â†’ Language & region** (add Arabic,
ensure the OCR / text recognition feature is installed). ScreenVault uses
your profile languages automatically; if no OCR-capable language is
installed, frames are still stored and searchable by app/title/time, and
the UI shows the OCR error with this guidance.

## Data location & privacy

Everything lives in the Tauri app data directory
(`%APPDATA%\com.screenvault.desktop` on Windows): `screenvault.db` plus
`frames/`. Frame images reach the webview through the asset protocol
scoped to that directory only. Logs never contain OCR text or window
titles. Delete everything any time from Privacy â†’ Panic wipe, or just
delete the folder.

## Development (Linux / browser)

```sh
cargo test -p screenvault-core --features storage   # core tests
cd apps/desktop && npm install && npm run dev       # UI with mock backend
```

On Linux the desktop crate builds in demo mode (storage + mock
capture/OCR/foreground, seeded synthetic frames, clearly logged) because
xcap's Linux backend needs PipeWire/X11 system libraries. `cargo check`
of the desktop crate on a box without webkit2gtk/gtk dev libraries works
with stub `.pc` files on `PKG_CONFIG_PATH` (check does not link).

## Honest limitations

- **Windows capture/OCR/foreground are compile-verified from Linux**
  (`cargo check --target x86_64-pc-windows-msvc` for core), not yet
  runtime-verified on a Windows machine. First Windows run should verify:
  capture quality/interval, Arabic OCR accuracy with your language pack,
  tray/hotkey behavior, autostart, and the installer bundle.
- **Search speed is measured, not magic:** at 10,000 frames in a debug
  build, typical searches measured **15â€“41 ms** (rare term 1.4 ms). The
  UI shows the actual elapsed ms for every query; no sub-5ms claim.
- **RAM < 45 MB is a design target, unmeasured** on Windows.
- SQLite is the `rusqlite` **bundled** C amalgamation (accepted
  exception, no system DLL needed); everything else native is pure Rust
  or OS APIs.
- **Fonts are system stacks** (Inter / IBM Plex Sans Arabic / JetBrains
  Mono when installed, else Segoe UI / Noto Sans Arabic / Cascadia) â€”
  zero webfont downloads, so exact typography varies by machine.
- Primary monitor only; active-time stats are estimates (frames Ã—
  interval â€” static-screen time is diff-skipped and uncounted); timed
  pauses are session-only (manual pause persists).
- A search issued mid-capture-tick waits for that tick (single pipeline
  mutex by design).

---

## Ø¨Ø§Ù„Ø¹Ø±Ø¨ÙŠØ©

**Ø°Ø§ÙƒØ±Ø© Ø¨ØµØ±ÙŠØ© Ù„Ù„Ø´Ø§Ø´Ø©ØŒ Ù…Ø­Ù„ÙŠØ© Ø¨Ø§Ù„ÙƒØ§Ù…Ù„.** ÙŠÙ„ØªÙ‚Ø· ScreenVault Ø´Ø§Ø´ØªÙƒ Ø§Ù„Ø£Ø³Ø§Ø³ÙŠØ©
Ø¯ÙˆØ±ÙŠÙ‹Ø§ØŒ ÙˆÙŠØªØ®Ø·Ù‰ Ø§Ù„Ø¥Ø·Ø§Ø±Ø§Øª ØºÙŠØ± Ø§Ù„Ù…ØªØºÙŠØ±Ø© ÙˆØ§Ù„Ø­Ø³Ø§Ø³Ø©ØŒ ÙˆÙŠØ®Ø²Ù† Ø§Ù„ØµÙˆØ± Ø¨ØµÙŠØºØ© WebPØŒ
ÙˆÙŠØªØ¹Ø±Ù Ø¹Ù„Ù‰ Ø§Ù„Ù†ØµÙˆØµ Ø¨Ù…Ø­Ø±Ùƒ ÙˆÙŠÙ†Ø¯ÙˆØ² Ø§Ù„Ø£ØµÙ„ÙŠ (Ø§Ù„Ø¹Ø±Ø¨ÙŠØ© ÙˆØ§Ù„Ø¥Ù†Ø¬Ù„ÙŠØ²ÙŠØ© Ø¯ÙˆÙ† ØªÙ†Ø²ÙŠÙ„ Ø£ÙŠ
Ù†Ù…Ø§Ø°Ø¬)ØŒ ÙˆÙŠØ¬Ø¹Ù„ ÙƒÙ„ ÙƒÙ„Ù…Ø© Ø±Ø£ÙŠØªÙ‡Ø§ Ù‚Ø§Ø¨Ù„Ø© Ù„Ù„Ø¨Ø­Ø« Ø¹Ø¨Ø± SQLite FTS5 â€” Ù…Ù† ÙˆØ§Ø¬Ù‡Ø©
Ø²Ù…Ù†ÙŠØ© Ø£Ù†ÙŠÙ‚Ø© ØªÙØ³ØªØ¯Ø¹Ù‰ Ø¨Ù€ `Ctrl+Shift+R`.

**Ø§Ù„Ø®ØµÙˆØµÙŠØ© Ø£ÙˆÙ„Ù‹Ø§:** Ù„Ø§ Ø´Ø¨ÙƒØ© Ø¥Ø·Ù„Ø§Ù‚Ù‹Ø§ â€” Ù„Ø§ Ø¹Ù…ÙŠÙ„ HTTPØŒ Ù„Ø§ ØªØªØ¨Ø¹ØŒ Ù„Ø§ ØªÙ†Ø²ÙŠÙ„
Ø®Ø·ÙˆØ· Ø£Ùˆ Ù†Ù…Ø§Ø°Ø¬. ÙŠÙÙØ­Øµ Ø§Ù„ØªØ·Ø¨ÙŠÙ‚ Ø§Ù„Ø£Ù…Ø§Ù…ÙŠ Ù‚Ø¨Ù„ Ø§Ù„ØªÙ‚Ø§Ø· Ø£ÙŠ Ø¨ÙƒØ³Ù„: Ù…Ø¯ÙŠØ±Ùˆ ÙƒÙ„Ù…Ø§Øª
Ø§Ù„Ù…Ø±ÙˆØ± ÙˆØ§Ù„ØªØµÙØ­ Ø§Ù„Ø®Ø§Øµ ÙˆØ§Ù„Ø¨Ù†ÙˆÙƒ ØªÙØªØ®Ø·Ù‰ ØªÙ…Ø§Ù…Ù‹Ø§ Ø¯ÙˆÙ† ØªØ®Ø²ÙŠÙ† Ø£ÙŠ Ø£Ø«Ø±ØŒ Ø¥Ø¶Ø§ÙØ© Ø¥Ù„Ù‰
Ù‚Ø§Ø¦Ù…Ø© Ø­Ø¸Ø± Ø®Ø§ØµØ© Ø¨Ùƒ. ÙƒÙ„ Ø§Ù„Ø¨ÙŠØ§Ù†Ø§Øª ÙÙŠ Ù…Ø¬Ù„Ø¯ Ù…Ø­Ù„ÙŠ ÙˆØ§Ø­Ø¯ ÙŠÙ…ÙƒÙ†Ùƒ Ø­Ø°ÙÙ‡ ÙÙŠ Ø£ÙŠ ÙˆÙ‚ØªØŒ
Ù…Ø¹ Ø²Ø± Ù…Ø³Ø­ ÙÙˆØ±ÙŠ Ø¨ØªØ£ÙƒÙŠØ¯ Ù…Ù† Ø®Ø·ÙˆØªÙŠÙ†.

**Ø§Ù„Ø¨Ø­Ø« Ø¨Ø§Ù„Ø¹Ø±Ø¨ÙŠØ©** ÙŠØ¹Ù…Ù„ Ù…Ø¹ Ø§Ù„ØªØ´ÙƒÙŠÙ„ ÙˆØ¨Ø¯ÙˆÙ†Ù‡: ØªÙØ²Ø§Ù„ Ø§Ù„Ø­Ø±ÙƒØ§Øª ÙˆØ§Ù„ØªØ·ÙˆÙŠÙ„
ÙˆØªÙÙˆØ­Ù‘Ø¯ ØµÙˆØ± Ø§Ù„Ø£Ù„Ù Ù‚Ø¨Ù„ Ø§Ù„ÙÙ‡Ø±Ø³Ø©ØŒ ÙØªØ¬Ø¯ Â«Ù…Ø±Ø­Ø¨Ø§Â» Ø­ØªÙ‰ Ù„Ùˆ Ø¸Ù‡Ø±Øª Â«Ù…ÙŽØ±Ù’Ø­ÙŽØ¨Ù‹Ø§Â» Ø¹Ù„Ù‰
Ø§Ù„Ø´Ø§Ø´Ø©. ÙŠØ¯Ø¹Ù… Ø§Ù„Ø¨Ø­Ø« Ø§Ù„Ø¨Ø§Ø¯Ø¦Ø§Øª ÙˆØ§Ù„Ø¹Ø¨Ø§Ø±Ø§Øª Ø§Ù„Ù…Ù‚ØªØ¨Ø³Ø© ÙˆØ§Ù„ØªØµÙÙŠØ© Ø­Ø³Ø¨ Ø§Ù„ØªØ·Ø¨ÙŠÙ‚
ÙˆØ§Ù„ØªØ§Ø±ÙŠØ®ØŒ ÙˆÙŠØ¹Ø±Ø¶ Ø²Ù…Ù† Ø§Ù„Ø¨Ø­Ø« Ø§Ù„ÙØ¹Ù„ÙŠ Ø§Ù„Ù…Ù‚Ø§Ø³ (Ù¡Ù¥â€“Ù¤Ù¡ Ù…Ù„Ù„ÙŠ Ø«Ø§Ù†ÙŠØ© Ø¹Ù†Ø¯ Ø¹Ø´Ø±Ø©
Ø¢Ù„Ø§Ù Ø¥Ø·Ø§Ø± ÙÙŠ Ø¨Ù†Ø§Ø¡ ØªØµØ­ÙŠØ­ÙŠ â€” Ø¯ÙˆÙ† Ø§Ø¯Ø¹Ø§Ø¡Ø§Øª Ù…Ø¨Ø§Ù„Øº ÙÙŠÙ‡Ø§).

**Ø§Ù„ØªØ«Ø¨ÙŠØª Ø¹Ù„Ù‰ ÙˆÙŠÙ†Ø¯ÙˆØ²:** Ø«Ø¨Ù‘Øª Ø£Ø¯ÙˆØ§Øª Ø¨Ù†Ø§Ø¡ Visual Studio (C++) ÙˆRust
(MSVC) ÙˆNode 20+ØŒ Ø«Ù… `npm install` Ùˆ`npm run tauri build` Ø¯Ø§Ø®Ù„
`apps\desktop`. Ù„Ù„ØªØ¹Ø±Ù Ø¹Ù„Ù‰ Ø§Ù„Ø¹Ø±Ø¨ÙŠØ©ØŒ Ø£Ø¶Ù Ø­Ø²Ù…Ø© Ø§Ù„Ù„ØºØ© Ø§Ù„Ø¹Ø±Ø¨ÙŠØ© Ù…Ø¹ Ù…ÙŠØ²Ø©
Ø§Ù„ØªØ¹Ø±Ù Ø§Ù„Ø¶ÙˆØ¦ÙŠ Ù…Ù† **Ø§Ù„Ø¥Ø¹Ø¯Ø§Ø¯Ø§Øª â† Ø§Ù„ÙˆÙ‚Øª ÙˆØ§Ù„Ù„ØºØ©**. Ù…Ù„Ø§Ø­Ø¸Ø© ØµØ§Ø¯Ù‚Ø©: Ø£Ø¬Ø²Ø§Ø¡
ÙˆÙŠÙ†Ø¯ÙˆØ² Ø§Ù„Ø£ØµÙ„ÙŠØ© Ù…ÙØªØ­Ù‚Ù‚ Ù…Ù†Ù‡Ø§ Ø¨Ø§Ù„ØªØ±Ø¬Ù…Ø© (compile) Ù…Ù† Ù„ÙŠÙ†ÙƒØ³ØŒ ÙˆÙ„Ù… ØªÙØ®ØªØ¨Ø± Ø¨Ø¹Ø¯
Ø¹Ù„Ù‰ Ø¬Ù‡Ø§Ø² ÙˆÙŠÙ†Ø¯ÙˆØ² ÙØ¹Ù„ÙŠ.

