'use strict';

// A new user must never be asked to test dictation that cannot work.
const assert = require('node:assert/strict');
const { chromium, expect } = require('playwright/test');
const { TARGET_URL, seedDevState } = require('./_dev-helpers.cjs');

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
  const screen = (page, name) => page.locator(`[data-screen="${name}"]`);
  const heading = (page, name) => page.getByTestId('setup').getByRole('heading', { name });
  const saved = page => page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
  const commands = page => page.evaluate(async () => {
    const { frontendIpcActivity } = await import('/src/lib/diagnostics.ts');
    return frontendIpcActivity.snapshot().map(item => item.command);
  });
  /** Clicks once the screen has settled. A click right after a change is ignored on purpose. */
  async function press(page, name) {
    await page.waitForTimeout(500);
    await page.getByTestId('setup').getByRole('button', { name }).click();
  }
  async function toEngine(page) {
    await press(page, 'Get started');
    await expect(screen(page, 'engine')).toBeVisible();
  }
  async function toKey(page) {
    await toEngine(page);
    await press(page, 'Use my own API key');
    await expect(heading(page, 'Paste your key.')).toBeVisible();
  }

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
      await expect(page.getByTestId('setup')).toBeVisible();
      return page;
    },
    async 'nothing downloads until the button is pressed, then practice turns into the real test'() {
      const page = await open();
      await toEngine(page);
      assert(!(await commands(page)).some(command => /^download_/.test(command)), 'downloaded before the choice');
      await press(page, /^Download, /);
      await expect(screen(page, 'try')).toBeVisible();
      // It unlocks by itself when the download finishes.
      await expect(heading(page, /and answer\.$/)).toBeVisible({ timeout: 20_000 });
      const settings = await saved(page);
      assert.match(settings.transcription_default_model, /^local\//);
      assert.notEqual(settings.setup_complete, true);
      return page;
    },
    async 'a saved key leads to the test, and setup can be finished'() {
      const page = await open();
      await toKey(page);
      await page.getByLabel('Groq API key').fill('dev-session-placeholder');
      await press(page, 'Use this key');
      await expect(heading(page, /and answer\.$/)).toBeVisible();
      assert.match((await saved(page)).transcription_default_model, /^groq\//);
      await press(page, 'Finish later');
      await expect(page.getByTestId('setup-ready')).toBeVisible();
      await press(page, 'Open Verenu');
      await expect(page.getByTestId('setup')).toHaveCount(0);
      assert.equal((await saved(page)).setup_complete, true);
      return page;
    },
    async 'a lone quick tap explains how to hold, a double-tap does not'() {
      const page = await open({ settings: { __provider_connected: { groq: true }, setup_progress: { version: 2, step: 4, provider: 'groq' } } });
      await expect(heading(page, /and answer\.$/)).toBeVisible();
      const hint = heading(page, 'Hold it a little longer.');
      const tap = async ms => {
        for (const code of ['ControlLeft', 'MetaLeft']) await page.keyboard.down(code);
        await page.waitForTimeout(ms);
        for (const code of ['MetaLeft', 'ControlLeft']) await page.keyboard.up(code);
      };
      await tap(60);
      await tap(60);
      await page.waitForTimeout(700);
      await expect(hint).toHaveCount(0);
      await tap(60);
      await expect(hint).toBeVisible();
      return page;
    },
    async 'a refused key says so and stays on the key screen'() {
      const page = await open({ settings: { __key_validation: { status: 'invalid' } } });
      await toKey(page);
      await page.getByLabel('Groq API key').fill('dev-session-placeholder');
      await press(page, 'Use this key');
      await expect(screen(page, 'key').getByRole('alert')).toContainText("Groq didn't accept that key");
      await expect(screen(page, 'try')).toHaveCount(0);
      return page;
    },
    async 'leaving without a speech model says what is missing'() {
      const page = await open();
      await toEngine(page);
      await press(page, 'Finish later');
      await expect(heading(page, "Verenu can't write yet.")).toBeVisible();
      await expect(page.getByTestId('setup-missing')).toContainText('Speech model');
      // The hotkey must not start a recording that has nowhere to go.
      await page.keyboard.down('ControlLeft'); await page.keyboard.down('MetaLeft');
      await page.keyboard.up('MetaLeft'); await page.keyboard.up('ControlLeft');
      assert(!(await commands(page)).includes('start_setup_try_recording'), 'recorded without a speech engine');
      await press(page, 'Open Verenu anyway');
      await expect(page.getByTestId('setup')).toHaveCount(0);
      await expect(page.getByRole('heading', { name: 'Finish dictation setup' })).toBeVisible();
      return page;
    },
    async 'the keyboard alone gets from the first screen to the key'() {
      const page = await open();
      await page.waitForTimeout(500);
      await page.keyboard.press('Enter');
      await expect(screen(page, 'engine').getByRole('heading')).toBeFocused();
      await page.getByRole('button', { name: 'Use my own API key' }).focus();
      await page.waitForTimeout(400);
      await page.keyboard.press('Enter');
      await expect(page.getByLabel('Groq API key')).toBeFocused();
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
