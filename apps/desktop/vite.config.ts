import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

// Tauri expects a fixed dev port and access to TAURI_ENV_* variables.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
	plugins: [tailwindcss(), sveltekit()],
	clearScreen: false,
	server: {
		port: 1420,
		strictPort: true,
		host: host || '127.0.0.1',
		hmr: host
			? {
					protocol: 'ws',
					host,
					port: 1421
				}
			: undefined,
		watch: {
			// The Rust side is watched by the Tauri CLI, not Vite.
			ignored: ['**/src-tauri/**']
		}
	},
	preview: {
		port: 1420,
		strictPort: true,
		host: '127.0.0.1'
	},
	envPrefix: ['VITE_', 'TAURI_ENV_*'],
	build: {
		// WebKit on macOS lags Chromium on Windows; match the Tauri template.
		target: process.env.TAURI_ENV_PLATFORM === 'windows' ? 'chrome105' : 'safari13',
		minify: !process.env.TAURI_ENV_DEBUG ? 'esbuild' : false,
		sourcemap: !!process.env.TAURI_ENV_DEBUG
	}
});
