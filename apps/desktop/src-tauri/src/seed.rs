//! Synthetic demo data: ~60 frames over the past 24h across five apps,
//! with generated gradient WebP images and Arabic/English OCR text +
//! word boxes, so the full UI is demoable without a real screen.
//!
//! Seeding happens ONLY when the database is empty AND (demo mode is on:
//! non-Windows build, or `SCREENVAULT_DEMO=1`). A Windows production
//! install never seeds unless the env var is explicitly set. The same
//! templates drive the browser mock backend's shape (see
//! `apps/desktop/src/lib/mock.ts`), so both demos look alike.

use screenvault_core::encode::{encode_webp, frame_rel_path};
use screenvault_core::error::Result;
use screenvault_core::storage::SqliteStore;
use screenvault_core::types::{FrameRecord, WordBox};
use std::path::Path;

pub struct DemoApp {
    pub process: &'static str,
    pub display: &'static str,
    /// RGB accent used for the generated frame's header band.
    pub accent: (u8, u8, u8),
    pub titles: &'static [&'static str],
    pub texts: &'static [&'static str],
}

pub const DEMO_APPS: &[DemoApp] = &[
    DemoApp {
        process: "Code.exe",
        display: "Code",
        accent: (37, 99, 235),
        titles: &[
            "pipeline.rs — screenvault — Visual Studio Code",
            "storage.rs — screenvault — Visual Studio Code",
            "main.rs — arabic-dictation — Visual Studio Code",
        ],
        texts: &[
            "fn tick pipeline capture diff encode ocr store\nprivacy guard runs before pixels are captured\nerror[E0308]: mismatched types expected i64 found u32\nمرحبا بالعالم هذا اختبار للبحث العربي",
            "SELECT snippet frames_fts mark highlight\nunicode61 remove_diacritics Arabic normalization\nsearch elapsed measured milliseconds benchmark\nالبحث بالعربية يعمل مع التشكيل وبدونه",
            "cargo test clippy warnings denied all targets\nWebP lossy VP8 quality seventy five default\nframe diff threshold one point five percent\nتخزين محلي بالكامل بدون أي اتصال بالشبكة",
        ],
    },
    DemoApp {
        process: "chrome.exe",
        display: "Chrome",
        accent: (245, 158, 11),
        titles: &[
            "SQLite FTS5 Extension — Google Chrome",
            "Windows.Media.Ocr Namespace — Google Chrome",
            "أخبار التقنية اليوم — Google Chrome",
        ],
        texts: &[
            "FTS5 full text search bm25 ranking snippet\nprefix queries phrase queries column filters\nexternal content tables triggers keep index synced\nتوثيق قاعدة البيانات والبحث النصي الكامل",
            "OcrEngine TryCreateFromUserProfileLanguages\nArabic language pack Windows Settings time language\nrecognize async word bounding boxes normalized\nالتعرف الضوئي على الحروف العربية والإنجليزية",
            "الذكاء الاصطناعي يغير طريقة العمل اليومية\nأدوات محلية تحافظ على خصوصية المستخدم\nلا يتم إرسال أي بيانات إلى الخوادم الخارجية\nLocal first software privacy by design",
        ],
    },
    DemoApp {
        process: "WINWORD.EXE",
        display: "Word",
        accent: (29, 78, 216),
        titles: &[
            "تقرير المشروع الربع سنوي.docx — Word",
            "Meeting notes December.docx — Word",
            "خطة الإطلاق النهائية.docx — Word",
        ],
        texts: &[
            "تقرير المشروع الربع سنوي النتائج والتوصيات\nارتفعت الإنتاجية بنسبة ملحوظة هذا الربع\nالخطوات التالية تشمل تحسين تجربة المستخدم\nQuarterly report summary and recommendations",
            "Meeting notes action items owners deadlines\nlaunch checklist documentation translation review\nbudget approved hiring plan next quarter\nمحضر الاجتماع والمهام المتفق عليها",
            "خطة الإطلاق النهائية الجدول الزمني والمسؤوليات\nمراجعة الترجمة العربية قبل النشر الرسمي\nاختبار الأداء على أجهزة متوسطة المواصفات\nRelease plan timeline owners and risks",
        ],
    },
    DemoApp {
        process: "WindowsTerminal.exe",
        display: "Windows Terminal",
        accent: (16, 185, 129),
        titles: &[
            "PowerShell — screenvault",
            "PowerShell — cargo tauri build",
            "Ubuntu — ~/projects",
        ],
        texts: &[
            "cargo test workspace forty nine tests passed\nclippy clean no warnings storage feature enabled\nbenchmark search ten thousand frames measured\nتم بناء المشروع بنجاح دون أخطاء",
            "npm run build vite sveltekit adapter static\ntauri bundle msi installer windows target\nsigning certificate timestamp server configured\nحزمة التثبيت جاهزة للتجربة على ويندوز",
            "git status branch main working tree clean\ncommit pipeline privacy guard before capture\npush origin main enumerate objects done\nسجل التغييرات محفوظ في المستودع المحلي",
        ],
    },
    DemoApp {
        process: "Obsidian.exe",
        display: "Obsidian",
        accent: (139, 92, 246),
        titles: &[
            "أفكار المشروع — Obsidian",
            "Reading list — Obsidian",
            "يوميات التعلم — Obsidian",
        ],
        texts: &[
            "أفكار المشروع ذاكرة بصرية للشاشة بالكامل\nبحث فوري في كل ما ظهر على الشاشة سابقا\nخصوصية تامة البيانات لا تغادر الجهاز أبدا\nVisual memory search everything you saw",
            "Reading list local first software design\nSQLite as application file format essay\nCRDT sync without servers research notes\nقائمة القراءة حول البرمجيات المحلية",
            "يوميات التعلم ملاحظات حول اللغة العربية\nممارسة الكتابة اليومية تحسن الأسلوب تدريجيا\nمراجعة المفردات الجديدة كل أسبوع بانتظام\nDaily journal learning notes and reflections",
        ],
    },
];

