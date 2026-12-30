/** Display formatting + app colors + snippet sanitizing. */

const APP_COLORS: Record<string, string> = {
	'Code.exe': '#2563EB',
	'chrome.exe': '#F59E0B',
	'WINWORD.EXE': '#1D4ED8',
	'WindowsTerminal.exe': '#10B981',
	'Obsidian.exe': '#8B5CF6',
	'msedge.exe': '#0EA5E9',
	'firefox.exe': '#F97316',
	'slack.exe': '#A855F7',
	'Teams.exe': '#6366F1',
	'OUTLOOK.EXE': '#0284C7',
	'EXCEL.EXE': '#16A34A',
	'POWERPNT.EXE': '#EA580C',
	'explorer.exe': '#EAB308',
	'notepad.exe': '#94A3B8'
};

const FALLBACK_COLORS = ['#38BDF8', '#FB7185', '#34D399', '#FBBF24', '#A78BFA', '#F472B6', '#2DD4BF'];

export function appColor(process: string): string {
	if (APP_COLORS[process]) return APP_COLORS[process];
	let h = 0;
	for (const c of process) h = (h * 31 + c.charCodeAt(0)) >>> 0;
	return FALLBACK_COLORS[h % FALLBACK_COLORS.length];
}

export function fmtTime(ms: number): string {
	return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
}

export function fmtDateTime(ms: number): string {
	const d = new Date(ms);
	const today = new Date();
	const sameDay = d.toDateString() === today.toDateString();
	const time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
	if (sameDay) return `Today ${time}`;
	return `${d.toLocaleDateString([], { month: 'short', day: 'numeric' })} ${time}`;
}

export function fmtBytes(bytes: number): string {
	if (bytes < 1024) return `${bytes} B`;
	if (bytes < 1024 ** 2) return `${(bytes / 1024).toFixed(1)} KB`;
	if (bytes < 1024 ** 3) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
	return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
}

export function fmtDuration(ms: number): string {
	const mins = Math.round(ms / 60_000);
	if (mins < 60) return `${mins}m`;
	const h = Math.floor(mins / 60);
	const m = mins % 60;
	return m === 0 ? `${h}h` : `${h}h ${m}m`;
}

export function fmtCount(n: number): string {
	return n.toLocaleString();
}

/**
 * Backend snippets contain <mark> tags around raw OCR text. Escape
 * everything, then restore only the mark tags, so captured screen
 * text can never inject HTML into the webview.
 */
export function safeSnippet(snippet: string): string {
	return snippet
		.replace(/&/g, '&amp;')
		.replace(/</g, '&lt;')
		.replace(/>/g, '&gt;')
		.replace(/&lt;mark&gt;/g, '<mark>')
		.replace(/&lt;\/mark&gt;/g, '</mark>');
}
