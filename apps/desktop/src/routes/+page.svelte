<script lang="ts">
	import { onMount } from 'svelte';
	import { api, copyToClipboard, frameImageUrl, isTauri, onEvent } from '$lib/api';
	import { appColor, fmtBytes, fmtCount, fmtDateTime, fmtDuration, fmtTime, safeSnippet } from '$lib/format';
	import { normalizeSearchText } from '$lib/mock';
	import type {
		Activity,
		AppStat,
		DateRange,
		FrameRecord,
		SearchResults,
		Settings,
		SortMode,
		Status,
		StorageStats,
		TimelineFrame,
		View
	} from '$lib/types';

	let view = $state<View>('timeline');
	let status = $state<Status | null>(null);
	let settings = $state<Settings | null>(null);
	let query = $state('');
	let appFilter = $state('');
	let range = $state<DateRange>('today');
	let sort = $state<SortMode>('newest');
	let searchResults = $state<SearchResults | null>(null);
	let timeline = $state<TimelineFrame[]>([]);
	let selected = $state<FrameRecord | null>(null);
	let zoomHours = $state<1 | 6 | 24>(24);
	let selectTextMode = $state(false);
	let selectedWords = $state<number[]>([]);
	let draggingWords = $state(false);
	let toast = $state('');
	let activity = $state<Activity | null>(null);
	const activityMaxMs = $derived(Math.max(1, ...(activity?.apps.map((a) => a.estimated_active_ms) ?? [1])));
	const activityTotalMs = $derived(Math.max(1, activity?.apps.reduce((n, a) => n + a.estimated_active_ms, 0) ?? 1));
	const hourlyMax = $derived(Math.max(1, ...(activity?.hourly.map((x) => x.frame_count) ?? [1])));
	let apps = $state<AppStat[]>([]);
	let storage = $state<StorageStats | null>(null);
	let sensitivePatterns = $state<string[]>([]);
	let blacklistInput = $state('');
	let wipeChecked = $state(false);
	let wipeText = $state('');
	let zeroNetOpen = $state(false);
	let recordingHotkey = $state(false);
	let hoverFrame = $state<{ frame: TimelineFrame; xPct: number } | null>(null);
	let imgSrc = $state('');
	let thumbUrls = $state<Record<number, string>>({});
	let errorBannerDismissed = $state(false);
	let searchInput = $state<HTMLInputElement | null>(null);
	let filmstripEl = $state<HTMLDivElement | null>(null);
	let toastTimer: ReturnType<typeof setTimeout> | undefined;
	let searchTimer: ReturnType<typeof setTimeout> | undefined;
	let scrubbing = $state(false);

	const queryActive = $derived(query.trim().length > 0);

	function rangeBounds(): { since: number | null; until: number | null } {
		const now = new Date();
		const startOfDay = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
		switch (range) {
			case 'today':
				return { since: startOfDay, until: null };
			case 'yesterday':
				return { since: startOfDay - 86_400_000, until: startOfDay - 1 };
			case 'week':
				return { since: startOfDay - 6 * 86_400_000, until: null };
			case 'all':
				return { since: null, until: null };
		}
	}

	/** Timeline after app filter + zoom window (relative to latest frame). */
	const visibleTimeline = $derived.by(() => {
		let frames = appFilter ? timeline.filter((f) => f.app_process === appFilter) : timeline;
		if (frames.length > 0 && zoomHours < 24) {
			const latest = frames[frames.length - 1].captured_at_ms;
			frames = frames.filter((f) => f.captured_at_ms >= latest - zoomHours * 3_600_000);
		}
		return frames;
	});

	const selectedIndex = $derived(
		selected ? visibleTimeline.findIndex((f) => f.id === selected!.id) : -1
	);

	const timeSpan = $derived.by(() => {
		if (visibleTimeline.length === 0) return { t0: 0, t1: 1 };
		const t0 = visibleTimeline[0].captured_at_ms;
		const t1 = visibleTimeline[visibleTimeline.length - 1].captured_at_ms;
		return { t0, t1: Math.max(t1, t0 + 60_000) };
	});

	function xPct(ms: number): number {
		return ((ms - timeSpan.t0) / (timeSpan.t1 - timeSpan.t0)) * 100;
	}

	/** Consecutive same-app runs for the filmstrip color segments. */
	const segments = $derived.by(() => {
		const out: { app: string; left: number; width: number }[] = [];
		visibleTimeline.forEach((f, i) => {
			const end = visibleTimeline[i + 1]?.captured_at_ms ?? timeSpan.t1;
			const last = out[out.length - 1];
			if (last && last.app === f.app_process) {
				last.width = xPct(end) - last.left;
			} else {
				out.push({ app: f.app_process, left: xPct(f.captured_at_ms), width: xPct(end) - xPct(f.captured_at_ms) });
			}
		});
		return out;
	});

	const queryTerms = $derived(normalizeSearchText(query).split(/\s+/).filter(Boolean));
	const matchedWordIndexes = $derived.by(() => {
		const set = new Set<number>();
		if (!selected || queryTerms.length === 0) return set;
		selected.word_boxes.forEach((w, i) => {
			if (queryTerms.some((t) => normalizeSearchText(w.text).startsWith(t))) set.add(i);
		});
		return set;
	});

	function showToast(msg: string) {
		toast = msg;
		clearTimeout(toastTimer);
		toastTimer = setTimeout(() => (toast = ''), 2000);
	}

	async function resolveThumb(frame: FrameRecord | TimelineFrame) {
		if (thumbUrls[frame.id]) return;
		const url = await frameImageUrl(frame);
		if (url) thumbUrls = { ...thumbUrls, [frame.id]: url };
	}

	async function refreshStatus() {
		status = await api.getStatus();
	}

	async function refreshTimeline(keepSelection = true) {
		const { since, until } = rangeBounds();
		timeline = await api.getTimeline(since, until, 2000);
		if (!keepSelection || !selected || !timeline.some((f) => f.id === selected!.id)) {
			const latest = timeline[timeline.length - 1];
			if (latest) await selectFrame(latest.id);
			else selected = null;
		}
	}

	async function refreshAppsAndStorage() {
		apps = await api.getApps();
		storage = await api.getStorageStats();
	}

	async function selectFrame(id: number) {
		const frame = await api.getFrame(id);
		if (frame) {
			selected = frame;
			selectedWords = [];
			imgSrc = await frameImageUrl(frame);
			void resolveThumb(frame);
		}
	}

	async function runSearch() {
		if (!queryActive) {
			searchResults = null;
			return;
		}
		const { since, until } = rangeBounds();
		searchResults = await api.searchFrames(
			query.trim(),
			appFilter || null,
			since,
			until,
			sort,
			100
		);
		for (const hit of searchResults.results) void resolveThumb(hit.frame);
	}

	function scheduleSearch() {
		clearTimeout(searchTimer);
		searchTimer = setTimeout(() => void runSearch(), 180);
	}

	async function onRangeChange() {
		await refreshTimeline(false);
		await runSearch();
	}

	function step(delta: number) {
		if (visibleTimeline.length === 0) return;
		const idx = selectedIndex === -1 ? visibleTimeline.length - 1 : selectedIndex + delta;
		const clamped = Math.max(0, Math.min(visibleTimeline.length - 1, idx));
		void selectFrame(visibleTimeline[clamped].id);
	}

	async function onImgError() {
		// Asset protocol fallback: base64 data URL from the backend.
		if (selected && isTauri()) {
			try {
				imgSrc = await api.getFrameImageDataUrl(selected.id);
			} catch {
				/* keep broken image; empty state covers it */
			}
		}
	}

	async function copyText(text: string, msg = 'Copied to clipboard') {
		if (!text) return;
		if (await copyToClipboard(text)) showToast(msg);
		else showToast('Clipboard unavailable');
	}

	async function deleteSelected() {
		if (!selected) return;
		const id = selected.id;
		await api.deleteFrame(id);
		showToast('Frame deleted');
		selected = null;
		await refreshTimeline(false);
		await refreshStatus();
		await refreshAppsAndStorage();
		if (queryActive) await runSearch();
	}

	async function togglePause() {
		if (!status) return;
		status = status.paused ? await api.setPaused(false) : await api.setPaused(true);
	}

	async function saveSettingsPatch(patch: Partial<Settings>) {
		if (!settings) return;
		settings = { ...settings, ...patch };
		try {
			const result = await api.saveSettings(settings);
			settings = result.settings;
			if (status) status = { ...status, hotkey: result.hotkey };
			for (const w of result.warnings) showToast(w);
			await refreshStatus();
		} catch (e) {
			showToast(`Settings not saved: ${e}`);
			settings = await api.getSettings();
		}
	}

	/* ---------------- word selection ---------------- */
	function wordPointerDown(i: number, e: PointerEvent) {
		if (!selectTextMode) return;
		e.preventDefault();
		draggingWords = true;
		selectedWords = selectedWords.includes(i)
			? selectedWords.filter((w) => w !== i)
			: [...selectedWords, i];
	}
	function wordPointerEnter(i: number) {
		if (draggingWords && selectTextMode && !selectedWords.includes(i)) {
			selectedWords = [...selectedWords, i];
		}
	}
	async function finishWordSelection() {
		if (!draggingWords) return;
		draggingWords = false;
		if (selected && selectedWords.length > 0) {
			const text = [...selectedWords]
				.sort((a, b) => a - b)
				.map((i) => selected!.word_boxes[i].text)
				.join(' ');
			await copyText(text);
		}
	}

	/* ---------------- filmstrip scrubbing ---------------- */
	function seekFromEvent(e: PointerEvent) {
		if (!filmstripEl || visibleTimeline.length === 0) return;
		const rect = filmstripEl.getBoundingClientRect();
		const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
		const targetMs = timeSpan.t0 + ratio * (timeSpan.t1 - timeSpan.t0);
		let nearest = visibleTimeline[0];
		for (const f of visibleTimeline) {
			if (Math.abs(f.captured_at_ms - targetMs) < Math.abs(nearest.captured_at_ms - targetMs)) {
				nearest = f;
			}
		}
		if (nearest.id !== selected?.id) void selectFrame(nearest.id);
	}
	function filmstripHover(e: PointerEvent) {
		if (!filmstripEl || visibleTimeline.length === 0) return;
		const rect = filmstripEl.getBoundingClientRect();
		const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
		const targetMs = timeSpan.t0 + ratio * (timeSpan.t1 - timeSpan.t0);
		let nearest = visibleTimeline[0];
		for (const f of visibleTimeline) {
			if (Math.abs(f.captured_at_ms - targetMs) < Math.abs(nearest.captured_at_ms - targetMs)) {
				nearest = f;
			}
		}
		hoverFrame = { frame: nearest, xPct: ratio * 100 };
		void resolveThumb(nearest);
	}

	/* ---------------- hotkey recorder ---------------- */
	function recordHotkey(e: KeyboardEvent) {
		e.preventDefault();
		e.stopPropagation();
		if (e.key === 'Escape') {
			recordingHotkey = false;
			return;
		}
		if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
		const parts: string[] = [];
		if (e.ctrlKey) parts.push('Ctrl');
		if (e.altKey) parts.push('Alt');
		if (e.shiftKey) parts.push('Shift');
		if (e.metaKey) parts.push('Super');
		let key = e.key.length === 1 ? e.key.toUpperCase() : e.key;
		if (key === ' ') key = 'Space';
		parts.push(key);
		recordingHotkey = false;
		void saveSettingsPatch({ hotkey: parts.join('+') }).then(() => showToast('Hotkey saved'));
	}

	/* ---------------- lifecycle ---------------- */
	onMount(() => {
		const unlisteners: (() => void)[] = [];
		(async () => {
			settings = await api.getSettings();
			await refreshStatus();
			await refreshAppsAndStorage();
			sensitivePatterns = await api.getSensitivePatterns();
			await refreshTimeline(false);
			unlisteners.push(
				await onEvent('frame-captured', () => {
					void refreshTimeline(true);
					void refreshStatus();
				}),
				await onEvent('status-changed', (payload) => {
					status = payload as Status;
				}),
				await onEvent('focus-search', () => {
					view = 'timeline';
					searchInput?.focus();
					searchInput?.select();
				}),
				await onEvent('hotkey-status', () => void refreshStatus())
			);
		})();

		const onKey = (e: KeyboardEvent) => {
			if (recordingHotkey) {
				recordHotkey(e);
				return;
			}
			if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === 'r') {
				e.preventDefault();
				view = 'timeline';
				searchInput?.focus();
				searchInput?.select();
				return;
			}
			if (e.altKey && ['1', '2', '3', '4'].includes(e.key)) {
				e.preventDefault();
				view = (['timeline', 'activity', 'privacy', 'settings'] as View[])[Number(e.key) - 1];
				return;
			}
			if (e.key === 'Escape') {
				if (zeroNetOpen) zeroNetOpen = false;
				else if (selectTextMode) {
					selectTextMode = false;
					selectedWords = [];
				} else if (query) {
					query = '';
					searchResults = null;
				}
				return;
			}
			const target = e.target as HTMLElement;
			const typing = ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName);
			if (!typing && view === 'timeline') {
				if (e.key === 'ArrowLeft') step(-1);
				if (e.key === 'ArrowRight') step(1);
			}
		};
		window.addEventListener('keydown', onKey);
		window.addEventListener('pointerup', finishWordSelection);
		return () => {
			window.removeEventListener('keydown', onKey);
			window.removeEventListener('pointerup', finishWordSelection);
			unlisteners.forEach((u) => u());
		};
	});

	$effect(() => {
		if (view === 'activity') {
			void api.getActivity().then((a) => (activity = a));
		}
		if (view === 'privacy' || view === 'settings') {
			void refreshAppsAndStorage();
		}
	});

	const navItems: { id: View; label: string; shortcut: string }[] = [
		{ id: 'timeline', label: 'Timeline', shortcut: 'Alt+1' },
		{ id: 'activity', label: 'Activity', shortcut: 'Alt+2' },
		{ id: 'privacy', label: 'Privacy', shortcut: 'Alt+3' },
		{ id: 'settings', label: 'Settings', shortcut: 'Alt+4' }
	];

	function localHourLabel(hourUtc: number): string {
		const d = new Date();
		d.setUTCHours(hourUtc, 0, 0, 0);
		return d.toLocaleTimeString([], { hour: 'numeric' });
	}