/// Lay words out in rows with normalized boxes. Arabic-majority lines are
/// laid out right-to-left (first word at the right edge) so overlays sit
/// where a real RTL screenshot would put them. Box width is a rough
/// per-character estimate; demo data only needs to look right.
pub fn layout_words(text: &str) -> Vec<WordBox> {
    let mut boxes = Vec::new();
    for (line_idx, line) in text.lines().enumerate() {
        let y = 0.16 + line_idx as f32 * 0.11;
        let arabic = line
            .chars()
            .filter(|c| ('\u{0600}'..='\u{06FF}').contains(c))
            .count();
        let latin = line.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let rtl = arabic > latin;
        let mut x = if rtl { 0.94 } else { 0.06 };
        for word in line.split_whitespace() {
            let w = (word.chars().count() as f32 * 0.0135).clamp(0.035, 0.30);
            let bx = if rtl { x - w } else { x };
            if !(0.0..=1.0).contains(&bx) || bx + w > 1.0 {
                continue;
            }
            boxes.push(
                WordBox {
                    text: word.to_string(),
                    x: bx,
                    y,
                    width: w,
                    height: 0.05,
                }
                .clamped(),
            );
            x = if rtl { bx - 0.012 } else { bx + w + 0.012 };
        }
    }
    boxes
}

/// Deterministic synthetic screenshot: dark vertical gradient, accent
/// header band, and pale "text line" bars. Flat bands compress fast in
/// lossy WebP, keeping demo seeding quick.
pub fn gradient_rgba(width: u32, height: u32, accent: (u8, u8, u8), seed: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    let shift = (seed % 24) as i32;
    for y in 0..height {
        let t = y as f32 / height.max(1) as f32;
        let (r, g, b) = if y < height / 9 {
            accent
        } else {
            (
                (18.0 + 14.0 * t) as u8,
                (21.0 + 16.0 * t) as u8,
                (28.0 + 22.0 * t) as u8,
            )
        };
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            // Subtle horizontal variation so frames differ for the diff.
            let v = ((x as i32 + shift * 7) % 64) / 16;
            rgba[i] = r.saturating_add(v as u8);
            rgba[i + 1] = g.saturating_add(v as u8);
            rgba[i + 2] = b.saturating_add(v as u8);
            rgba[i + 3] = 255;
        }
    }
    // Pale bars where the OCR word rows sit (matches layout_words rows).
    for line in 0..4u32 {
        let y0 = ((0.16 + line as f32 * 0.11) * height as f32) as u32;
        let y1 = (y0 + height / 28).min(height);
        let x0 = width / 16;
        let x1 = width - width / 16 - (seed % 5) * (width / 32);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * width + x) * 4) as usize;
                rgba[i] = 148;
                rgba[i + 1] = 163;
                rgba[i + 2] = 184;
            }
        }
    }
    rgba
}

