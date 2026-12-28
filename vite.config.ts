import { execSync } from 'node:child_process';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { svelteTesting } from '@testing-library/svelte/vite';
import pkg from './package.json';
import { crashMapPlugin } from './scripts/crash-map.mjs';
import { touchHover } from './scripts/touch-hover.mjs';

const allowedDevHosts = process.env.VERENU_DEV_ORIGINS?.split(',').flatMap((origin) => {
  try {
    const hostname = new URL(origin.trim()).hostname;
    return hostname ? [hostname] : [];
  } catch {
    return [];
  }
});

function git(command: string): string {
  try {
    return execSync(command, { stdio: ['ignore', 'pipe', 'ignore'] })
      .toString()
      .trim();
  } catch {
    return '';
  }
}

const gitSha = git('git rev-parse --short HEAD') || 'unknown';
const gitBranch = git('git rev-parse --abbrev-ref HEAD') || 'unknown';
const gitDirty = git('git status --porcelain') !== '';
const buildTime = new Date().toISOString();
const emitPrivateErrorTrackingMaps = process.env.VERENU_POSTHOG_SOURCE_MAPS === 'true';

export default defineConfig({
  plugins: [svelte(), crashMapPlugin({ keepMaps: emitPrivateErrorTrackingMaps || !!process.env.TAURI_DEBUG })],
  test: {
    // Component tests mount Svelte in a DOM and need the browser build; SSR render tests keep the default.
    projects: [
      { extends: true, test: { name: 'unit', include: ['src/**/*.test.ts'], exclude: ['src/**/*.dom.test.ts'] } },
      { extends: true, plugins: [svelteTesting()], test: { name: 'dom', include: ['src/**/*.dom.test.ts'], environment: 'happy-dom', setupFiles: ['src/domTestSetup.ts'] } },
    ],
  },
  css: { postcss: { plugins: [touchHover] } },
  clearScreen: false,
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
    __VERENU_GIT_SHA__: JSON.stringify(gitSha),
    __VERENU_GIT_BRANCH__: JSON.stringify(gitBranch),
    __VERENU_GIT_DIRTY__: JSON.stringify(gitDirty),
    __VERENU_BUILD_TIME__: JSON.stringify(buildTime),
  },
  server: {
    port: 1420,
    strictPort: true,
    host: '127.0.0.1',
    allowedHosts: allowedDevHosts,
    proxy: process.env.VERENU_DEV_BRIDGE_PORT ? {
      '/__verenu_dev': {
        target: `http://127.0.0.1:${process.env.VERENU_DEV_BRIDGE_PORT}`,
        rewrite: (url) => url.replace(/^\/__verenu_dev/, ''),
      },
    } : undefined,
    headers: {
      'Cache-Control': 'no-store',
    },
    watch: {
      ignored: ['**/src-tauri/**', '**/installers/**', '**/dist/**', '**/.git/**'],
    },
  },
  build: {
    target: ['es2020', 'chrome100'],
    minify: !process.env.TAURI_DEBUG,
    // Always built, because the crash map is made from them. They are not shipped.
    sourcemap: process.env.TAURI_DEBUG ? true : 'hidden',
    rollupOptions: {
      input: {
        main: 'index.html',
        pill: 'pill.html',
        update: 'update.html',
      },
    },
  },
});