</script>

<div class="flex h-screen flex-col" style="background: var(--bg-base)">
	<!-- ================= Header (60px) ================= -->
	<header
		class="flex h-[60px] flex-none items-center gap-4 border-b px-4"
		style="border-color: var(--border-subtle); background: var(--bg-surface)"
	>
		<div class="flex w-[230px] flex-none items-center gap-2.5">
			<div
				class="flex h-7 w-7 items-center justify-center rounded-[8px]"
				style="background: linear-gradient(180deg, #10B981, #059669)"
				aria-hidden="true"
			>
				<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2">
					<circle cx="12" cy="12" r="9" />
					<path d="M12 3v4M12 17v4M3 12h4M17 12h4" stroke-linecap="round" />
					<circle cx="12" cy="12" r="2.2" fill="#090A0D" stroke="none" />
				</svg>
			</div>
			<span class="text-[15px] font-semibold tracking-tight">ScreenVault</span>
			{#if status}
				<span
					class="flex items-center gap-1.5 rounded-full border px-2 py-0.5"
					style="border-color: var(--border-subtle); background: var(--bg-void)"
					title={status.paused
						? status.paused_until_ms
							? `Paused until ${fmtTime(status.paused_until_ms)}`
							: 'Capture paused'
						: `Capturing every ${status.capture_interval_secs}s`}
				>
					{#if status.paused}
						<span class="paused-dot"></span>
						<span class="mono text-[10.5px] font-semibold" style="color: var(--highlight)">PAUSED</span>
					{:else}
						<span class="live-dot"></span>
						<span class="mono text-[10.5px] font-semibold" style="color: var(--accent-emerald)">
							LIVE • {status.capture_interval_secs}s
						</span>
					{/if}
				</span>
				{#if status.demo_mode}
					<span class="kbd" title="Synthetic demo data — no real screen is captured">DEMO</span>
				{/if}
			{/if}
		</div>

		<!-- Search capsule -->
		<div class="flex flex-1 justify-center">
			<div
				class="flex h-10 w-full max-w-[720px] items-center gap-2.5 rounded-[10px] border px-3 transition-colors"
				style="background: var(--bg-void); border-color: {queryActive
					? 'var(--border-focus)'
					: 'var(--border-subtle)'}"
			>
				<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="#6B7280" stroke-width="2" stroke-linecap="round">
					<circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" />
				</svg>
				<input
					bind:this={searchInput}
					bind:value={query}
					oninput={scheduleSearch}
					class="bidi min-w-0 flex-1 bg-transparent text-[13.5px] outline-none placeholder:text-[#4B5563]"
					placeholder="Search any text, code, error, or Arabic phrase seen on screen..."
					aria-label="Search captured screen text"
				/>
				{#if query}
					<button
						class="icon-btn !h-6 !w-6"
						aria-label="Clear search"
						onclick={() => {
							query = '';
							searchResults = null;
						}}
					>
						<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
							<path d="M18 6 6 18M6 6l12 12" />
						</svg>
					</button>
				{/if}
				<span class="kbd">{settings?.hotkey ?? 'Ctrl+Shift+R'}</span>
			</div>
		</div>

		<div class="flex w-[290px] flex-none items-center justify-end gap-2">
			<select
				class="select max-w-[132px]"
				bind:value={appFilter}
				onchange={() => {
					void runSearch();
				}}
				aria-label="Filter by app"
			>
				<option value="">All Apps</option>
				{#each apps as app (app.app_process)}
					<option value={app.app_process}>{app.app_display_name || app.app_process} ({app.frame_count})</option>
				{/each}
			</select>
			<select class="select" bind:value={range} onchange={onRangeChange} aria-label="Date range">
				<option value="today">Today</option>
				<option value="yesterday">Yesterday</option>
				<option value="week">Last 7 Days</option>
				<option value="all">All Time</option>
			</select>
			<button
				class="icon-btn border"
				style="border-color: var(--border-subtle); background: var(--bg-elevated)"
				aria-label={status?.paused ? 'Resume capture' : 'Pause capture'}
				title={status?.paused ? 'Resume capture' : 'Pause capture'}
				onclick={togglePause}
			>
				{#if status?.paused}
					<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><path d="M7 4.5v15l13-7.5z" /></svg>
				{:else}
					<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1" /><rect x="14" y="4" width="4" height="16" rx="1" /></svg>
				{/if}
			</button>
		</div>
	</header>

	{#if status?.last_error && !errorBannerDismissed}
		<div
			class="flex flex-none items-center gap-3 border-b px-4 py-2 text-[12.5px]"
			style="border-color: rgba(245,158,11,.35); background: rgba(245,158,11,.08); color: #FCD34D"
			role="alert"
		>
			<span class="flex-1">{status.last_error}</span>
			<button class="icon-btn !h-6 !w-6" aria-label="Dismiss" onclick={() => (errorBannerDismissed = true)}>
				<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12" /></svg>
			</button>
		</div>
	{/if}

	<div class="flex min-h-0 flex-1">
		<!-- ================= Nav rail (60px) ================= -->
		<nav
			class="relative flex w-[60px] flex-none flex-col items-center gap-1.5 border-r py-3"
			style="border-color: var(--border-subtle); background: var(--bg-surface)"
			aria-label="Views"
		>
			{#each navItems as item (item.id)}
				<button
					class="relative flex h-10 w-10 items-center justify-center rounded-[10px] transition-colors"
					style="background: {view === item.id ? 'var(--bg-elevated)' : 'transparent'}; color: {view === item.id
						? 'var(--text-primary)'
						: 'var(--text-muted)'}"
					title="{item.label} ({item.shortcut})"
					aria-label="{item.label} ({item.shortcut})"
					aria-current={view === item.id ? 'page' : undefined}
					onclick={() => (view = item.id)}
				>
					{#if view === item.id}
						<span
							class="absolute top-1/2 -left-[10px] h-5 w-[3px] -translate-y-1/2 rounded-full"
							style="background: var(--accent-emerald)"
						></span>
					{/if}
					{#if item.id === 'timeline'}
						<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></svg>
					{:else if item.id === 'activity'}
						<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12h4l3-8 4 16 3-8h4" /></svg>
					{:else if item.id === 'privacy'}
						<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l7 3v5c0 4.5-3 8.5-7 10-4-1.5-7-5.5-7-10V6z" /><path d="m9 12 2 2 4-4" /></svg>
					{:else}
						<svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 8h10M18 8h2M4 16h4M12 16h8" /><circle cx="16" cy="8" r="2.2" /><circle cx="10" cy="16" r="2.2" /></svg>
					{/if}
				</button>
			{/each}

			<div class="mt-auto flex flex-col items-center gap-1">
				<button
					class="flex flex-col items-center gap-1 rounded-[10px] px-1 py-2"
					style="color: var(--accent-emerald)"
					title="Zero network — click for details"
					aria-label="Zero network details"
					onclick={() => (zeroNetOpen = !zeroNetOpen)}
				>
					<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="5" y="11" width="14" height="9" rx="2" /><path d="M8 11V7a4 4 0 0 1 8 0v4" /></svg>
					<span class="mono text-[9px] leading-tight font-semibold">0 KB<br />Sent</span>
				</button>
			</div>

			{#if zeroNetOpen}
				<div
					class="glass absolute bottom-3 left-[68px] z-50 w-[300px] rounded-[12px] p-4 shadow-2xl"
					role="dialog"
					aria-label="Zero network"
				>
					<div class="mb-1.5 flex items-center gap-2">
						<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#10B981" stroke-width="2" stroke-linecap="round"><rect x="5" y="11" width="14" height="9" rx="2" /><path d="M8 11V7a4 4 0 0 1 8 0v4" /></svg>
						<span class="text-[13.5px] font-semibold">Zero network, by construction</span>
					</div>
					<p class="text-secondary leading-relaxed">
						ScreenVault links no HTTP client, downloads no models or fonts, and sends no
						telemetry. Capture, OCR, and search all run on this device; your frames live in a
						local SQLite database you can inspect or wipe at any time.
					</p>
					<p class="mono mt-2 text-[11px]" style="color: var(--accent-emerald)">0 KB sent • 0 KB received • ever</p>
				</div>
			{/if}
		</nav>

		<!-- ================= Main ================= -->
		<main class="flex min-w-0 flex-1 flex-col">
			{#if view === 'timeline'}
				<div class="flex min-h-0 flex-1">
					<!-- Matches drawer -->
					<aside
						class="drawer flex-none border-r"
						style="width: {queryActive ? '340px' : '0px'}; opacity: {queryActive ? 1 : 0}; border-color: var(--border-subtle); background: var(--bg-surface)"
						aria-hidden={!queryActive}
					>
						<div class="flex h-full w-[340px] flex-col">
							<div class="flex flex-none items-center justify-between px-4 pt-3.5 pb-2.5">
								{#if searchResults}
									<span class="mono text-[12px] font-semibold" style="color: var(--accent-emerald)">
										{fmtCount(searchResults.total)} matches in {searchResults.elapsed_ms.toFixed(1)} ms
									</span>
								{:else}
									<span class="mono text-[12px]" style="color: var(--text-muted)">Searching…</span>
								{/if}
								<div class="flex overflow-hidden rounded-[8px] border" style="border-color: var(--border-subtle)">
									{#each ['newest', 'relevance'] as mode (mode)}
										<button
											class="px-2.5 py-1 text-[11.5px] font-medium capitalize"
											style="background: {sort === mode ? 'var(--bg-elevated)' : 'transparent'}; color: {sort === mode
												? 'var(--text-primary)'
												: 'var(--text-muted)'}"
											onclick={() => {
												sort = mode as SortMode;
												void runSearch();
											}}>{mode}</button
										>
									{/each}
								</div>
							</div>
							<div class="min-h-0 flex-1 overflow-y-auto px-2.5 pb-3">
								{#if searchResults && searchResults.results.length === 0}
									<div class="px-3 py-10 text-center">
										<p class="text-[14px] font-medium">No matches</p>
										<p class="text-secondary mt-1 leading-relaxed">
											Nothing on screen matched “<span class="bidi">{query}</span>” in this range.
											Try fewer words, or widen the date range.
										</p>
									</div>
								{/if}
								{#each searchResults?.results ?? [] as hit (hit.frame.id)}
									<button
										class="mb-1.5 flex h-[84px] w-full items-center gap-3 rounded-[10px] border p-2 text-left transition-colors"
										style="border-color: {selected?.id === hit.frame.id
											? 'var(--border-focus)'
											: 'transparent'}; background: {selected?.id === hit.frame.id
											? 'var(--bg-elevated)'
											: 'transparent'}"
										onclick={() => selectFrame(hit.frame.id)}
									>
										{#if thumbUrls[hit.frame.id]}
											<img
												src={thumbUrls[hit.frame.id]}
												alt=""
												class="h-[54px] w-[96px] flex-none rounded-[6px] object-cover"
											/>
										{:else}
											<div class="h-[54px] w-[96px] flex-none rounded-[6px]" style="background: var(--bg-void)"></div>
										{/if}
										<span class="min-w-0 flex-1">
											<span class="flex items-baseline justify-between gap-2">
												<span class="flex min-w-0 items-center gap-1.5">
													<span class="h-2 w-2 flex-none rounded-full" style="background: {appColor(hit.frame.app_process)}"></span>
													<span class="truncate text-[12.5px] font-semibold">{hit.frame.app_display_name || hit.frame.app_process}</span>
												</span>
												<span class="mono flex-none text-[11px]" style="color: var(--text-muted)">{fmtTime(hit.frame.captured_at_ms)}</span>
											</span>
											<span
												class="bidi mt-1 line-clamp-2 block text-[12px] leading-snug"
												style="color: var(--text-secondary)">{@html safeSnippet(hit.snippet)}</span
											>
										</span>
									</button>
								{/each}
							</div>
						</div>
					</aside>

					<!-- Stage -->
					<section class="relative flex min-w-0 flex-1 flex-col" style="background: var(--bg-void)">
						{#if selected}
							<!-- Glass HUD -->
							<div class="pointer-events-none absolute inset-x-0 top-3 z-20 flex justify-center px-4">
								<div class="glass pointer-events-auto flex max-w-full items-center gap-2.5 rounded-[12px] px-3 py-2 shadow-2xl">
									<span
										class="flex flex-none items-center gap-1.5 rounded-full px-2 py-0.5 text-[11.5px] font-semibold"
										style="background: {appColor(selected.app_process)}22; color: {appColor(selected.app_process)}"
									>
										<span class="h-1.5 w-1.5 rounded-full" style="background: {appColor(selected.app_process)}"></span>
										{selected.app_display_name || selected.app_process}
									</span>
									<span class="bidi max-w-[360px] truncate text-[12.5px]" title={selected.window_title}>
										{selected.window_title || '—'}
									</span>
									<span class="mono flex-none text-[11.5px]" style="color: var(--text-muted)">
										{fmtDateTime(selected.captured_at_ms)}
									</span>
									<span class="h-5 w-px flex-none" style="background: var(--border-subtle)"></span>
									<button class="btn !h-7 !px-2.5 !text-[12px]" onclick={() => copyText(selected!.ocr_text, 'All text copied')}>
										<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="9" y="9" width="12" height="12" rx="2" /><path d="M5 15V5a2 2 0 0 1 2-2h10" /></svg>
										Copy All Text
									</button>
									<button
										class="btn !h-7 !px-2.5 !text-[12px] {selectTextMode ? 'btn-active' : ''}"
										aria-pressed={selectTextMode}
										onclick={() => {
											selectTextMode = !selectTextMode;
											selectedWords = [];
										}}
									>
										Select Text
									</button>
									<button class="btn btn-danger !h-7 !px-2.5 !text-[12px]" onclick={deleteSelected}>
										<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 7h16M9 7V4h6v3m-8 0 1 13h8l1-13" /></svg>
										Delete Frame
									</button>
								</div>
							</div>

							<!-- Screenshot + OCR overlay -->
							<div class="flex min-h-0 flex-1 items-center justify-center px-6 pt-14 pb-5">
								<div
									class="relative max-h-full"
									style="aspect-ratio: {selected.image_width} / {selected.image_height}; width: min(100%, calc((100vh - 280px) * {selected.image_width /
										selected.image_height})); box-shadow: var(--shadow-stage); border-radius: 8px"
								>
									{#if imgSrc}
										<img
											src={imgSrc}
											alt="Captured frame from {selected.app_display_name}"
											class="absolute inset-0 h-full w-full rounded-[8px] object-fill select-none"
											draggable="false"
											onerror={onImgError}
										/>
									{/if}
									<div class="absolute inset-0" role="group" aria-label="OCR word overlay">
										{#each selected.word_boxes as word, i (i)}
											{#if selectTextMode || matchedWordIndexes.has(i)}
												<div
													class="word-box {selectTextMode
														? selectedWords.includes(i)
															? 'selected'
															: 'selectable'
														: 'matched'}"
													style="left: {word.x * 100}%; top: {word.y * 100}%; width: {word.width * 100}%; height: {word.height * 100}%"
													title={word.text}
													role="button"
													tabindex="-1"
													aria-label={word.text}
													onpointerdown={(e) => wordPointerDown(i, e)}
													onpointerenter={() => wordPointerEnter(i)}
												></div>
											{/if}
										{/each}
									</div>
								</div>
							</div>
							{#if selectTextMode}
								<p class="flex-none pb-2 text-center text-[12px]" style="color: var(--accent-emerald)">
									Click or drag across words to copy them • Esc to exit
								</p>
							{/if}
						{:else}
							<div class="flex flex-1 flex-col items-center justify-center gap-2 px-8 text-center">
								<svg width="44" height="44" viewBox="0 0 24 24" fill="none" stroke="#2A2F3D" stroke-width="1.4"><circle cx="12" cy="12" r="9" /><path d="M12 3v4M12 17v4M3 12h4M17 12h4" stroke-linecap="round" /></svg>
								<p class="text-[15px] font-semibold">No frames yet</p>
								<p class="text-secondary max-w-[420px] leading-relaxed">
									{#if status?.paused}
										Capture is paused. Resume it and ScreenVault will start building your
										searchable screen memory.
									{:else}
										ScreenVault is watching for screen changes. Your first frames will appear
										here within a few seconds — then search anything you have seen.
									{/if}
								</p>
								{#if status?.paused}
									<button class="btn btn-accent mt-2" onclick={togglePause}>Resume capture</button>
								{/if}
							</div>
						{/if}
					</section>
				</div>

				<!-- Timeline dock -->
				<footer
					class="flex h-[92px] flex-none flex-col justify-center gap-2 border-t px-4"
					style="border-color: var(--border-subtle); background: var(--bg-surface)"
				>
					<div class="flex items-center gap-3">
						<button class="icon-btn" aria-label="Previous frame" title="Previous frame (←)" disabled={visibleTimeline.length === 0} onclick={() => step(-1)}>
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m14 6-6 6 6 6" /></svg>
						</button>
						<button class="icon-btn" aria-label="Next frame" title="Next frame (→)" disabled={visibleTimeline.length === 0} onclick={() => step(1)}>
							<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m10 6 6 6-6 6" /></svg>
						</button>
						<span class="mono text-[12px]" style="color: var(--text-secondary)">
							{#if visibleTimeline.length > 0}
								Frame {selectedIndex === -1 ? '—' : selectedIndex + 1} of {visibleTimeline.length}
							{:else}
								No frames in range
							{/if}
						</span>
						{#if selected}
							<span class="mono text-[12px]" style="color: var(--text-muted)">{fmtDateTime(selected.captured_at_ms)}</span>
						{/if}
						<div class="ml-auto flex overflow-hidden rounded-[8px] border" style="border-color: var(--border-subtle)">
							{#each [1, 6, 24] as h (h)}
								<button
									class="mono px-2.5 py-1 text-[11.5px] font-medium"
									style="background: {zoomHours === h ? 'var(--bg-elevated)' : 'transparent'}; color: {zoomHours === h
										? 'var(--accent-emerald)'
										: 'var(--text-muted)'}"
									onclick={() => (zoomHours = h as 1 | 6 | 24)}>{h}h</button
								>
							{/each}
						</div>
					</div>

					<!-- Filmstrip -->
					<div
						bind:this={filmstripEl}
						class="relative h-12 cursor-pointer touch-none rounded-[8px]"
						style="background: var(--bg-void)"
						role="slider"
						aria-label="Timeline scrubber"
						aria-valuemin="0"
						aria-valuemax={visibleTimeline.length}
						aria-valuenow={selectedIndex + 1}
						tabindex="0"
						onpointerdown={(e) => {
							scrubbing = true;
							(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
							seekFromEvent(e);
						}}
						onpointermove={(e) => {
							filmstripHover(e);
							if (scrubbing) seekFromEvent(e);
						}}
						onpointerup={() => (scrubbing = false)}
						onpointerleave={() => (hoverFrame = null)}
						onkeydown={(e) => {
							if (e.key === 'ArrowLeft') step(-1);
							if (e.key === 'ArrowRight') step(1);
						}}
					>
						{#each visibleTimeline as f (f.id)}
							<span
								class="absolute top-1.5 h-[26px] w-px"
								style="left: {xPct(f.captured_at_ms)}%; background: {f.id === selected?.id
									? 'var(--accent-emerald)'
									: 'rgba(255,255,255,.22)'}"
							></span>
						{/each}
						{#each segments as seg, i (i)}
							<span
								class="absolute bottom-0 h-[6px] rounded-sm"
								style="left: {seg.left}%; width: {Math.max(seg.width, 0.4)}%; background: {appColor(seg.app)}"
							></span>
						{/each}
						{#if selected && selectedIndex !== -1}
							<span
								class="absolute top-0 bottom-0 w-[2px]"
								style="left: {xPct(selected.captured_at_ms)}%; background: var(--accent-emerald)"
							>
								<span
									class="absolute top-1/2 left-1/2 h-3 w-3 -translate-x-1/2 -translate-y-1/2 rounded-full border-2"
									style="background: var(--bg-void); border-color: var(--accent-emerald)"
								></span>
							</span>
						{/if}
						{#if hoverFrame}
							<div
								class="glass pointer-events-none absolute bottom-[54px] z-30 w-[160px] -translate-x-1/2 rounded-[10px] p-1.5 shadow-2xl"
								style="left: clamp(84px, {hoverFrame.xPct}%, calc(100% - 84px))"
							>
								{#if thumbUrls[hoverFrame.frame.id]}
									<img src={thumbUrls[hoverFrame.frame.id]} alt="" class="h-[90px] w-full rounded-[6px] object-cover" />
								{:else}
									<div class="h-[90px] w-full rounded-[6px]" style="background: var(--bg-void)"></div>
								{/if}
								<p class="mono mt-1 truncate px-0.5 text-[10.5px]" style="color: var(--text-secondary)">
									{fmtTime(hoverFrame.frame.captured_at_ms)} • {hoverFrame.frame.app_display_name}
								</p>
							</div>
						{/if}
					</div>
				</footer>
			{:else if view === 'activity'}
				<div class="min-h-0 flex-1 overflow-y-auto p-6">
					<h1 class="text-[18px] font-semibold">Activity</h1>
					<p class="text-secondary mt-0.5">Everything below is computed locally from your frame database.</p>
					{#if activity}
						<div class="mt-5 grid grid-cols-4 gap-3">
							{#each [{ label: 'Active Screen Time Today', value: fmtDuration(activity.estimated_active_today_ms), sub: `estimated • frames × ${activity.capture_interval_secs}s` }, { label: 'Frames Indexed', value: fmtCount(activity.totals.frame_count), sub: `${fmtCount(activity.frames_last_24h)} in the last 24h` }, { label: 'Words Searchable', value: fmtCount(activity.totals.approx_words), sub: 'Arabic + English OCR' }, { label: 'Disk Footprint', value: fmtBytes(activity.totals.image_bytes + (storage?.db_bytes ?? 0)), sub: `${fmtBytes(activity.totals.image_bytes)} frames • ${fmtBytes(storage?.db_bytes ?? 0)} database` }] as kpi (kpi.label)}
								<div class="card p-4">
									<p class="label-muted">{kpi.label}</p>
									<p class="mono mt-2 text-[26px] font-semibold tracking-tight">{kpi.value}</p>
									<p class="text-muted mt-1">{kpi.sub}</p>
								</div>
							{/each}
						</div>

						<div class="mt-4 grid grid-cols-2 gap-3">
							<div class="card p-4">
								<p class="label-muted mb-3">App breakdown</p>
								{#if activity.apps.length === 0}
									<p class="text-secondary">No frames yet.</p>
								{/if}
								{#each activity.apps as app (app.app_process)}
									<div class="mb-3">
										<div class="mb-1 flex items-baseline justify-between text-[12.5px]">
											<span class="flex items-center gap-1.5 font-medium">
												<span class="h-2 w-2 rounded-full" style="background: {appColor(app.app_process)}"></span>
												{app.app_display_name || app.app_process}
											</span>
											<span class="mono" style="color: var(--text-muted)">
												{fmtDuration(app.estimated_active_ms)} • {Math.round((app.estimated_active_ms / activityTotalMs) * 100)}% • {fmtCount(app.frame_count)} frames
											</span>
										</div>
										<div class="h-[7px] overflow-hidden rounded-full" style="background: var(--bg-void)">
											<div
												class="h-full rounded-full"
												style="width: {(app.estimated_active_ms / activityMaxMs) * 100}%; background: {appColor(app.app_process)}"
											></div>
										</div>
									</div>
								{/each}
							</div>

							<div class="card p-4">
								<p class="label-muted mb-3">Frames by hour (last 24h)</p>
								<div class="flex h-[168px] items-end gap-[3px]">
									{#each activity.hourly as h (h.hour_utc)}
										<div
											class="flex-1 rounded-t-[3px] transition-all"
											style="height: {Math.max(2, (h.frame_count / hourlyMax) * 100)}%; background: {h.frame_count > 0
												? 'var(--accent-emerald)'
												: '#232836'}; opacity: {h.frame_count > 0 ? 0.55 + 0.45 * (h.frame_count / hourlyMax) : 1}"
											title="{localHourLabel(h.hour_utc)} — {h.frame_count} frames"
										></div>
									{/each}
								</div>
								<div class="mono mt-2 flex justify-between text-[10px]" style="color: var(--text-muted)">
									<span>{localHourLabel(activity.hourly[0]?.hour_utc ?? 0)}</span>
									<span>{localHourLabel(activity.hourly[12]?.hour_utc ?? 12)}</span>
									<span>{localHourLabel(activity.hourly[23]?.hour_utc ?? 23)}</span>
								</div>
							</div>
						</div>
					{:else}
						<p class="text-secondary mt-6">Loading activity…</p>
					{/if}
				</div>
			{:else if view === 'privacy' && settings}
				<div class="min-h-0 flex-1 overflow-y-auto p-6">
					<div class="mx-auto max-w-[760px]">
						<h1 class="text-[18px] font-semibold">Privacy</h1>
						<p class="text-secondary mt-0.5 leading-relaxed">
							The guard runs <em>before</em> any pixels are captured: when a sensitive window is in
							front, ScreenVault skips the tick entirely — no image, no OCR text, no title is stored.
						</p>

						<div class="card mt-5 p-4">
							<div class="flex items-center justify-between">
								<div>
									<p class="text-[13.5px] font-semibold">Sensitive-app guard</p>
									<p class="text-secondary mt-0.5">Skip password managers, private browsing, banking, and credential prompts.</p>
								</div>
								<button
									class="switch {settings.sensitive_guard_enabled ? 'on' : ''}"
									role="switch"
									aria-checked={settings.sensitive_guard_enabled}
									aria-label="Sensitive-app guard"
									onclick={() => saveSettingsPatch({ sensitive_guard_enabled: !settings!.sensitive_guard_enabled })}
								></button>
							</div>
							<div class="mt-3 flex flex-wrap gap-1.5">
								{#each sensitivePatterns as pattern (pattern)}
									<span class="mono rounded-full border px-2 py-0.5 text-[11px]" style="border-color: var(--border-subtle); color: {settings.sensitive_guard_enabled ? 'var(--text-secondary)' : 'var(--text-muted)'}; opacity: {settings.sensitive_guard_enabled ? 1 : 0.5}">
										{pattern}
									</span>
								{/each}
							</div>
						</div>

						<div class="card mt-3 p-4">
							<p class="text-[13.5px] font-semibold">Custom blacklist</p>
							<p class="text-secondary mt-0.5">
								Always enforced, even if the built-in guard is off. Case-insensitive substring match
								against the app name and window title.
							</p>
							<div class="mt-3 flex gap-2">
								<input
									class="input bidi flex-1"
									placeholder="e.g. mybank, SecretProject, كلمة سرية"
									bind:value={blacklistInput}
									onkeydown={(e) => {
										if (e.key === 'Enter' && blacklistInput.trim()) {
											void saveSettingsPatch({
												custom_blacklist: [...settings!.custom_blacklist, blacklistInput.trim()]
											});
											blacklistInput = '';
										}
									}}
								/>
								<button
									class="btn"
									disabled={!blacklistInput.trim()}
									onclick={() => {
										void saveSettingsPatch({
											custom_blacklist: [...settings!.custom_blacklist, blacklistInput.trim()]
										});
										blacklistInput = '';
									}}>Add</button
								>
							</div>
							{#if settings.custom_blacklist.length === 0}
								<p class="text-muted mt-3">No custom rules yet.</p>
							{:else}
								<div class="mt-3 flex flex-wrap gap-1.5">
									{#each settings.custom_blacklist as rule (rule)}
										<span class="flex items-center gap-1.5 rounded-full border py-0.5 pr-1.5 pl-2.5 text-[12px]" style="border-color: rgba(239,68,68,.4); background: var(--danger-dim)">
											<span class="bidi">{rule}</span>
											<button
												class="icon-btn !h-5 !w-5"
												aria-label="Remove {rule}"
												onclick={() =>
													saveSettingsPatch({
														custom_blacklist: settings!.custom_blacklist.filter((r) => r !== rule)
													})}
											>
												<svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M18 6 6 18M6 6l12 12" /></svg>
											</button>
										</span>
									{/each}
								</div>
							{/if}
						</div>

						<div class="card mt-3 grid grid-cols-2 gap-6 p-4">
							<div>
								<p class="text-[13.5px] font-semibold">Retention</p>
								<p class="text-secondary mt-0.5">Frames older than this are pruned automatically.</p>
								<select
									class="select mt-3 w-full"
									value={settings.retention_days}
									onchange={(e) =>
										saveSettingsPatch({ retention_days: Number((e.currentTarget as HTMLSelectElement).value) })}
								>
									<option value={7}>7 days</option>
									<option value={14}>14 days</option>
									<option value={30}>30 days</option>
									<option value={90}>90 days</option>
								</select>
							</div>
							<div>
								<p class="text-[13.5px] font-semibold">
									Disk cap <span class="mono ml-1" style="color: var(--accent-emerald)">{Math.round(settings.max_disk_bytes / 1024 ** 3)} GB</span>
								</p>
								<p class="text-secondary mt-0.5">Oldest frames are pruned first when the cap is exceeded.</p>
								<input
									type="range"
									class="mt-3.5 w-full"
									min="2"
									max="50"
									step="1"
									value={Math.round(settings.max_disk_bytes / 1024 ** 3)}
									oninput={(e) =>
										settings &&
										(settings = {
											...settings,
											max_disk_bytes: Number((e.currentTarget as HTMLInputElement).value) * 1024 ** 3
										})}
									onchange={() => settings && saveSettingsPatch({ max_disk_bytes: settings.max_disk_bytes })}
								/>
								<div class="mono flex justify-between text-[10px]" style="color: var(--text-muted)"><span>2 GB</span><span>50 GB</span></div>
							</div>
						</div>

						<div class="mt-3 rounded-[12px] border p-4" style="border-color: rgba(239,68,68,.4); background: rgba(239,68,68,.05)">
							<p class="text-[13.5px] font-semibold" style="color: #F87171">Panic wipe</p>
							<p class="text-secondary mt-0.5 leading-relaxed">
								Deletes every frame and image immediately. Settings are kept. This cannot be undone.
							</p>
							<label class="mt-3 flex cursor-pointer items-center gap-2 text-[13px]">
								<input type="checkbox" bind:checked={wipeChecked} />
								I understand this erases my entire screen memory
							</label>
							<div class="mt-3 flex gap-2">
								<input class="input mono w-[160px]" placeholder="Type WIPE" bind:value={wipeText} />
								<button
									class="btn btn-danger"
									disabled={!wipeChecked || wipeText !== 'WIPE'}
									onclick={async () => {
										const n = await api.wipeAll();
										wipeChecked = false;
										wipeText = '';
										showToast(`Wiped ${fmtCount(n)} frames`);
										selected = null;
										await refreshTimeline(false);
										await refreshStatus();
										await refreshAppsAndStorage();
									}}
								>
									Wipe everything
								</button>
							</div>
						</div>
					</div>
				</div>
			{:else if view === 'settings' && settings}
				<div class="min-h-0 flex-1 overflow-y-auto p-6">
					<div class="mx-auto max-w-[760px]">
						<h1 class="text-[18px] font-semibold">Settings</h1>
						<p class="text-secondary mt-0.5">Changes save immediately and apply to the capture worker live.</p>

						<div class="card mt-5 p-4">
							<p class="text-[13.5px] font-semibold">Global hotkey</p>
							<p class="text-secondary mt-0.5">Summons ScreenVault and focuses search from any app.</p>
							<div class="mt-3 flex flex-wrap items-center gap-3">
								<button
									class="btn mono {recordingHotkey ? 'btn-active' : ''}"
									onclick={() => (recordingHotkey = true)}
								>
									{recordingHotkey ? 'Press a key combination… (Esc cancels)' : settings.hotkey}
								</button>
								{#if status?.hotkey}
									{#if status.hotkey.registered && !status.hotkey.using_fallback}
										<span class="flex items-center gap-1.5 text-[12px] font-medium" style="color: var(--accent-emerald)">
											<span class="live-dot"></span> Registered
										</span>
									{:else if status.hotkey.registered && status.hotkey.using_fallback}
										<span class="text-[12px] font-medium" style="color: var(--highlight)" title={status.hotkey.error ?? ''}>
											Registered (fallback: {status.hotkey.registered}) — {settings.hotkey} was refused
										</span>
									{:else}
										<span class="text-[12px] font-medium" style="color: var(--danger)" title={status.hotkey.error ?? ''}>
											Not registered{status.hotkey.error ? `: ${status.hotkey.error}` : ''}
										</span>
									{/if}
								{/if}
							</div>
						</div>

						<div class="card mt-3 p-4">
							<p class="text-[13.5px] font-semibold">Capture interval</p>
							<p class="text-secondary mt-0.5">How often ScreenVault checks for screen changes. Unchanged screens are skipped by frame diff.</p>
							<div class="mt-3 flex overflow-hidden rounded-[9px] border" style="border-color: var(--border-subtle); width: fit-content">
								{#each [2, 3, 5, 10] as secs (secs)}
									<button
										class="mono px-4 py-1.5 text-[12.5px] font-medium"
										style="background: {settings.capture_interval_secs === secs ? 'var(--bg-elevated)' : 'transparent'}; color: {settings.capture_interval_secs === secs
											? 'var(--accent-emerald)'
											: 'var(--text-muted)'}"
										onclick={() => saveSettingsPatch({ capture_interval_secs: secs })}>{secs}s</button
									>
								{/each}
							</div>

							<div class="mt-6 grid grid-cols-2 gap-6">
								<div>
									<p class="text-[13.5px] font-semibold">
										WebP quality <span class="mono ml-1" style="color: var(--accent-emerald)">{settings.webp_quality}</span>
									</p>
									<p class="text-secondary mt-0.5">Higher keeps text crisper; lower saves disk.</p>
									<input
										type="range"
										class="mt-3 w-full"
										min="60"
										max="90"
										step="1"
										value={settings.webp_quality}
										oninput={(e) =>
											settings && (settings = { ...settings, webp_quality: Number((e.currentTarget as HTMLInputElement).value) })}
										onchange={() => settings && saveSettingsPatch({ webp_quality: settings.webp_quality })}
									/>
									<div class="mono flex justify-between text-[10px]" style="color: var(--text-muted)"><span>60</span><span>90</span></div>
								</div>
								<div>
									<p class="text-[13.5px] font-semibold">
										Diff sensitivity <span class="mono ml-1" style="color: var(--accent-emerald)">{settings.diff_threshold_pct.toFixed(1)}%</span>
									</p>
									<p class="text-secondary mt-0.5">Screen change needed to store a new frame. Lower captures more.</p>
									<input
										type="range"
										class="mt-3 w-full"
										min="0.5"
										max="5"
										step="0.5"
										value={settings.diff_threshold_pct}
										oninput={(e) =>
											settings && (settings = { ...settings, diff_threshold_pct: Number((e.currentTarget as HTMLInputElement).value) })}
										onchange={() => settings && saveSettingsPatch({ diff_threshold_pct: settings.diff_threshold_pct })}
									/>
									<div class="mono flex justify-between text-[10px]" style="color: var(--text-muted)"><span>0.5%</span><span>5%</span></div>
								</div>
							</div>
						</div>

						<div class="card mt-3 p-4">
							<div class="flex items-center justify-between">
								<div>
									<p class="text-[13.5px] font-semibold">Launch at startup</p>
									<p class="text-secondary mt-0.5">
										{#if status?.platform === 'windows'}
											Start ScreenVault when you sign in to Windows (HKCU Run key).
										{:else}
											Windows only — this platform ({status?.platform ?? 'demo'}) stores the preference without OS effect.
										{/if}
									</p>
								</div>
								<button
									class="switch {settings.launch_at_startup ? 'on' : ''}"
									role="switch"
									aria-checked={settings.launch_at_startup}
									aria-label="Launch at startup"
									onclick={() => saveSettingsPatch({ launch_at_startup: !settings!.launch_at_startup })}
								></button>
							</div>
						</div>

						<div class="card mt-3 p-4">
							<p class="text-[13.5px] font-semibold">Storage</p>
							{#if storage}
								<dl class="mono mt-2 space-y-1 text-[12px]" style="color: var(--text-secondary)">
									<div class="flex gap-2"><dt class="w-[110px] flex-none" style="color: var(--text-muted)">Data dir</dt><dd class="break-all">{storage.data_dir}</dd></div>
									<div class="flex gap-2"><dt class="w-[110px] flex-none" style="color: var(--text-muted)">Database</dt><dd class="break-all">{storage.db_path} ({fmtBytes(storage.db_bytes)})</dd></div>
									<div class="flex gap-2"><dt class="w-[110px] flex-none" style="color: var(--text-muted)">Frames</dt><dd>{fmtCount(storage.frame_count)} • {fmtBytes(storage.image_bytes)} of {fmtBytes(storage.max_disk_bytes)} cap • {storage.retention_days}-day retention</dd></div>
								</dl>
							{/if}
							<div class="mt-3 flex gap-2">
								<button class="btn" onclick={() => api.openDataDir()}>Open data folder</button>
								<button
									class="btn"
									onclick={async () => {
										const n = await api.pruneNow();
										showToast(n > 0 ? `Pruned ${fmtCount(n)} frames` : 'Nothing to prune');
										await refreshAppsAndStorage();
										await refreshTimeline(true);
									}}>Prune now</button
								>
							</div>
						</div>
					</div>
				</div>
			{/if}
		</main>
	</div>

	{#if toast}
		<div
			class="glass toast fixed bottom-6 left-1/2 z-[60] -translate-x-1/2 rounded-[10px] px-4 py-2.5 text-[13px] font-medium shadow-2xl"
			role="status"
		>
			{toast}
		</div>
	{/if}
</div>
