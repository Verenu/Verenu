'use strict';

const assert = require('node:assert/strict');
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

(async () => {
  const browser = await chromium.launch({ headless: true });
  const errors = [];
  async function open(settings) {
    const page = await browser.newPage({ viewport: { width: 900, height: 600 }, reducedMotion: 'reduce' });
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/*', route => new URL(route.request().url()).origin === new URL(TARGET_URL).origin ? route.continue() : route.abort());
    await seedDevState(page, { settings: { ...base, ...settings } });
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
    await missing.getByRole('button', { name: 'Add API key', exact: true }).click();
    await expect(missing.locator('.settings-page').getByRole('heading', { name: 'Models & providers', exact: true })).toBeVisible();
    await expect(missing.getByRole('button', { name: 'Back to setup', exact: true })).toHaveCount(0);
    await closeSettings(missing);
    await missing.close();

    const recovery = await open({
      __provider_connected: { groq: true },
      transcription_default_model: 'groq/whisper-large-v3-turbo',
    });
    await publish(recovery, failure);
    await expect(recovery.getByRole('heading', { name: 'Dictation shortcut unavailable' })).toBeVisible();
    await expect(recovery.getByText(/Xfce\/X11 shortcut capture is not supported/)).toBeVisible();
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
