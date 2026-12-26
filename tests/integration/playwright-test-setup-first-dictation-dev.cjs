'use strict';

// A new user must never be asked to test dictation that cannot work.
const assert = require('node:assert/strict');
const { chromium, expect } = require('playwright/test');
const { TARGET_URL, seedDevState } = require('./_dev-helpers.cjs');

const TRY_STEP = 8;
const MODEL = 'parakeet-v3';
const downloadingState = {
  current_model_id: null, is_loaded: false, is_loading: false, is_downloading: true, downloading_model_id: MODEL,
};

(async () => {
  const browser = await chromium.launch({ headless: true });
  const pageErrors = [];

  async function open({ settings = {}, ...seed } = {}) {
    const page = await browser.newPage({ viewport: { width: 900, height: 600 }, reducedMotion: 'reduce' });
    page.on('pageerror', error => pageErrors.push(error.message));
    await page.route('**/*', route => new URL(route.request().url()).origin === new URL(TARGET_URL).origin ? route.continue() : route.abort());
    await seedDevState(page, {
      settings: { setup_complete: false, force_setup_on_launch: true, verenu_service_checks_enabled: false, ...settings },
      ...seed,
    });
    await page.goto(TARGET_URL, { waitUntil: 'networkidle' });
    return page;
  }
  const button = (page, name) => page.locator('.setup-overlay').getByRole('button', { name, exact: true });
  const emit = (page, name, payload) => page.evaluate(async ([event, detail]) => {
    const { emit: send } = await import('/src/lib/tauri.ts');
    await send(event, detail);
  }, [name, payload]);
  const commands = page => page.evaluate(async () => {
    const { frontendIpcActivity } = await import('/src/lib/diagnostics.ts');
    return frontendIpcActivity.snapshot().map(item => item.command);
  });
  const savedSettings = page => page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
  async function toKeyStep(page, provider = 'Groq') {
    await button(page, 'Get Started').click();
    await button(page, 'Next').click();
    await page.locator(`.provider-card:has-text("${provider}")`).click();
    await button(page, 'Next').click();
  }
  async function toTryIt(page) {
    for (let i = 0; i < 4; i++) await button(page, 'Next').click();
    await expect(page.getByRole('heading', { name: 'Give it a try' })).toBeVisible();
  }
  const localTry = { transcription_provider: 'local', setup_progress: { step: TRY_STEP, provider: 'local' } };

  const cases = {
    async 'Home stays hidden while setup is still loading'() {
      const page = await open();
      let release;
      const held = new Promise(done => { release = done; });
      await page.route(/views\/Setup\.svelte/, async route => { await held; await route.continue(); });
      await page.reload({ waitUntil: 'domcontentloaded' });
      await expect(page.locator('.deferred-loading')).toBeAttached({ timeout: 15_000 });
      await expect(page.locator('.body')).toBeHidden();
      release();
      await expect(page.locator('.setup-overlay')).toBeVisible();
      return page;
    },
    async 'skipping the key warns first, then the test asks for a key'() {
      const page = await open();
      await toKeyStep(page);
      await button(page, "I'll add it later").click();
      await expect(page.locator('.key-skip-warning')).toContainText('Dictation will not work without a key');
      await expect(page.locator('.apikey-step')).toBeVisible();
      await button(page, 'Skip anyway').click();
      await toTryIt(page);
      await expect(page.locator('.tryit-blocked')).toContainText('Add a key first');
      await expect(page.locator('.tryit-field')).toHaveCount(0);
      // The hotkey must not start a recording that has nowhere to go.
      await page.keyboard.down('ControlLeft'); await page.keyboard.down('MetaLeft');
      await page.keyboard.up('MetaLeft'); await page.keyboard.up('ControlLeft');
      assert(!(await commands(page)).includes('start_setup_try_recording'), 'recorded without a speech engine');
      await button(page, 'Add API key').click();
      await page.locator('.key-input').fill('dev-session-placeholder');
      await button(page, 'Save Key').click();
      await expect(button(page, 'Continue')).toBeVisible();
      return page;
    },
    async 'skipping from the paste view also warns'() {
      const page = await open();
      await toKeyStep(page);
      await page.locator('.fork-card').first().click();
      await expect(button(page, 'Save Key')).toBeDisabled();
      await button(page, 'Skip for now').click();
      await expect(page.locator('.key-skip-warning')).toBeVisible();
      return page;
    },
    async 'the on-device offer downloads a model and ends in a working test'() {
      const page = await open();
      await toKeyStep(page);
      await button(page, "I'll add it later").click();
      await button(page, 'Use on-device model').click();
      await expect(page.getByRole('progressbar', { name: 'Speech model download' })).toBeVisible();
      await button(page, 'Continue').click();
      await toTryIt(page);
      // It unlocks by itself when the download finishes.
      await expect(page.locator('.tryit-field')).toBeVisible({ timeout: 10_000 });
      const saved = await savedSettings(page);
      assert.equal(saved.transcription_default_model, `local/${MODEL}`);
      assert.notEqual(saved.setup_complete, true);
      return page;
    },
    async 'the test step itself can switch to an on-device model'() {
      const page = await open({ settings: { setup_progress: { step: 3, provider: 'groq' } } });
      await button(page, "I'll add it later").click();
      await button(page, 'Skip anyway').click();
      await toTryIt(page);
      assert.match((await savedSettings(page)).transcription_default_model, /^groq\//);
      await button(page, 'Use on-device model').click();
      await expect(page.locator('.tryit-field')).toBeVisible({ timeout: 10_000 });
      assert.equal((await savedSettings(page)).transcription_default_model, `local/${MODEL}`);
      return page;
    },
    async 'the test runs on the provider chosen in setup'() {
      const page = await open({ settings: { __provider_connected: { openai: true } } });
      await toKeyStep(page, 'OpenAI');
      await button(page, 'Continue').click();
      await toTryIt(page);
      await expect(page.locator('.tryit-field')).toBeFocused();
      assert.match((await savedSettings(page)).transcription_default_model, /^openai\//);
      await emit(page, 'verenu:transcribed', 'Setup test succeeded.');
      await expect(page.locator('.tryit-success')).toBeVisible();
      await button(page, 'Next').click();
      await button(page, 'Finish setup').click();
      await expect(page.locator('.setup-overlay')).toHaveCount(0);
      return page;
    },
    async 'an on-device model that cannot understand the language is not offered as ready'() {
      const page = await open({ settings: { ...localTry, transcription_language: 'ja' }, localSttModels: { [MODEL]: { downloaded: true } } });
      const blocked = page.locator('.tryit-blocked');
      await expect(blocked).toContainText('cannot understand Japanese');
      await expect(page.locator('.tryit-field')).toHaveCount(0);
      await blocked.getByRole('button', { name: 'Change language' }).click();
      await page.getByRole('option', { name: /^German/ }).click();
      for (let i = 0; i < 2; i++) await button(page, 'Next').click();
      await expect(page.locator('.tryit-blocked')).toHaveCount(0);
      await expect.poll(async () => (await savedSettings(page)).transcription_language).toBe('de');
      return page;
    },
    async 'a refused key blocks the test and the last screen'() {
      const page = await open({ settings: { __key_validation: { status: 'invalid' } } });
      await toKeyStep(page);
      await page.locator('.fork-card').first().click();
      await page.locator('.key-input').fill('dev-session-placeholder');
      await button(page, 'Save Key').click();
      await button(page, 'Continue').click();
      await toTryIt(page);
      await expect(page.locator('.tryit-blocked')).toContainText('rejected your key');
      await button(page, 'Next').click();
      await expect(page.locator('.done-warning')).toContainText('rejected your key');
      await expect(page.locator('.done-title')).toHaveText('Almost ready');
      return page;
    },
    async 'a late key check does not block a provider chosen since'() {
      const page = await open({ settings: { __provider_connected: { openai: true }, __key_validation: { status: 'invalid', delayMs: 1500 } } });
      await toKeyStep(page);
      await page.locator('.fork-card').first().click();
      await page.locator('.key-input').fill('dev-session-placeholder');
      await button(page, 'Save Key').click();
      await expect(button(page, 'Continue')).toBeVisible();
      await button(page, 'Back').click();
      await page.locator('.provider-card:has-text("OpenAI")').click();
      await button(page, 'Next').click();
      await page.waitForTimeout(2000);
      await button(page, 'Continue').click();
      await toTryIt(page);
      await expect(page.locator('.tryit-field')).toBeVisible();
      return page;
    },
    async 'releasing the keys before the microphone opens still stops it'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, setup_progress: { step: TRY_STEP, provider: 'groq' } } });
      await expect(page.locator('.tryit-field')).toBeFocused();
      await page.evaluate(() => {
        for (const [type, code] of [['keydown', 'ControlLeft'], ['keydown', 'MetaLeft'], ['keyup', 'MetaLeft'], ['keyup', 'ControlLeft']]) {
          document.activeElement.dispatchEvent(new KeyboardEvent(type, { code, bubbles: true, cancelable: true }));
        }
      });
      await expect.poll(async () => (await commands(page)).includes('stop_setup_try_recording')).toBe(true);
      return page;
    },
    async 'a quick tap explains how to hold, and the next hold clears it'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, setup_progress: { step: TRY_STEP, provider: 'groq' } } });
      const hint = page.locator('.tryit-error');
      await expect(page.locator('.tryit-field')).toBeFocused();
      const press = async ms => {
        await page.evaluate(hold => new Promise(done => {
          const key = (type, code) => document.activeElement.dispatchEvent(new KeyboardEvent(type, { code, bubbles: true, cancelable: true }));
          key('keydown', 'ControlLeft'); key('keydown', 'MetaLeft');
          setTimeout(() => { key('keyup', 'MetaLeft'); key('keyup', 'ControlLeft'); done(); }, hold);
        }), ms);
      };
      // A double-tap, and losing focus mid-hold, are not mistakes to explain.
      await press(80);
      await press(80);
      await page.waitForTimeout(700);
      await expect(hint).toHaveCount(0);
      await page.evaluate(() => {
        for (const code of ['ControlLeft', 'MetaLeft']) document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { code, bubbles: true, cancelable: true }));
        window.dispatchEvent(new Event('blur'));
      });
      await page.waitForTimeout(700);
      await expect(hint).toHaveCount(0);
      await press(80);
      await expect(hint).toContainText('Hold a little longer');
      await expect(hint).toContainText('double-tap it for hands-free');
      await expect(hint).not.toContainText('Could not');
      await press(900);
      await expect(hint).toHaveCount(0);
      // The same tap caught by the system-wide shortcut.
      await emit(page, 'verenu:tap-hint', null);
      await expect(hint).toContainText('Hold a little longer');
      return page;
    },
    async 'a model still downloading shows progress, not the microphone test'() {
      const page = await open({ settings: localTry, localSttState: downloadingState });
      await emit(page, 'local-stt-model-download-progress', { model_id: MODEL, downloaded_bytes: 42, total_bytes: 100, progress: 0.42 });
      await expect(page.getByRole('progressbar', { name: 'Speech model download' })).toHaveAttribute('aria-valuenow', '42');
      await expect(page.locator('.tryit-field')).toHaveCount(0);
      return page;
    },
    async 'a failed download says why and can be retried'() {
      const page = await open({ settings: localTry });
      await expect(button(page, 'Download model')).toBeVisible();
      await emit(page, 'local-stt-model-download-failed', { model_id: MODEL, error: 'error sending request: connection refused' });
      await expect(page.locator('.speech-model [role="alert"]')).toContainText('did not download');
      await expect(page.locator('.tryit-error')).toHaveCount(0);
      await button(page, 'Retry download').click();
      await expect(page.locator('.speech-model [role="alert"]')).toHaveCount(0);
      await expect(page.locator('.tryit-field')).toBeVisible({ timeout: 10_000 });
      return page;
    },
  };

  const failures = [];
  // A few at a time: more pages than this starve the dev server on a busy machine.
  const queue = Object.entries(cases);
  await Promise.all(Array.from({ length: 3 }, async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const [name, run] = next;
      try { await (await run()).close(); } catch (error) { failures.push(`${name}: ${error.message}`); }
    }
  }));
  await browser.close();
  failures.push(...pageErrors);
  if (failures.length) { console.error(`FAIL\n${failures.join('\n\n')}`); process.exit(1); }
  console.log(`PASS - ${Object.keys(cases).length} first-dictation setup cases`);
})();