/// Seed ~60 frames spread over the past 24h. Caller guarantees the DB is
/// empty and demo mode is on. Returns how many frames were inserted.
pub fn seed_demo_frames(store: &mut SqliteStore, data_dir: &Path, now_ms: i64) -> Result<usize> {
    const COUNT: i64 = 60;
    let mut frames = Vec::with_capacity(COUNT as usize);
    // Tiny LCG for deterministic jitter (no rand dependency for demo data).
    let mut rng: u64 = 0x5eed_5eed_5eed_5eed;
    let mut next = move || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (rng >> 33) as u32
    };
    for i in 0..COUNT {
        // Weighted app cycle: Code/Chrome appear more often.
        let app_idx = [0usize, 1, 0, 3, 1, 2, 0, 4, 1, 3][(i % 10) as usize];
        let app = &DEMO_APPS[app_idx];
        let variant = (i / 10) as usize % app.texts.len();
        // Oldest first, roughly every 24 minutes with jitter, ending
        // a few minutes ago so "Today" and the filmstrip look alive.
        let age_ms = (COUNT - i) * 24 * 60_000 + (next() % 600) as i64 * 1000;
        let captured_at_ms = now_ms - age_ms;
        let text = app.texts[variant];
        let rgba = gradient_rgba(800, 450, app.accent, i as u32);
        let encoded = encode_webp(&rgba, 800, 450, 75)?;
        let rel_path = frame_rel_path(captured_at_ms);
        let abs_path = data_dir.join(&rel_path);
        if let Some(parent) = abs_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&abs_path, &encoded.bytes)?;
        frames.push(FrameRecord {
            id: 0,
            captured_at_ms,
            app_process: app.process.to_string(),
            app_display_name: app.display.to_string(),
            window_title: app.titles[variant].to_string(),
            image_rel_path: rel_path.to_string_lossy().replace('\\', "/"),
            image_width: encoded.width,
            image_height: encoded.height,
            image_bytes: encoded.bytes.len() as u64,
            ocr_text: text.to_string(),
            word_boxes: layout_words(text),
        });
    }
    let ids = store.insert_frames_bulk(&frames)?;
    Ok(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use screenvault_core::storage::{FrameStore, SortOrder};

    #[test]
    fn layout_words_rtl_starts_at_right() {
        let boxes = layout_words("مرحبا بالعالم\nHello world");
        assert_eq!(boxes.len(), 4);
        assert!(
            boxes[0].x > 0.7,
            "first Arabic word at right: {:?}",
            boxes[0]
        );
        assert!(boxes[2].x < 0.1, "first Latin word at left: {:?}", boxes[2]);
        for b in &boxes {
            assert!(b.x + b.width <= 1.0 && b.y + b.height <= 1.0);
        }
    }

    #[test]
    fn seed_inserts_searchable_frames() {
        let dir =
            std::env::temp_dir().join(format!("screenvault-seed-test-{}", std::process::id()));
        let mut store = SqliteStore::open_in_memory().unwrap();
        let now = 1_798_578_627_000;
        let n = seed_demo_frames(&mut store, &dir, now).unwrap();
        assert_eq!(n, 60);
        assert_eq!(store.totals().unwrap().frame_count, 60);
        let hits = store
            .search("مرحبا", None, None, None, 10, SortOrder::Newest)
            .unwrap();
        assert!(hits.total >= 1, "Arabic seed text must be searchable");
        assert!(hits.results[0].snippet.contains("<mark>"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
