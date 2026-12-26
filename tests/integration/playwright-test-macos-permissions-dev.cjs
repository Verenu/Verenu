'use strict';

const { chromium } = require('playwright');
const { TARGET_URL, TIMEOUT, seedDevState } = require('./_dev-helpers.cjs');

const MAC_USER_AGENT =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36';

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ userAgent: MAC_USER_AGENT });
  const errors = [];

  page.on('pageerror', (err) => errors.push(`Page exception: ${err.message}`));
  page.on('console', (msg) => {
    if (msg.type() === 'error') errors.push(`Console error: ${msg.text()}`);
  });

  try {
    await seedDevState(page, {
      settings: {
        force_setup_on_launch: true,
        setup_complete: false,
        appearance_mode: 'system',
        transcription_language: 'en',
        accessibility_permission_status: 'denied',
        input_monitoring_permission_status: 'authorized',
        microphone_permission_status: 'denied',
      },
    });

    await page.goto(TARGET_URL, { waitUntil: 'networkidle', timeout: TIMEOUT });
    const setup = page.getByTestId('setup');
    const press = async (name) => { await page.waitForTimeout(500); await setup.getByRole('button', { name }).click(); };
    const screen = (name) => page.locator(`[data-screen="${name}"]`);
    const grant = (key) => page.evaluate((setting) => {
      const saved = JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}');
      localStorage.setItem('verenu:dev-settings', JSON.stringify({ ...saved, [setting]: 'authorized', global_input_seen: true }));
      window.dispatchEvent(new Event('focus'));
    }, key);

    // The microphone is asked for right before the first test, and the screen moves on by itself.
    await press('Get started');
    await press('Use my own API key');
    await setup.getByLabel('Groq API key').fill('dev-session-placeholder');
    await press('Use this key');
    await setup.getByRole('heading', { name: 'Let Verenu hear you.' }).waitFor({ state: 'visible', timeout: TIMEOUT });
    if (await screen('try').count()) errors.push('Setup offered the test before the microphone was allowed.');
    await grant('microphone_permission_status');
    await screen('try').waitFor({ state: 'visible', timeout: TIMEOUT });

    // Leaving early names what still keeps dictation from working.
    await press('Finish later');
    await page.getByTestId('setup-missing').getByText('Accessibility').first().waitFor({ state: 'visible', timeout: TIMEOUT });
    await page.waitForTimeout(500); // setup ignores a click right after a screen change
    await page.getByTestId('setup-missing').getByRole('button', { name: 'Allow' }).first().click();
    await setup.getByRole('heading', { name: 'Now let it type for you.' }).waitFor({ state: 'visible', timeout: TIMEOUT });
    await grant('accessibility_permission_status');
    await page.getByTestId('setup-ready').waitFor({ state: 'visible', timeout: TIMEOUT });

    const settingsPage = await browser.newPage({ userAgent: MAC_USER_AGENT });
    await settingsPage.addInitScript(() => {
      const add = window.addEventListener;
      window.__settingsSectionListenerReady = false;
      window.addEventListener = function(type, ...args) {
        if (type === 'tauri:open-flow:open-settings-section') {
          window.__settingsSectionListenerReady = true;
        }
        return add.call(this, type, ...args);
      };
    });
    await seedDevState(settingsPage, {
      settings: {
        setup_complete: true,
        force_setup_on_launch: false,
        appearance_mode: 'system',
        accessibility_permission_status: 'authorized',
        input_monitoring_permission_status: 'authorized',
        microphone_permission_status: 'authorized',
      },
    });
    await settingsPage.goto(TARGET_URL, { waitUntil: 'networkidle', timeout: TIMEOUT });
    await settingsPage.waitForFunction(() => window.__settingsSectionListenerReady, null, { timeout: TIMEOUT });
    await settingsPage.evaluate(() => {
      window.dispatchEvent(new CustomEvent('tauri:open-flow:open-settings-section', { detail: 'permissions' }));
    });
    await settingsPage.locator('.settings-page').waitFor({ state: 'visible', timeout: TIMEOUT });
    await settingsPage.getByRole('heading', { name: 'Permissions' }).waitFor({ state: 'visible', timeout: TIMEOUT });
    await settingsPage.locator('.perm-row').filter({ hasText: 'Keychain Access' }).getByText('On', { exact: true }).waitFor({ state: 'visible', timeout: TIMEOUT });
    const refresh = settingsPage.getByRole('button', { name: 'Refresh', exact: true });
    await refresh.click();
    if ((await refresh.textContent())?.replace(/\s/g, '') !== '↻Refresh') {
      errors.push('Refresh changed its visible label while refreshing.');
    }
    if (await settingsPage.getByText('Checking…', { exact: true }).count()) {
      errors.push('Permissions surface exposed a transient Checking state.');
    }
    await settingsPage.locator('.perm-row').filter({ hasText: 'Keychain Access' }).getByText('On', { exact: true }).waitFor({ state: 'visible', timeout: TIMEOUT });
    await settingsPage.close();

    if (errors.length > 0) {
      console.error('FAIL');
      for (const error of errors) console.error(`  ${error}`);
      process.exit(1);
    }

    console.log('PASS - macOS setup asks for each permission when it is needed, and the settings-section event works in dev mode.');
  } catch (err) {
    console.error(`FAIL - macOS permissions smoke threw: ${err.message}`);
    process.exit(1);
  } finally {
    await browser.close();
  }
})();
