'use strict';

const { chromium } = require('playwright');
const { TARGET_URL, TIMEOUT, openSettings, closeSettings } = require('./_dev-helpers.cjs');
const { tauriMock, APP_VERSION } = require('../smoke/_tauri-mock.cjs');
const { finish, message } = require('./_regression-result.cjs');

const expected = 'Legacy mode and Contexts remain mutually exclusive before and after reload, with the setting reversible.';

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const failures = [];

  await page.addInitScript(tauriMock, { appVersion: APP_VERSION });
  try {
    const contexts = page.locator('.ctx-head-label:has-text("Context groups")');
    const expectNavigation = async (legacy, when) => {
      await contexts.waitFor({ state: legacy ? 'hidden' : 'visible', timeout: TIMEOUT }).catch(() => failures.push(`Contexts were ${legacy ? 'visible' : 'missing'} ${when}`));
      for (const label of ['Dictionary', 'Snippets']) {
        await page.locator(`.nav-item:has-text("${label}")`).waitFor({ state: legacy ? 'visible' : 'hidden', timeout: TIMEOUT }).catch(() => failures.push(`${label} was ${legacy ? 'missing' : 'visible'} ${when}`));
      }
    };
    const toggleLegacy = async () => {
      await openSettings(page);
      await page.locator('.settings-nav-item', { hasText: 'General' }).click({ timeout: TIMEOUT });
      await page.getByRole('switch', { name: 'Legacy pages' }).click();
    };

    await page.goto(TARGET_URL, { waitUntil: 'domcontentloaded', timeout: TIMEOUT });
    await page.locator('.nav-item').first().waitFor({ state: 'visible', timeout: TIMEOUT });
    await expectNavigation(false, 'in default mode');

    await toggleLegacy();
    await page.getByRole('dialog', { name: 'Turn on Legacy pages?' }).getByRole('button', { name: 'Turn on' }).click();
    await closeSettings(page);
    await expectNavigation(true, 'in Legacy mode');

    await page.reload({ waitUntil: 'domcontentloaded', timeout: TIMEOUT });
    await page.locator('.nav-item').first().waitFor({ state: 'visible', timeout: TIMEOUT });
    await expectNavigation(true, 'after reloading Legacy mode');

    await toggleLegacy();
    await closeSettings(page);
    await expectNavigation(false, 'after disabling Legacy mode');

    finish({
      status: failures.length ? 'failed' : 'passed',
      expected,
      observed: failures.length ? failures.join('; ') : 'Both navigation modes stayed exclusive and persisted through reload',
      regressionArea: 'cross-feature settings and navigation state',
      measurements: { reloads: 1, modeTransitions: 2 },
      failureKind: failures.length ? 'product' : null,
    });
  } catch (error) {
    finish({ status: 'failed', expected, observed: message(error), regressionArea: 'cross-feature test execution', failureKind: 'infrastructure' });
  } finally {
    await browser.close();
  }
})();
