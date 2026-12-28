'use strict';

const { chromium } = require('playwright');
const { TARGET_URL, TIMEOUT, seedDevState, openSettings } = require('./_dev-helpers.cjs');

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  const errors = [];

  await seedDevState(page, {
    settings: {
      setup_complete: true,
      force_setup_on_launch: false,
      advanced_model_ui: true,
      __provider_connected: { groq: true },
      cleanup_provider: 'groq',
      cleanup_default_model: 'groq/qwen/qwen3.6-27b',
      cleanup_model: 'groq/qwen/qwen3.6-27b',
      cleanup_models_by_provider: {
        groq: ['qwen/qwen3.6-27b', 'openai/gpt-oss-20b'],
        openai: ['gpt-4o-mini', 'gpt-4o'],
        google: ['gemini-2.5-flash'],
        local: [],
      },
    },
    localSttModels: {
      'parakeet-v3': { downloaded: true },
    },
    localLlmModels: {
      'qwen2.5-3b-instruct': { downloaded: true },
    },
  });

  page.on('pageerror', (err) => errors.push(`Page exception: ${err.message}`));
  page.on('console', (msg) => {
    if (msg.type() === 'error') errors.push(`Console error: ${msg.text()}`);
  });

  try {
    await page.goto(TARGET_URL, { waitUntil: 'networkidle', timeout: TIMEOUT });
    await openSettings(page);
    await page.locator('.settings-nav-item:has-text("Models")').click();
    await page.locator('h2.settings-h:has-text("Models")').waitFor({ state: 'visible', timeout: TIMEOUT });

    // The page being left stays in the document until its fade ends.
    await page.waitForFunction(() => document.querySelectorAll('.settings-page .panel h2.settings-h').length === 1, null, { timeout: TIMEOUT });

    const steps = await page.locator('.task-tile .name').allTextContents();
    if (steps.join('|') !== 'Speech|Cleanup') errors.push(`Expected the speech and cleanup models in that order, found ${steps.join(' | ')}`);

    const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
    const waitForStored = (key, wanted) => page.waitForFunction(([name, value]) => {
      const saved = JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}')[name];
      return Array.isArray(saved) ? saved.includes(value) : saved === value;
    }, [key, wanted], { timeout: TIMEOUT });

    // Its files are here, but the engine that runs it is not, so that comes first.
    const offline = page.getByRole('button', { name: /^Offline cleanup model/ });
    await offline.click();
    await page.getByRole('option', { name: /^Qwen 2\.5 3B Instruct/ }).click();
    const stop = page.getByRole('button', { name: 'Stop the download', exact: true });
    await stop.waitFor({ state: 'visible', timeout: TIMEOUT });
    if ((await stored()).cleanup_fallback_models?.includes('local/qwen2.5-3b-instruct')) errors.push('Local cleanup was used before its engine was installed');
    await waitForStored('cleanup_fallback_models', 'local/qwen2.5-3b-instruct');
    if (await page.getByRole('switch', { name: 'Use this computer as a backup', exact: true }).getAttribute('aria-checked') !== 'true') errors.push('This computer does not show as a backup');

    const cleanupTile = page.locator('.task-tile.tile-cleanup');
    await cleanupTile.locator('.tile-btn-primary').click();
    const picker = page.locator('.picker-card');
    await picker.getByRole('group', { name: 'This computer' }).getByRole('menuitemradio', { name: 'Qwen 2.5 3B Instruct', exact: true }).click();
    await waitForStored('cleanup_default_model', 'local/qwen2.5-3b-instruct');
    const chip = (await cleanupTile.locator('.model-chip').textContent()) || '';
    if (!chip.includes('Qwen 2.5 3B Instruct')) errors.push(`The cleanup model did not change to the one that was picked: ${chip}`);
    await page.locator('[data-row="local"] .role', { hasText: 'Cleanup' }).waitFor({ state: 'visible', timeout: TIMEOUT });

    await offline.click();
    await page.getByRole('option', { name: /^Gemma 4 E2B/ }).click();
    await stop.click();
    await stop.waitFor({ state: 'hidden', timeout: TIMEOUT });
    if ((await stored()).cleanup_default_model !== 'local/qwen2.5-3b-instruct') errors.push('Stopping a download changed the model in use');

    await page.getByRole('button', { name: 'Edit cleanup prompt', exact: true }).click();
    const promptCard = page.locator('.prompt-modal-card');
    await promptCard.waitFor({ state: 'visible', timeout: TIMEOUT });
    await promptCard.locator('.prompt-btn:has-text("Save")').click();
    await promptCard.waitFor({ state: 'hidden', timeout: TIMEOUT });

    if (errors.length) {
      console.error('FAIL');
      for (const error of errors) console.error(`  ${error}`);
      process.exitCode = 1;
    } else {
      console.log('PASS - local cleanup models UI behaved correctly in browser dev mode.');
    }
  } catch (err) {
    console.error(`FAIL - local cleanup models test threw: ${err.message}`);
    process.exitCode = 1;
  } finally {
    await browser.close();
  }
})();
