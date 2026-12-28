// Smoke test: appearance mode persistence and live theme application.
const { chromium } = require('playwright');
const { tauriMock, APP_VERSION } = require('./_tauri-mock.cjs');

const TARGET_URL = 'http://localhost:1420';
const TIMEOUT = 8_000;

(async () => {
  console.log('Starting appearance tests...');
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  const errors = [];

  await page.addInitScript(() => {
    const key = '__open_flow_tauri_mock_settings';
    const current = JSON.parse(localStorage.getItem(key) || '{}');
    localStorage.setItem(key, JSON.stringify({ ...current, legacy_features_enabled: false }));
  });
  await page.addInitScript(tauriMock, { appVersion: APP_VERSION });

  page.on('pageerror', err => errors.push(`Page exception: ${err.message}`));
  page.on('console', msg => {
    if (msg.type() === 'error') errors.push(`Console error: ${msg.text()}`);
  });

  try {
    await page.goto(TARGET_URL, { waitUntil: 'networkidle', timeout: TIMEOUT });

    const initialTheme = await page.locator('html').getAttribute('data-theme');
    if (!['light', 'dark'].includes(initialTheme)) {
      errors.push(`Initial data-theme was not resolved: "${initialTheme}"`);
    }

    await page.evaluate(async () => {
      await window.__TAURI_INTERNALS__.invoke('save_setting', { key: 'appearance_mode', value: 'dark' });
    });
    await page.reload({ waitUntil: 'networkidle', timeout: TIMEOUT });
    await page.locator('html[data-theme="dark"]').waitFor({ state: 'attached', timeout: TIMEOUT });

    const settingsBtn = page.locator('.nav-item:has-text("Settings")');
    await settingsBtn.click();
    await page.locator('.settings-page').waitFor({ state: 'visible', timeout: 3_000 });
    await page.locator('.settings-nav-item:has-text("Appearance")').click();
    await page.locator('h2.settings-h:has-text("Appearance")').waitFor({ state: 'visible', timeout: 3_000 });

    const lightOption = page.locator('.appearance-option:has-text("Light")');
    await lightOption.waitFor({ state: 'visible', timeout: 3_000 });
    await lightOption.click();
    await page.locator('html[data-theme="light"]').waitFor({ state: 'attached', timeout: TIMEOUT });

    const darkOption = page.locator('.appearance-option:has-text("Dark")');
    await darkOption.click();
    await page.locator('html[data-theme="dark"]').waitFor({ state: 'attached', timeout: TIMEOUT });

    // Leave via the rail control — see the note in playwright-test-state.cjs.
    await page.locator('.settings-back').click({ timeout: TIMEOUT });
    await page.locator('.settings-page').waitFor({ state: 'hidden', timeout: 3_000 });

    for (const label of ['Home', 'Insights']) {
      const btn = page.locator(`.nav-item:has-text("${label}")`);
      await btn.waitFor({ state: 'visible', timeout: TIMEOUT });
      await btn.click();
      await page.locator('html[data-theme="dark"]').waitFor({ state: 'attached', timeout: TIMEOUT });
    }

    // Contexts are sidebar rows now, not a nav item — same check, new control.
    const contextRow = page.locator('.ctx-row').first();
    await contextRow.waitFor({ state: 'visible', timeout: TIMEOUT });
    await contextRow.click();
    await page.locator('html[data-theme="dark"]').waitFor({ state: 'attached', timeout: TIMEOUT });

    await page.reload({ waitUntil: 'networkidle', timeout: TIMEOUT });
    await page.locator('html[data-theme="dark"]').waitFor({ state: 'attached', timeout: TIMEOUT });

    if (errors.length > 0) {
      console.error('\nFAIL - errors:');
      errors.forEach(e => console.error('  ' + e));
      process.exit(1);
    }

    console.log('\nPASS - appearance tests passed.');
  } catch (err) {
    console.error('FAIL - test threw:', err.message);
    process.exit(1);
  } finally {
    await browser.close();
  }
})();
