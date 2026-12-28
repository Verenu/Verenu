'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium, expect } = require('playwright/test');
const { TARGET_URL, seedDevState, closeSettings } = require('./_dev-helpers.cjs');

const base = {
  setup_complete: true,
  force_setup_on_launch: false,
  analytics_enabled: false,
  verenu_service_checks_enabled: false,
  cleanup_enabled: false,
};
const failure = {
  id: 'dictation', requested: 'Ctrl+Super', active: null, codes: [],
  note: 'No available shortcut. Change the desktop binding or choose another shortcut.',
};
const screenshotDir = process.env.SCREENSHOT_DIR;
const screenshotNames = new Set((process.env.SCREENSHOT_NAMES || '').split(',').map(name => name.trim()).filter(Boolean));
if (screenshotDir) fs.mkdirSync(screenshotDir, { recursive: true });

(async () => {
  const browser = await chromium.launch({ headless: true });
  const errors = [];
  async function screenshot(page, name, fullPage = true) {
    if (screenshotDir && (!screenshotNames.size || screenshotNames.has(name))) {
      await page.screenshot({ path: path.join(screenshotDir, `${name}.png`), fullPage });
    }
  }
  async function open(settings = {}, localSttModels = {}, localLlmModels = {}, runtimeInstalled = false, localStates = {}) {
    const page = await browser.newPage({ viewport: localStates.android ? { width: 390, height: 844 } : { width: 900, height: 600 }, reducedMotion: 'reduce' });
    if (localStates.android) await page.addInitScript(() => { window.__VERENU_ANDROID__ = true; });
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/*', route => new URL(route.request().url()).origin === new URL(TARGET_URL).origin ? route.continue() : route.abort());
    await seedDevState(page, {
      settings: { ...base, ...settings },
      localSttModels,
      localLlmModels,
      localSttState: localStates.transcription ?? null,
      localLlmState: localStates.cleanup ?? null,
    });
    await page.addInitScript(installed => localStorage.setItem('verenu:dev-local-llm-runtime', JSON.stringify({ installed, is_downloading: false })), runtimeInstalled);
    await page.goto(TARGET_URL, { waitUntil: 'networkidle' });
    await guard(page);
    return page;
  }
  async function guard(page) {
    await page.evaluate(async () => {
      const { frontendIpcActivity } = await import('/src/lib/diagnostics.ts');
      const start = frontendIpcActivity.start.bind(frontendIpcActivity);
      window.__blockedSetupCommands = [];
      frontendIpcActivity.start = command => {
        if (/^download_|validate_api_key|start_.*recording|transcribe|check_provider_status/.test(command)) {
          window.__blockedSetupCommands.push(command);
          throw new Error(`Forbidden verification command: ${command}`);
        }
        return start(command);
      };
      const { localModelDownloads } = await import('/src/lib/components/settings/localModelDownloads.ts');
      localModelDownloads.transcription.download = async () => false;
      localModelDownloads.cleanup.download = async () => false;
    });
  }
  async function publish(page, status) {
    await page.evaluate(async item => {
      const { emit } = await import('/src/lib/tauri.ts');
      await emit('verenu:shortcuts-changed', [item]);
    }, status);
  }
  async function assertSafe(page) {
    assert.deepEqual(await page.evaluate(() => window.__blockedSetupCommands), []);
    const commands = await page.evaluate(async () => {
      const { frontendIpcActivity } = await import('/src/lib/diagnostics.ts');
      return frontendIpcActivity.snapshot().map(item => item.command);
    });
    assert(!commands.some(command => /^download_|validate_api_key|start_.*recording|transcribe|check_provider_status/.test(command)), 'No model download, provider validation, recording, or provider-status command should run');
  }

  try {
    const missing = await open();
    await expect(missing.getByText('Speech recognition needs an API key for Groq.')).toBeVisible();
    await expect(missing.getByRole('heading', { name: 'Finish dictation setup' })).toBeVisible();
    await screenshot(missing, 'missing-setup-home');
    await missing.getByRole('button', { name: 'Add API key', exact: true }).click();
    await expect(missing.locator('.settings-page').getByRole('heading', { name: 'Models & providers', exact: true })).toBeVisible();
    await expect(missing.getByRole('button', { name: 'Back to setup', exact: true })).toHaveCount(0);
    await closeSettings(missing);
    await missing.close();

    const readyCloud = await open({
      cleanup_enabled: true,
      transcription_default_model: 'groq/whisper-large-v3-turbo',
      cleanup_default_model: 'openai/gpt-4o-mini',
      __provider_connected: { groq: true, openai: true },
    });
    await expect(readyCloud.getByRole('heading', { name: /Hold Ctrl.*Super.*to dictate/ })).toBeVisible();
    await expect(readyCloud.locator('.readiness-notice, .shortcut-recovery, .error-toast')).toHaveCount(0);
    await screenshot(readyCloud, 'ready-cloud');
    await assertSafe(readyCloud);
    await readyCloud.close();

    const offlineFusion = await open({
      cleanup_enabled: true, cleanup_intensity: 'none', dual_transcription_enabled: true,
      transcription_default_model: 'local/parakeet-v3',
      transcription_fallback_models: ['groq/whisper-large-v3-turbo'],
      cleanup_default_model: 'local/readiness-missing-cleanup', cleanup_fallback_models: [],
      __provider_connected: { groq: true },
    }, { 'parakeet-v3': { downloaded: true } });
    await expect(offlineFusion.locator('.readiness-notice')).toContainText('readiness-missing-cleanup');
    await offlineFusion.evaluate(async () => {
      const { appStore } = await import('/src/lib/stores.ts'); appStore.isOnline = false;
    });
    await expect(offlineFusion.locator('.readiness-notice')).toHaveCount(0);
    await offlineFusion.setViewportSize({ width: 390, height: 844 });
    await expect(offlineFusion.locator('.readiness-notice')).toHaveCount(0);
    await offlineFusion.evaluate(async () => {
      const { appStore } = await import('/src/lib/stores.ts'); appStore.isOnline = true;
    });
    await expect(offlineFusion.locator('.readiness-notice')).toContainText('readiness-missing-cleanup');
    await assertSafe(offlineFusion);
    await offlineFusion.close();

    const readyLocal = await open({
      cleanup_enabled: false,
      cleanup_intensity: 'none',
      transcription_default_model: 'local/parakeet-v3',
    }, { 'parakeet-v3': { downloaded: true } });
    await expect(readyLocal.getByRole('heading', { name: /Hold Ctrl.*Super.*to dictate/ })).toBeVisible();
    await expect(readyLocal.locator('.readiness-notice, .shortcut-recovery, .error-toast')).toHaveCount(0);
    await screenshot(readyLocal, 'ready-local-speech-only');
    await assertSafe(readyLocal);
    await readyLocal.close();

    const fallback = await open({
      cleanup_enabled: true,
      cleanup_intensity: 'medium',
      transcription_default_model: 'groq/whisper-large-v3-turbo',
      cleanup_default_model: 'openai/gpt-4o-mini',
      transcription_fallback_models: ['local/parakeet-v3'],
      cleanup_fallback_models: ['local/qwen2.5-3b-instruct'],
    }, { 'parakeet-v3': { downloaded: true } }, { 'qwen2.5-3b-instruct': { downloaded: true } }, true);
    await expect(fallback.locator('.readiness-notice')).toHaveCount(0);
    await assertSafe(fallback);
    await fallback.close();

    const recovery = await open({
      __provider_connected: { groq: true },
      transcription_default_model: 'groq/whisper-large-v3-turbo',
    });
    await publish(recovery, failure);
    await expect(recovery.getByRole('heading', { name: 'Dictation shortcut unavailable' })).toBeVisible();
    await expect(recovery.getByText(/Xfce\/X11 shortcut capture is not supported/)).toBeVisible();
    await screenshot(recovery, 'shortcut-recovery-home');
    await recovery.getByRole('button', { name: 'Open shortcut settings' }).click();
    await expect(recovery.locator('.settings-page').getByRole('heading', { name: 'General', exact: true })).toBeVisible();
    await closeSettings(recovery);
    // General reads the status again, and the mock has none to give. The real backend repeats the failure.
    await publish(recovery, failure);
    await expect(recovery.getByRole('heading', { name: 'Dictation shortcut unavailable' })).toBeVisible();
    await assertSafe(recovery);
    await publish(recovery, { ...failure, active: 'Ctrl+Super', codes: ['ControlLeft', 'MetaLeft'], note: null });
    await expect(recovery.locator('.shortcut-recovery')).toHaveCount(0);
    await recovery.close();

    assert.deepEqual(errors, []);
    console.log('PASS - home readiness and shortcut recovery, with no model-download, provider, or recording IPC');
  } finally {
    await browser.close();
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
