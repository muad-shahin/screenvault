

https://github.com/user-attachments/assets/5e561400-ef37-4005-a774-886aca9c1c7f

# ScreenVault


https://github.com/user-attachments/assets/5415da94-276c-4251-9f94-a7b1e9fd4e19




**100% local visual screen memory.** ScreenVault periodically captures your
primary monitor, skips unchanged and sensitive frames, stores lossy WebP
images, OCRs them with the native Windows engine (Arabic + English, zero
model downloads), and makes every word you have seen searchable through
SQLite FTS5 — from a Dark Glass timeline UI summoned with `Ctrl+Shift+R`.

Zero network at runtime: no HTTP client is linked, no telemetry, no font or
model downloads. Your screen history never leaves the device.

## Features

- **Capture pipeline** — primary monitor every 2/3/5/10s (default 3s),
  perceptual frame-diff skip (32×18 luma fingerprint, default 1.5%
  threshold), downscale to ≤1920px wide, lossy WebP (quality 60–90,
  default 75) via the pure-Rust `image-webp` codec.
- **Privacy guard before pixels** — foreground app/title is checked
  *before* capture. Built-in sensitive list (password managers, private
  browsing, banking, credential prompts) plus your own blacklist: a
  skipped window leaves no image, no OCR text, no title in the database.
- **Native OCR** — `Windows.Media.Ocr` from your profile languages, so
  Arabic and English work with whatever language packs you have installed.
  Word bounding boxes are stored normalized, powering match highlighting
  and click/drag Select Text copy on the screenshot.
- **Search** — SQLite FTS5 (`unicode61 remove_diacritics 2`) over a
  normalized shadow column: Arabic harakat/tatweel are stripped and alef
  variants folded, so unvocalized queries match vocalized text. Prefix
  terms, `"quoted phrases"`, app/date filters, Newest/Relevance sort,
  `<mark>` snippets, and the measured search time shown in the UI.
- **Timeline UI** — matches drawer, glass HUD (Copy All Text / Select
  Text / Delete Frame), filmstrip with per-app color segments, hover
  previews, drag scrubbing, 1h/6h/24h zoom, arrow-key stepping.
- **Activity** — active-time estimate, frames/words indexed, disk
  footprint, per-app breakdown, hourly chart. All computed locally.
- **Retention** — 7/14/30/90 days and a 2–50 GB disk cap (oldest pruned
  first), pruned on startup and hourly; panic wipe with two-step confirm.
- **Tray + hotkey** — close-to-tray, Pause 15m/1h/Resume, configurable
  global hotkey (default `Ctrl+Shift+R`, automatic `Ctrl+Shift+V`
  fallback with a visible badge if the OS refuses the chord),
  launch-at-startup via the HKCU Run key.

## Architecture

```
┌──────────────────────────── apps/desktop (Tauri v2) ───────────────────────────┐
│  SvelteKit Dark Glass UI ──IPC commands/events── Rust shell                    │
│  Timeline/Activity/Privacy/Settings              tray • global hotkey          │
│  (browser mock backend for standalone dev)       capture worker thread         │
└──────────────────────────────────────────────────┬─────────────────────────────┘
                                                   │ screenvault-core
┌──────────────────────────────────────────────────▼─────────────────────────────┐
│  pipeline: foreground → privacy guard → capture → diff → encode → OCR → store  │
│  traits:   ForegroundProvider  CaptureProvider  OcrProvider  FrameStore        │
│  real:     Win32               xcap             Windows.Media.Ocr  SQLite+FTS5  │
│  demo:     rotating mock apps  gradient frames  Arabic/English mock  (same DB)  │
└────────────────────────────────────────────────────────────────────────────────┘
   data dir:  screenvault.db (WAL, FTS5)  +  frames/YYYY-MM-DD/HH-MM-SS-mmm.webp
```

