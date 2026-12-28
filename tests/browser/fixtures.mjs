import { test as base, expect } from '@playwright/test';
import fs from 'node:fs/promises';
import { sourceIdentity } from '../../scripts/verification/identity.mjs';
export const test = base.extend({
  readySpeech: async ({ page, session }, use) => {
    const previous = await session.invoke('get_all_settings');
    const provider = {
      id: 'custom:12345678-1234-1234-8234-123456789012',
      name: 'Readiness test endpoint',
      protocol: 'openai',
      base_url: 'http://127.0.0.1:1/v1',
      requires_key: false,
      supports_transcription: true,
      supports_cleanup: false,
      auth_header: null,
      extra_headers: {},
      body_overrides: null,
      transcription_models: ['synthetic-speech'],
      cleanup_models: [],
    };
    try {
      await session.invoke('save_setting', { key: 'custom_providers', value: [provider] });
      await session.invoke('save_setting', { key: 'transcription_default_model', value: `${provider.id}/synthetic-speech` });
      if (previous.transcription_fallback_models?.length) {
        await session.invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
      }
      await session.invoke('save_setting', { key: 'cleanup_enabled', value: false });
      await page.reload();
      await use();
    } finally {
      await session.invoke('save_setting', { key: 'custom_providers', value: previous.custom_providers ?? [] });
      await session.invoke('save_setting', { key: 'transcription_default_model', value: previous.transcription_default_model ?? null });
      if (previous.transcription_fallback_models?.length) {
        await session.invoke('save_setting', { key: 'transcription_fallback_models', value: previous.transcription_fallback_models });
      }
      await session.invoke('save_setting', { key: 'cleanup_enabled', value: previous.cleanup_enabled ?? true });
      await page.reload();
    }
  },
  incompleteSpeech: async ({ page, session }, use) => {
    const previous = await session.invoke('get_all_settings');
    const provider = {
      id: 'custom:12345678-1234-1234-8234-123456789013',
      name: 'Cleanup-only test endpoint',
      protocol: 'openai',
      base_url: 'http://127.0.0.1:1/v1',
      requires_key: false,
      supports_transcription: false,
      supports_cleanup: true,
      auth_header: null,
      extra_headers: {},
      body_overrides: null,
      transcription_models: [],
      cleanup_models: ['synthetic-cleanup'],
    };
    try {
      await session.invoke('save_setting', { key: 'custom_providers', value: [provider] });
      await session.invoke('save_setting', { key: 'transcription_default_model', value: `${provider.id}/unsupported-speech` });
      if (previous.transcription_fallback_models?.length) {
        await session.invoke('save_setting', { key: 'transcription_fallback_models', value: [] });
      }
      await session.invoke('save_setting', { key: 'cleanup_enabled', value: false });
      await page.reload();
      await use();
    } finally {
      await session.invoke('save_setting', { key: 'custom_providers', value: previous.custom_providers ?? [] });
      await session.invoke('save_setting', { key: 'transcription_default_model', value: previous.transcription_default_model ?? null });
      if (previous.transcription_fallback_models?.length) {
        await session.invoke('save_setting', { key: 'transcription_fallback_models', value: previous.transcription_fallback_models });
      }
      await session.invoke('save_setting', { key: 'cleanup_enabled', value: previous.cleanup_enabled ?? true });
      await page.reload();
    }
  },
  cachedCatalogs: async ({ session }, use) => {
    const original = await session.invoke('get_setting', { key: 'provider_model_cache' });
    const now = Date.now();
    const cache = Object.fromEntries(['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai'].map((provider) => [provider, {
      ids: [], everSeen: [], lastSuccessAt: now, lastAttemptAt: now,
      lastError: null, missing: {}, metadata: {}, warning: null,
    }]));
    await session.invoke('save_setting', { key: 'provider_model_cache', value: cache });
    try { await use(cache); }
    finally { await session.invoke('save_setting', { key: 'provider_model_cache', value: original ?? {} }); }
  },
  session: async ({}, use, testInfo) => {
    const access = JSON.parse(await fs.readFile(process.env.VERENU_SESSION_ACCESS_FILE, 'utf8'));
    const url = new URL(access.localAccessUrl).origin;
    const invoke = async (command, args = {}) => {
      const response = await fetch(`${url}/__verenu_dev/invoke`, { method: 'POST', headers: { Authorization: `Bearer ${access.token}`, 'Content-Type': 'application/json' }, body: JSON.stringify({ command, args }), signal: AbortSignal.timeout(30_000) });
      expect(response.ok, `Real IPC command ${command}`).toBeTruthy();
      return response.json();
    };
    const metadata = await (await fetch(`${url}/__verenu_dev/session`, { headers: { Authorization: `Bearer ${access.token}` } })).json();
    const expected = testInfo.config.updateSnapshots === 'all' && process.env.VERENU_SNAPSHOT_SOURCE_FINGERPRINT
      ? process.env.VERENU_SNAPSHOT_SOURCE_FINGERPRINT : sourceIdentity().fingerprint;
    expect(metadata.fingerprint).toBe(expected);
    await use({ access, invoke });
  },
  page: async ({ page, session }, use) => {
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    // The first visit to Sync explains itself in a dialog. Its own test starts without this.
    await page.addInitScript(() => { if (!sessionStorage.getItem('explain-sync')) localStorage.setItem('verenu-sync-explained', '1'); });
    await page.goto(session.access.localAccessUrl);
    await expect(page.getByRole('button', { name: /^Dev tests/ })).toBeVisible({ timeout: 30_000 });
    await use(page);
    expect(errors, 'No uncaught application errors').toEqual([]);
  },
});
export { expect };

/** What makes Verenu show its phone layout. */
export const androidPhone = { userAgent: 'Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131.0.0.0 Mobile Safari/537.36', viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };

/** The phone's own way back, which is also how its sheets close. */
export const phoneBack = page => page.evaluate(() => window.__verenuBack('back', 0));

/** Models & providers, wherever the layout keeps it. */
export async function openModels(page, { phone = false } = {}) {
  if (phone) {
    await page.locator('.mobile-nav').getByRole('button', { name: 'Settings', exact: true }).click();
    await page.locator('.pane.active').getByRole('button', { name: /^Models/ }).click();
  } else {
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.models"]').click();
  }
  // The page saves settings it had to tidy up while it loads, and its controls work after that.
  await expect(page.locator('.models-body:not(.hydrating)')).toBeVisible();
}

/** Style is a page of Settings on a computer. */
export async function openStyle(page) {
  if (!(await page.locator('.settings-page').isVisible())) await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.style"]').click();
  await expect(page.getByRole('heading', { name: 'Style', level: 2 })).toBeVisible();
}

// The picker lists only providers with a saved key. Present these providers as keyed without touching the real credential store.
export async function keyProviders(page, session, providers) {
  const status = await session.invoke('get_api_key_status');
  const keyed = Object.fromEntries(Object.keys(status).map(provider => [provider, status[provider] === true || providers.includes(provider)]));
  await page.route('**/__verenu_dev/invoke', async route => {
    if (route.request().postDataJSON()?.command !== 'get_api_key_status') return route.fallback();
    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(keyed) });
  });
}

// Dictating adds to a lifetime counter, which these direct inserts skip. Home hides its stats while it is zero.
export function countWords(db, words) {
  db.prepare('INSERT INTO lifetime_stats(id,total_words) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET total_words=total_words+excluded.total_words').run(words);
}
