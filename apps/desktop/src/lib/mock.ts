/**
 * Browser mock backend: synthetic frames matching the Rust seed data
 * shape (src-tauri/src/seed.rs), SVG-gradient data-URL thumbnails with
 * fake screenshot content, Arabic/English word boxes, and client-side
 * search with measured ms + <mark> snippets. Used when the UI runs
 * outside Tauri (`npm run dev` in a browser) so every view is
 * demoable standalone. Never used inside the real app.
 */
import type {
	Activity,
	AppStat,
	FrameRecord,
	SearchResults,
	Settings,
	Status,
	StorageStats,
	TimelineFrame,
	WordBox
} from './types';

interface DemoApp {
	process: string;
	display: string;
	accent: string;
	titles: string[];
	texts: string[];
}

const DEMO_APPS: DemoApp[] = [
	{
		process: 'Code.exe',
		display: 'Code',
		accent: '#2563EB',
		titles: ['pipeline.rs — screenvault — Visual Studio Code', 'storage.rs — screenvault — Visual Studio Code'],
		texts: [
			'fn tick pipeline capture diff encode ocr store\nprivacy guard runs before pixels are captured\nerror[E0308]: mismatched types expected i64 found u32\nمرحبا بالعالم هذا اختبار للبحث العربي',
			'SELECT snippet frames_fts mark highlight\nunicode61 remove_diacritics Arabic normalization\nsearch elapsed measured milliseconds benchmark\nالبحث بالعربية يعمل مع التشكيل وبدونه'
		]
	},
	{
		process: 'chrome.exe',
		display: 'Chrome',
		accent: '#F59E0B',
		titles: ['SQLite FTS5 Extension — Google Chrome', 'أخبار التقنية اليوم — Google Chrome'],
		texts: [
			'FTS5 full text search bm25 ranking snippet\nprefix queries phrase queries column filters\nexternal content tables triggers keep index synced\nتوثيق قاعدة البيانات والبحث النصي الكامل',
			'الذكاء الاصطناعي يغير طريقة العمل اليومية\nأدوات محلية تحافظ على خصوصية المستخدم\nلا يتم إرسال أي بيانات إلى الخوادم الخارجية\nLocal first software privacy by design'
		]
	},
	{
		process: 'WINWORD.EXE',
		display: 'Word',
		accent: '#1D4ED8',
		titles: ['تقرير المشروع الربع سنوي.docx — Word', 'Meeting notes December.docx — Word'],
		texts: [
			'تقرير المشروع الربع سنوي النتائج والتوصيات\nارتفعت الإنتاجية بنسبة ملحوظة هذا الربع\nالخطوات التالية تشمل تحسين تجربة المستخدم\nQuarterly report summary and recommendations',
			'Meeting notes action items owners deadlines\nlaunch checklist documentation translation review\nbudget approved hiring plan next quarter\nمحضر الاجتماع والمهام المتفق عليها'
		]
	},
	{
		process: 'WindowsTerminal.exe',
		display: 'Windows Terminal',
		accent: '#10B981',
		titles: ['PowerShell — screenvault', 'PowerShell — cargo tauri build'],
		texts: [
			'cargo test workspace forty nine tests passed\nclippy clean no warnings storage feature enabled\nbenchmark search ten thousand frames measured\nتم بناء المشروع بنجاح دون أخطاء',
			'npm run build vite sveltekit adapter static\ntauri bundle msi installer windows target\nsigning certificate timestamp server configured\nحزمة التثبيت جاهزة للتجربة على ويندوز'
		]
	},
	{
		process: 'Obsidian.exe',
		display: 'Obsidian',
		accent: '#8B5CF6',
		titles: ['أفكار المشروع — Obsidian', 'Reading list — Obsidian'],
		texts: [
			'أفكار المشروع ذاكرة بصرية للشاشة بالكامل\nبحث فوري في كل ما ظهر على الشاشة سابقا\nخصوصية تامة البيانات لا تغادر الجهاز أبدا\nVisual memory search everything you saw',
			'Reading list local first software design\nSQLite as application file format essay\nCRDT sync without servers research notes\nقائمة القراءة حول البرمجيات المحلية'
		]
	}
];

