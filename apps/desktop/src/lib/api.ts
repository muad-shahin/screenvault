/**
 * Typed wrappers around the Tauri command contract
 * (src-tauri/src/commands.rs). Outside Tauri (plain `vite dev` in a
 * browser) every call falls back to the in-memory mock backend so the
 * whole UI is demoable standalone.
 */
import { MOCK_SENSITIVE, mockApi, mockState } from './mock';
import type {
	Activity,
	AppStat,
	FrameRecord,
	SaveSettingsResult,
	SearchResults,
	Settings,
	Status,
	StorageStats,
	TimelineFrame
} from './types';

export function isTauri(): boolean {
	return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
	const { invoke: tauriInvoke } = await import('@tauri-apps/api/core');
	return tauriInvoke<T>(command, args);
}

/** Image URL for a frame: asset protocol in Tauri, data URL in mock. */
export async function frameImageUrl(frame: FrameRecord | TimelineFrame): Promise<string> {
	if (frame.mock_image_url) return frame.mock_image_url;
	if (isTauri() && frame.image_abs_path) {
		const { convertFileSrc } = await import('@tauri-apps/api/core');
		return convertFileSrc(frame.image_abs_path);
	}
	return '';
}

export type BackendEvent = 'frame-captured' | 'status-changed' | 'focus-search' | 'hotkey-status';

export async function onEvent(
	event: BackendEvent,
	handler: (payload: unknown) => void
): Promise<() => void> {
	if (!isTauri()) return () => {};
	const { listen } = await import('@tauri-apps/api/event');
	return listen(event, (e) => handler(e.payload));
}

export const api = {
	async getStatus(): Promise<Status> {
		if (!isTauri()) return mockApi.status();
		return invoke('get_status');
	},
	async setPaused(paused: boolean): Promise<Status> {
		if (!isTauri()) {
			mockState.settings.paused = paused;
			if (!paused) mockState.pausedUntil = null;
			return mockApi.status();
		}
		return invoke('set_paused', { paused });
	},
	async pauseFor(minutes: number): Promise<Status> {
		if (!isTauri()) {
			mockState.pausedUntil = Date.now() + minutes * 60_000;
			return mockApi.status();
		}
		return invoke('pause_for', { minutes });
	},
	async getSettings(): Promise<Settings> {
		if (!isTauri()) return structuredClone(mockState.settings);
		return invoke('get_settings');
	},
	async saveSettings(settings: Settings): Promise<SaveSettingsResult> {
		if (!isTauri()) {
			mockState.settings = structuredClone(settings);
			return {
				settings: structuredClone(settings),
				hotkey: {
					requested: settings.hotkey,
					registered: settings.hotkey,
					using_fallback: false,
					error: null
				},
				warnings: []
			};
		}
		return invoke('save_settings', { settings });
	},
	async searchFrames(
		query: string,
		app: string | null,
		sinceMs: number | null,
		untilMs: number | null,
		sort: string,
		limit: number
	): Promise<SearchResults> {
		if (!isTauri()) return mockApi.search(query, app, sinceMs, untilMs, sort, limit);
		return invoke('search_frames', { query, app, sinceMs, untilMs, sort, limit });
	},
	async listFrames(
		sinceMs: number | null,
		untilMs: number | null,
		limit: number,
		offset: number
	): Promise<FrameRecord[]> {
		if (!isTauri()) return mockApi.list(sinceMs, untilMs, limit, offset);
		return invoke('list_frames', { sinceMs, untilMs, limit, offset });
	},
	async getTimeline(
		sinceMs: number | null,
		untilMs: number | null,
		limit: number
	): Promise<TimelineFrame[]> {
		if (!isTauri()) return mockApi.timeline(sinceMs, untilMs, limit);
		return invoke('get_timeline', { sinceMs, untilMs, limit });
	},
	async getFrame(id: number): Promise<FrameRecord | null> {
		if (!isTauri()) return mockState.frames.find((f) => f.id === id) ?? null;
		return invoke('get_frame', { id });
	},
	async deleteFrame(id: number): Promise<boolean> {
		if (!isTauri()) {
			const before = mockState.frames.length;
			mockState.frames = mockState.frames.filter((f) => f.id !== id);
			return mockState.frames.length < before;
		}
		return invoke('delete_frame', { id });
	},
	async getApps(): Promise<AppStat[]> {
		if (!isTauri()) return mockApi.apps();
		return invoke('get_apps');
	},
	async getActivity(): Promise<Activity> {
		if (!isTauri()) return mockApi.activity();
		return invoke('get_activity');
	},
	async getStorageStats(): Promise<StorageStats> {
		if (!isTauri()) return mockApi.storage();
		return invoke('get_storage_stats');
	},
	async pruneNow(): Promise<number> {
		if (!isTauri()) return 0;
		return invoke('prune_now');
	},
	async wipeAll(): Promise<number> {
		if (!isTauri()) {
			const n = mockState.frames.length;
			mockState.frames = [];
			return n;
		}
		return invoke('wipe_all', { confirm: true });
	},
	async getSensitivePatterns(): Promise<string[]> {
		if (!isTauri()) return MOCK_SENSITIVE;
		return invoke('get_sensitive_patterns');
	},
	async getFrameImageDataUrl(id: number): Promise<string> {
		if (!isTauri()) return mockState.frames.find((f) => f.id === id)?.mock_image_url ?? '';
		return invoke('get_frame_image_data_url', { id });
	},
	async openDataDir(): Promise<void> {
		if (!isTauri()) return;
		return invoke('open_data_dir');
	}
};

/** Clipboard with fallback for webviews where the async API is denied. */
export async function copyToClipboard(text: string): Promise<boolean> {
	try {
		await navigator.clipboard.writeText(text);
		return true;
	} catch {
		const ta = document.createElement('textarea');
		ta.value = text;
		ta.style.position = 'fixed';
		ta.style.opacity = '0';
		document.body.appendChild(ta);
		ta.select();
		let ok = false;
		try {
			ok = document.execCommand('copy');
		} catch {
			ok = false;
		}
		ta.remove();
		return ok;
	}
}
