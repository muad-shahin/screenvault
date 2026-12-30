/** Types mirroring the Rust IPC contract (src-tauri/src/commands.rs)
 * and screenvault-core serde structs. Field names are snake_case
 * exactly as serde emits them. */

export interface WordBox {
	text: string;
	x: number;
	y: number;
	width: number;
	height: number;
}

export interface FrameRecord {
	id: number;
	captured_at_ms: number;
	app_process: string;
	app_display_name: string;
	window_title: string;
	image_rel_path: string;
	image_width: number;
	image_height: number;
	image_bytes: number;
	ocr_text: string;
	word_boxes: WordBox[];
	/** Absolute path on disk (backend-added); empty in browser mock. */
	image_abs_path: string;
	/** Mock-only data-URL thumbnail (browser preview). */
	mock_image_url?: string;
}

export interface Settings {
	capture_interval_secs: number;
	webp_quality: number;
	diff_threshold_pct: number;
	retention_days: number;
	max_disk_bytes: number;
	hotkey: string;
	launch_at_startup: boolean;
	paused: boolean;
	custom_blacklist: string[];
	sensitive_guard_enabled: boolean;
}

export interface HotkeyStatus {
	requested: string;
	registered: string | null;
	using_fallback: boolean;
	error: string | null;
}

export interface Status {
	paused: boolean;
	paused_until_ms: number | null;
	capture_interval_secs: number;
	demo_mode: boolean;
	platform: string;
	frame_count: number;
	last_frame_id: number | null;
	last_capture_ms: number | null;
	last_error: string | null;
	hotkey: HotkeyStatus;
	data_dir: string;
}

export interface SearchHit {
	frame: FrameRecord;
	snippet: string;
}

export interface SearchResults {
	results: SearchHit[];
	total: number;
	elapsed_ms: number;
}

export interface TimelineFrame {
	id: number;
	captured_at_ms: number;
	app_process: string;
	app_display_name: string;
	window_title: string;
	image_abs_path: string;
	mock_image_url?: string;
}

export interface AppStat {
	app_process: string;
	app_display_name: string;
	frame_count: number;
	image_bytes: number;
	estimated_active_ms: number;
}

export interface HourlyActivity {
	hour_utc: number;
	frame_count: number;
}

export interface Activity {
	totals: { frame_count: number; approx_words: number; image_bytes: number };
	apps: AppStat[];
	hourly: HourlyActivity[];
	frames_last_24h: number;
	estimated_active_today_ms: number;
	capture_interval_secs: number;
}

export interface StorageStats {
	frame_count: number;
	approx_words: number;
	image_bytes: number;
	db_bytes: number;
	data_dir: string;
	db_path: string;
	retention_days: number;
	max_disk_bytes: number;
}

export interface SaveSettingsResult {
	settings: Settings;
	hotkey: HotkeyStatus;
	warnings: string[];
}

export type View = 'timeline' | 'activity' | 'privacy' | 'settings';
export type DateRange = 'today' | 'yesterday' | 'week' | 'all';
export type SortMode = 'newest' | 'relevance';
