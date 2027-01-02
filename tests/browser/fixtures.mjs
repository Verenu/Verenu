import { test as base, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';
import fs from 'node:fs/promises';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { isDeepStrictEqual } from 'node:util';
import { sourceIdentity } from '../../scripts/verification/identity.mjs';
import { defaultMicGain } from '../../src/lib/components/settings/audioGain.ts';

/** What `session` puts back after every test, in this order. The value is what an unset setting means. */
const SETTINGS = {
  custom_providers: [], transcription_default_model: null, cleanup_default_model: null, transcription_model: null, cleanup_model: null,
  transcription_provider: 'groq', cleanup_provider: 'groq', transcription_models_by_provider: {}, cleanup_models_by_provider: {},
  transcription_fallback_models: [], cleanup_fallback_models: [], dual_transcription_enabled: false, model_selection_mode: 'manual',
  model_picker: null, advanced_model_ui: false, provider_model_cache: {}, transcription_language: 'en', cleanup_enabled: true,
  cleanup_intensity: 'medium', default_tone: 'casual', voice_commands_enabled: false, contextual_formatting_enabled: true,
  custom_themes: null, custom_theme: null, accent_color: null, appearance_mode: 'system', interface_font: 'default', nightly_art_enabled: true,
  legacy_features_enabled: false, cleanup_cache_enabled: true, history_retention: '30 days', github_username: '', send_phrase: 'okay, send it', send_phrase_enabled: false,
  mic_gain: defaultMicGain(false), noise_reduction: true, echo_cancellation: false, duck_target: 100,
  linux_handsfree_key: 'Space', linux_cancel_key: 'Escape', sync_muting_enabled: false, sync_mute_allowed: false, sync_pause_media: true,
  group_suggestion_done: false, group_suggestion_shown_at: null, setup_complete: true, setup_progress: null,
};

/** A page that can use one made-up endpoint. Nothing answers at its address. */
const withSpeech = (id, name, supports_transcription, model) => async ({ page, session }, use) => {
  const provider = {
    id, name, protocol: 'openai', base_url: 'http://127.0.0.1:1/v1', requires_key: false,
    supports_transcription, supports_cleanup: !supports_transcription, auth_header: null, extra_headers: {}, body_overrides: null,
    transcription_models: supports_transcription ? [model] : [], cleanup_models: supports_transcription ? [] : ['synthetic-cleanup'],
  };
  await session.save({ custom_providers: [provider], transcription_default_model: `${id}/${model}`, transcription_fallback_models: [], cleanup_enabled: false });
  await page.reload();
  await use();
};

export const test = base.extend({
  readySpeech: withSpeech('custom:12345678-1234-1234-8234-123456789012', 'Readiness test endpoint', true, 'synthetic-speech'),
  incompleteSpeech: withSpeech('custom:12345678-1234-1234-8234-123456789013', 'Cleanup-only test endpoint', false, 'unsupported-speech'),
  cachedCatalogs: async ({ session }, use) => {
    const now = Date.now();
    const cache = Object.fromEntries(['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai'].map((provider) => [provider, {
      ids: [], everSeen: [], lastSuccessAt: now, lastAttemptAt: now,
      lastError: null, missing: {}, metadata: {}, warning: null,
    }]));
    await session.save({ provider_model_cache: cache });
    await use(cache);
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
    const save = async (values) => { for (const [key, value] of Object.entries(values)) await invoke('save_setting', { key, value }); };
    const before = await invoke('get_all_settings');
    try {
      await use({ access, invoke, save, setting: key => invoke('get_setting', { key }) });
    } finally {
      // Saving one setting can change another, so look again after the first round.
      for (let round = 0; round < 2; round += 1) {
        const after = await invoke('get_all_settings');
        for (const [key, unset] of Object.entries(SETTINGS)) {
          const value = before[key] ?? unset;
          if (!isDeepStrictEqual(after[key] ?? unset, value)) await save({ [key]: value });
        }
      }
    }
  },
  page: async ({ page, session }, use) => {
    const errors = [];
    page.heldCommands = [];
    page.on('pageerror', (error) => errors.push(error.message));
    // The first visit to Sync explains itself in a dialog. Its own test starts without this.
    await page.addInitScript(() => { if (!sessionStorage.getItem('explain-sync')) localStorage.setItem('verenu-sync-explained', '1'); });
    await page.goto(session.access.localAccessUrl);
    await expect(page.getByRole('button', { name: /^Dev tests/ })).toBeVisible({ timeout: 30_000 });
    try {
      await use(page);
    } finally {
      await Promise.all(page.heldCommands.map(release => release()));
      await page.unrouteAll({ behavior: 'ignoreErrors' });
    }
    expect(errors, 'No uncaught application errors').toEqual([]);
  },
});
export { expect };

const COMMANDS = '**/__verenu_dev/invoke';
const asks = (request, command, key) => request?.command === command && (!key || request.args?.key === key);

/**
 * Holds back a command of the page, for one setting if `key` is given, until `release` or the end of the test. `sent` resolves when it arrives.
 * With `answered`, the backend has run it and only its answer waits, which `sent` holds. `reply` is an answer without the backend, `once` holds only the first.
 */
export async function holdCommand(page, command, key, { answered = false, once = false, reply } = {}) {
  const sent = Promise.withResolvers();
  const held = Promise.withResolvers();
  const done = Promise.withResolvers();
  let caught = false;
  const release = () => { held.resolve(); return caught ? done.promise : undefined; };
  (page.heldCommands ??= []).push(release);
  await page.route(COMMANDS, async (route) => {
    if ((once && caught) || !asks(route.request().postDataJSON(), command, key)) return route.fallback();
    caught = true;
    const response = answered ? await route.fetch() : null;
    sent.resolve(response);
    await held.promise;
    try { await (reply ? route.fulfill(reply) : response ? route.fulfill({ response }) : route.fallback()); } finally { done.resolve(); }
  });
  return { sent: sent.promise, release };
}

/** The next answer to a command of the page. */
export const answerTo = (page, command, key) => page.waitForResponse(response => response.url().includes('/__verenu_dev/invoke') && asks(response.request().postDataJSON(), command, key));

/** Sends an event the way the backend does. */
export const emit = (page, event, payload) => page.evaluate(async ([event, payload]) => (await import('/src/lib/tauri.ts')).emit(event, payload), [event, payload]);
/** Tells the page that an agent changed these settings. */
export const agentChanged = (page, ...keys) => emit(page, 'verenu:agent-settings-changed', keys);

/** The session's own folder, and its database, which only a test session with made-up data may hand out. */
export const sessionDirectory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
export function openDatabase() {
  const manifest = JSON.parse(readFileSync(path.join(sessionDirectory, 'session.json'), 'utf8'));
  expect(manifest.syntheticSeed, 'Only seed an owned public fixture database').toBe(true);
  const db = new DatabaseSync(path.join(sessionDirectory, 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  return db;
}

/** One page of Settings, by the name it has in the code. */
export async function openSettings(page, section) {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator(`[data-debug-id="settings.${section}"]`).click();
}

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
    await openSettings(page, 'models');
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
