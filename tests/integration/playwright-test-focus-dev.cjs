'use strict';

const { chromium } = require('playwright');
const { TARGET_URL, TIMEOUT, seedDevState, openSettings } = require('./_dev-helpers.cjs');
const { finish, message } = require('./_regression-result.cjs');

const expected = 'The model picker opens from the keyboard, retains focus, and closes with Escape while restoring focus to its trigger.';

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const failures = [];

  try {
    await seedDevState(page, { settings: { setup_complete: true, advanced_model_ui: true } });
    await page.goto(TARGET_URL, { waitUntil: 'domcontentloaded', timeout: TIMEOUT });
    await openSettings(page);
    await page.locator('.settings-nav-item', { hasText: 'Models' }).click({ timeout: TIMEOUT });
    const trigger = page.locator('.task-tile .tile-btn-primary').first();
    await trigger.waitFor({ state: 'visible', timeout: TIMEOUT });
    await trigger.focus();
    await page.keyboard.press('Enter');
    await page.locator('.picker-card').waitFor({ timeout: TIMEOUT });
    if (!await page.evaluate(() => document.querySelector('.picker-card').contains(document.activeElement))) failures.push('focus did not enter the model picker');
    await page.keyboard.press('Tab');
    if (await page.evaluate(() => [null, document.body, document.documentElement].includes(document.activeElement))) failures.push('Tab navigation left focus on the document body');
    await page.keyboard.press('Escape');
    await page.locator('.picker-card').waitFor({ state: 'detached', timeout: TIMEOUT });
    await page.waitForFunction(() => document.activeElement?.matches('.tile-btn-primary'), null, { timeout: TIMEOUT }).catch(() => {});
    if (!await trigger.evaluate((element) => document.activeElement === element)) failures.push('focus did not return to the model picker trigger after Escape');

    finish({
      status: failures.length ? 'failed' : 'passed',
      expected,
      observed: failures.length ? failures.join('; ') : 'The model picker opened, retained keyboard focus, and closed via Escape',
      regressionArea: 'settings keyboard interaction and focus management',
      failureKind: failures.length ? 'product' : null,
    });
  } catch (error) {
    finish({ status: 'failed', expected, observed: message(error), regressionArea: 'focus-flow test execution', failureKind: 'infrastructure' });
  } finally {
    await browser.close();
  }
})();