export const MOCK_SENSITIVE = [
	'1password', 'bitwarden', 'keepass', 'lastpass', 'dashlane', 'credential manager',
	'authenticator', 'windows security', 'securityhealth', 'windows defender',
	'inprivate', 'incognito', 'private browsing', 'bank', 'banking', 'chase',
	'wells fargo', 'bank of america', 'paypal', 'password'
];

function layoutWords(text: string): WordBox[] {
	const boxes: WordBox[] = [];
	text.split('\n').forEach((line, lineIdx) => {
		const y = 0.16 + lineIdx * 0.11;
		const arabic = (line.match(/[\u0600-\u06FF]/g) ?? []).length;
		const latin = (line.match(/[A-Za-z]/g) ?? []).length;
		const rtl = arabic > latin;
		let x = rtl ? 0.94 : 0.06;
		for (const word of line.split(/\s+/).filter(Boolean)) {
			const w = Math.min(0.3, Math.max(0.035, [...word].length * 0.0135));
			const bx = rtl ? x - w : x;
			if (bx < 0 || bx + w > 1) continue;
			boxes.push({ text: word, x: bx, y, width: w, height: 0.05 });
			x = rtl ? bx - 0.012 : bx + w + 0.012;
		}
	});
	return boxes;
}

function esc(s: string): string {
	return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

/** Fake screenshot: dark gradient, accent header, OCR lines as text. */
function svgDataUrl(app: DemoApp, title: string, text: string, seed: number): string {
	const lines = text
		.split('\n')
		.map((line, i) => {
			const arabic = (line.match(/[\u0600-\u06FF]/g) ?? []).length;
			const rtl = arabic > (line.match(/[A-Za-z]/g) ?? []).length;
			const x = rtl ? 904 : 56;
			const anchor = rtl ? 'end' : 'start';
			return `<text x="${x}" y="${104 + i * 60}" font-family="Segoe UI, Tahoma, sans-serif" font-size="25" fill="#C7CDD8" text-anchor="${anchor}">${esc(line)}</text>`;
		})
		.join('');
	const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="960" height="540" viewBox="0 0 960 540">
<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#1A1E29"/><stop offset="1" stop-color="#10131B"/></linearGradient></defs>
<rect width="960" height="540" fill="url(#g)"/>
<rect width="960" height="44" fill="${app.accent}" opacity="0.85"/>
<circle cx="26" cy="22" r="6" fill="#fff" opacity="0.8"/><circle cx="48" cy="22" r="6" fill="#fff" opacity="0.55"/><circle cx="70" cy="22" r="6" fill="#fff" opacity="0.35"/>
<text x="92" y="29" font-family="Segoe UI, Tahoma, sans-serif" font-size="17" font-weight="600" fill="#fff">${esc(title)}</text>
<rect x="0" y="44" width="200" height="496" fill="#14171F"/>
${[0, 1, 2, 3, 4, 5].map((i) => `<rect x="18" y="${76 + i * 44}" width="${120 + ((seed + i * 37) % 50)}" height="12" rx="6" fill="#2A2F3D"/>`).join('')}
${lines}
<rect x="56" y="470" width="${300 + (seed % 5) * 60}" height="10" rx="5" fill="#232836"/>
</svg>`;
	return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

const now = Date.now();
let nextId = 1;

function makeFrames(): FrameRecord[] {
	const frames: FrameRecord[] = [];
	const order = [0, 1, 0, 3, 1, 2, 0, 4, 1, 3];
	for (let i = 0; i < 60; i++) {
		const app = DEMO_APPS[order[i % 10]];
		const variant = Math.floor(i / 10) % app.texts.length;
		const captured = now - (60 - i) * 24 * 60_000 - ((i * 137) % 600) * 1000;
		const text = app.texts[variant];
		frames.push({
			id: nextId++,
			captured_at_ms: captured,
			app_process: app.process,
			app_display_name: app.display,
			window_title: app.titles[variant],
			image_rel_path: `frames/mock/${captured}.webp`,
			image_width: 960,
			image_height: 540,
			image_bytes: 42_000 + ((i * 7919) % 38_000),
			ocr_text: text,
			word_boxes: layoutWords(text),
			image_abs_path: '',
			mock_image_url: svgDataUrl(app, app.titles[variant], text, i)
		});
	}
	return frames;
}

export const mockState = {
	frames: makeFrames(),
	settings: {
		capture_interval_secs: 3,
		webp_quality: 75,
		diff_threshold_pct: 1.5,
		retention_days: 30,
		max_disk_bytes: 10 * 1024 * 1024 * 1024,
		hotkey: 'Ctrl+Shift+R',
		launch_at_startup: false,
		paused: false,
		custom_blacklist: [] as string[],
		sensitive_guard_enabled: true
	} as Settings,
	pausedUntil: null as number | null
};

/** Arabic-aware normalization mirroring core normalize_search_text. */
export function normalizeSearchText(s: string): string {
	return s
		.replace(/[\u064B-\u065F\u0670\u0640]/g, '')
		.replace(/[أإآٱ]/g, 'ا')
		.toLowerCase();
}

function termsOf(query: string): string[] {
	return normalizeSearchText(query).split(/\s+/).filter(Boolean);
}

function frameMatches(frame: FrameRecord, terms: string[]): boolean {
	const hay = normalizeSearchText(`${frame.ocr_text}\n${frame.window_title}\n${frame.app_display_name}`);
	const words = hay.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
	return terms.every((t) => words.some((w) => w.startsWith(t)));
}

function snippetFor(frame: FrameRecord, terms: string[]): string {
	const text = frame.ocr_text.replace(/\n/g, ' ');
	if (terms.length === 0) return esc(text.slice(0, 160));
	// Find first matching word, excerpt around it, mark all matches.
	const words = [...text.matchAll(/[\p{L}\p{N}]+/gu)];
	const first = words.find((m) => terms.some((t) => normalizeSearchText(m[0]).startsWith(t)));
	const start = Math.max(0, (first?.index ?? 0) - 60);
	const excerpt = text.slice(start, start + 180);
	return esc(excerpt).replace(/[\p{L}\p{N}]+/gu, (w) =>
		terms.some((t) => normalizeSearchText(w).startsWith(t)) ? `<mark>${w}</mark>` : w
	);
}

function inRange(ms: number, since: number | null, until: number | null): boolean {
	return (since === null || ms >= since) && (until === null || ms <= until);
}

export const mockApi = {
	status(): Status {
		const paused = mockState.settings.paused || (mockState.pausedUntil ?? 0) > Date.now();
		return {
			paused,
			paused_until_ms: paused ? mockState.pausedUntil : null,
			capture_interval_secs: mockState.settings.capture_interval_secs,
			demo_mode: true,
			platform: 'browser-mock',
			frame_count: mockState.frames.length,
			last_frame_id: mockState.frames.at(-1)?.id ?? null,
			last_capture_ms: mockState.frames.at(-1)?.captured_at_ms ?? null,
			last_error: null,
			hotkey: {
				requested: mockState.settings.hotkey,
				registered: mockState.settings.hotkey,
				using_fallback: false,
				error: null
			},
			data_dir: '(browser mock — no files)'
		};
	},
	search(query: string, app: string | null, since: number | null, until: number | null, sort: string, limit: number): SearchResults {
		const started = performance.now();
		const terms = termsOf(query);
		let hits = mockState.frames.filter(
			(f) =>
				inRange(f.captured_at_ms, since, until) &&
				(!app || f.app_process === app || f.app_display_name === app) &&
				(terms.length === 0 || frameMatches(f, terms))
		);
		if (sort === 'relevance' && terms.length > 0) {
			const score = (f: FrameRecord) =>
				terms.reduce((n, t) => n + (normalizeSearchText(f.ocr_text).split(t).length - 1), 0);
			hits = [...hits].sort((a, b) => score(b) - score(a) || b.captured_at_ms - a.captured_at_ms);
		} else {
			hits = [...hits].sort((a, b) => b.captured_at_ms - a.captured_at_ms);
		}
		const total = hits.length;
		return {
			results: hits.slice(0, limit).map((frame) => ({ frame, snippet: snippetFor(frame, terms) })),
			total,
			elapsed_ms: performance.now() - started
		};
	},
	list(since: number | null, until: number | null, limit: number, offset: number): FrameRecord[] {
		return mockState.frames
			.filter((f) => inRange(f.captured_at_ms, since, until))
			.sort((a, b) => b.captured_at_ms - a.captured_at_ms)
			.slice(offset, offset + limit);
	},
	timeline(since: number | null, until: number | null, limit: number): TimelineFrame[] {
		return mockState.frames
			.filter((f) => inRange(f.captured_at_ms, since, until))
			.sort((a, b) => a.captured_at_ms - b.captured_at_ms)
			.slice(-limit)
			.map((f) => ({
				id: f.id,
				captured_at_ms: f.captured_at_ms,
				app_process: f.app_process,
				app_display_name: f.app_display_name,
				window_title: f.window_title,
				image_abs_path: '',
				mock_image_url: f.mock_image_url
			}));
	},
	apps(): AppStat[] {
		const byApp = new Map<string, AppStat>();
		for (const f of mockState.frames) {
			const s = byApp.get(f.app_process) ?? {
				app_process: f.app_process,
				app_display_name: f.app_display_name,
				frame_count: 0,
				image_bytes: 0,
				estimated_active_ms: 0
			};
			s.frame_count++;
			s.image_bytes += f.image_bytes;
			s.estimated_active_ms = s.frame_count * mockState.settings.capture_interval_secs * 1000;
			byApp.set(f.app_process, s);
		}
		return [...byApp.values()].sort((a, b) => b.frame_count - a.frame_count);
	},
	activity(): Activity {
		const interval = mockState.settings.capture_interval_secs;
		const dayStart = new Date();
		dayStart.setHours(0, 0, 0, 0);
		const hourly = Array.from({ length: 24 }, (_, h) => ({ hour_utc: h, frame_count: 0 }));
		for (const f of mockState.frames) {
			if (f.captured_at_ms >= Date.now() - 86_400_000) {
				hourly[new Date(f.captured_at_ms).getUTCHours()].frame_count++;
			}
		}
		return {
			totals: {
				frame_count: mockState.frames.length,
				approx_words: mockState.frames.reduce((n, f) => n + f.ocr_text.split(/\s+/).length, 0),
				image_bytes: mockState.frames.reduce((n, f) => n + f.image_bytes, 0)
			},
			apps: mockApi.apps(),
			hourly,
			frames_last_24h: mockState.frames.filter((f) => f.captured_at_ms >= Date.now() - 86_400_000).length,
			estimated_active_today_ms:
				mockState.frames.filter((f) => f.captured_at_ms >= dayStart.getTime()).length * interval * 1000,
			capture_interval_secs: interval
		};
	},
	storage(): StorageStats {
		const a = mockApi.activity();
		return {
			frame_count: a.totals.frame_count,
			approx_words: a.totals.approx_words,
			image_bytes: a.totals.image_bytes,
			db_bytes: 212_992,
			data_dir: '(browser mock — no files)',
			db_path: '(browser mock)',
			retention_days: mockState.settings.retention_days,
			max_disk_bytes: mockState.settings.max_disk_bytes
		};
	}
};