`crates/core` is platform-independent and fully testable headlessly; every
native piece sits behind a trait with a deterministic mock. The desktop
shell selects real providers on Windows and demo providers elsewhere (or
with `SCREENVAULT_DEMO=1`, which also seeds ~60 synthetic frames into an
empty database — never on a Windows production install unless set).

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
Windows **Settings → Time & language → Language & region** (add Arabic,
ensure the OCR / text recognition feature is installed). ScreenVault uses
your profile languages automatically; if no OCR-capable language is
installed, frames are still stored and searchable by app/title/time, and
the UI shows the OCR error with this guidance.

## Data location & privacy

Everything lives in the Tauri app data directory
(`%APPDATA%\com.screenvault.desktop` on Windows): `screenvault.db` plus
`frames/`. Frame images reach the webview through the asset protocol
scoped to that directory only. Logs never contain OCR text or window
titles. Delete everything any time from Privacy → Panic wipe, or just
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
  build, typical searches measured **15–41 ms** (rare term 1.4 ms). The
  UI shows the actual elapsed ms for every query; no sub-5ms claim.
- **RAM < 45 MB is a design target, unmeasured** on Windows.
- SQLite is the `rusqlite` **bundled** C amalgamation (accepted
  exception, no system DLL needed); everything else native is pure Rust
  or OS APIs.
- **Fonts are system stacks** (Inter / IBM Plex Sans Arabic / JetBrains
  Mono when installed, else Segoe UI / Noto Sans Arabic / Cascadia) —
  zero webfont downloads, so exact typography varies by machine.
- Primary monitor only; active-time stats are estimates (frames ×
  interval — static-screen time is diff-skipped and uncounted); timed
  pauses are session-only (manual pause persists).
- A search issued mid-capture-tick waits for that tick (single pipeline
  mutex by design).

---

## بالعربية

**ذاكرة بصرية للشاشة، محلية بالكامل.** يلتقط ScreenVault شاشتك الأساسية
دوريًا، ويتخطى الإطارات غير المتغيرة والحساسة، ويخزن الصور بصيغة WebP،
ويتعرف على النصوص بمحرك ويندوز الأصلي (العربية والإنجليزية دون تنزيل أي
نماذج)، ويجعل كل كلمة رأيتها قابلة للبحث عبر SQLite FTS5 — من واجهة
زمنية أنيقة تُستدعى بـ `Ctrl+Shift+R`.

**الخصوصية أولًا:** لا شبكة إطلاقًا — لا عميل HTTP، لا تتبع، لا تنزيل
خطوط أو نماذج. يُفحص التطبيق الأمامي قبل التقاط أي بكسل: مديرو كلمات
المرور والتصفح الخاص والبنوك تُتخطى تمامًا دون تخزين أي أثر، إضافة إلى
قائمة حظر خاصة بك. كل البيانات في مجلد محلي واحد يمكنك حذفه في أي وقت،
مع زر مسح فوري بتأكيد من خطوتين.

**البحث بالعربية** يعمل مع التشكيل وبدونه: تُزال الحركات والتطويل
وتُوحّد صور الألف قبل الفهرسة، فتجد «مرحبا» حتى لو ظهرت «مَرْحَبًا» على
الشاشة. يدعم البحث البادئات والعبارات المقتبسة والتصفية حسب التطبيق
والتاريخ، ويعرض زمن البحث الفعلي المقاس (١٥–٤١ مللي ثانية عند عشرة
آلاف إطار في بناء تصحيحي — دون ادعاءات مبالغ فيها).

**التثبيت على ويندوز:** ثبّت أدوات بناء Visual Studio (C++) وRust
(MSVC) وNode 20+، ثم `npm install` و`npm run tauri build` داخل
`apps\desktop`. للتعرف على العربية، أضف حزمة اللغة العربية مع ميزة
التعرف الضوئي من **الإعدادات ← الوقت واللغة**. ملاحظة صادقة: أجزاء
ويندوز الأصلية مُتحقق منها بالترجمة (compile) من لينكس، ولم تُختبر بعد
على جهاز ويندوز فعلي.
