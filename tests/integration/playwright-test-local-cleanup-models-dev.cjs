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

    const expectedOrder = ['Your dictation', 'This computer and online services'];
    const subheads = await page.locator('.settings-page .panel h3.settings-subhead:visible').evaluateAll((els) => els
      .map((el) => el.textContent?.trim())
      .filter(Boolean));
    if (subheads.join('|') !== expectedOrder.join('|')) {
      errors.push(`Models subsection order mismatch: ${subheads.join(' | ')}`);
    }

    const tiles = page.locator('.task-tile');
    if (await tiles.count() !== 2) errors.push(`Expected transcription and cleanup model tiles, found ${await tiles.count()}`);
    const cleanupTile = tiles.filter({ hasText: 'tidies the text' }).first();

    await cleanupTile.locator('.tile-btn-primary').click();
    const picker = page.locator('.picker-card');
    await picker.waitFor({ state: 'visible', timeout: TIMEOUT });
    await picker.locator('.rail-item:has-text("This computer")').click();
    const installedLocalRow = picker.locator('.model-row').filter({ hasText: 'Qwen 2.5 3B Instruct' });
    await installedLocalRow.waitFor({ state: 'visible', timeout: TIMEOUT });
    if (!(await installedLocalRow.locator('[data-testid="delete-model"]').isVisible().catch(() => false))) {
      errors.push('Picker did not mark the installed local cleanup model as installed');
    }

    await picker.getByRole('button', { name: 'Install engine', exact: true }).waitFor({ state: 'visible', timeout: TIMEOUT });
    await installedLocalRow.locator('.row-main').click();
    // Choosing it also gets the engine. The step waits for that before it uses the model.
    await picker.waitFor({ state: 'hidden', timeout: TIMEOUT });
    await cleanupTile.filter({ hasText: 'Downloading' }).waitFor({ state: 'visible', timeout: TIMEOUT });
    const pending = await page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
    if (pending.cleanup_default_model?.startsWith('local/')) errors.push('Local cleanup activated before its engine was installed');
    await page.waitForFunction(
      () => {
        try {
          return JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}').cleanup_default_model === 'local/qwen2.5-3b-instruct';
        } catch {
          return false;
        }
      },
      null,
      { timeout: TIMEOUT },
    );
    const stored = await page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
    if (stored.cleanup_default_model !== 'local/qwen2.5-3b-instruct') {
      errors.push(`cleanup_default_model did not persist local selection: ${stored.cleanup_default_model}`);
    }
    const providerChip = (await cleanupTile.locator('.provider-chip').textContent()) || '';
    if (!providerChip.toLowerCase().includes('this computer')) {
      errors.push('Cleanup summary chip did not update to This computer after selecting a local cleanup model');
    }

    await cleanupTile.locator('.tile-btn-primary').click();
    await picker.waitFor({ state: 'visible', timeout: TIMEOUT });
    await picker.locator('.rail-item:has-text("This computer")').click();
    const gemmaRow = picker.locator('.model-row').filter({ hasText: 'Gemma 4 E2B' });
    // Downloading a model here also chooses it, so the list closes and the step says what it waits for.
    await gemmaRow.locator('[data-testid="download-model"]').click();
    await picker.waitFor({ state: 'hidden', timeout: TIMEOUT });
    await cleanupTile.filter({ hasText: 'until Gemma 4 E2B' }).waitFor({ state: 'visible', timeout: TIMEOUT });
    await cleanupTile.locator('.tile-btn-primary').click();
    await picker.waitFor({ state: 'visible', timeout: TIMEOUT });
    await picker.locator('.rail-item:has-text("This computer")').click();
    await gemmaRow.locator('[data-testid="cancel-model-download"]').waitFor({ state: 'visible', timeout: TIMEOUT });
    await gemmaRow.locator('[data-testid="cancel-model-download"]').click();
    await gemmaRow.locator('[data-testid="download-model"]').waitFor({ state: 'visible', timeout: TIMEOUT });

    await picker.locator('.picker-close').click();
    await picker.waitFor({ state: 'hidden', timeout: TIMEOUT });
    await cleanupTile.getByRole('button', { name: 'Edit prompt' }).click();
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
