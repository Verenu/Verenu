'use strict';

// The terms come first, and what someone chose in setup is still there after a reload.
const assert = require('node:assert/strict');
const { chromium, expect } = require('playwright/test');
const { TARGET_URL, seedDevState } = require('./_dev-helpers.cjs');

(async () => {
  const browser = await chromium.launch({ headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1100, height: 760 }, reducedMotion: 'reduce' });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/*', route => new URL(route.request().url()).origin === new URL(TARGET_URL).origin ? route.continue() : route.abort());
    // Seed once. A reload has to find what setup itself saved. Requests cut off by a reload never finish, so load fully first.
    await page.goto(TARGET_URL, { waitUntil: 'networkidle' });
    await seedDevState({ addInitScript: (script, value) => page.evaluate(script, value) }, {
      settings: { setup_complete: false, force_setup_on_launch: true, verenu_service_checks_enabled: false },
      consent: 'unanswered',
    });
    await page.reload({ waitUntil: 'networkidle' });
    const setup = page.getByTestId('setup');
    const press = async (name) => { await page.waitForTimeout(500); await setup.getByRole('button', { name }).click(); };

    await press('Get started');
    await expect(page.getByTestId('legal-consent-screen')).toBeVisible();
    const analytics = setup.getByRole('switch', { name: 'Share product analytics if I accept' });
    await expect(analytics).toHaveAttribute('aria-checked', 'true');
    await page.waitForTimeout(500); // setup ignores a click right after a screen change
    await analytics.click();
    await expect(analytics).toHaveAttribute('aria-checked', 'false');
    await expect(setup.getByRole('link', { name: 'Terms of Service' })).toBeVisible();
    await press('Accept');
    await expect(setup.getByRole('heading', { name: 'Verenu needs a speech model.' })).toBeVisible();

    await press('Use my own API key');
    await setup.getByLabel('Groq API key').fill('dev-session-placeholder');
    await press('Use this key');
    await expect(setup.getByRole('heading', { name: /and answer\.$/ })).toBeVisible();

    await page.reload({ waitUntil: 'networkidle' });
    await expect(setup).toBeVisible();
    await expect(page.getByTestId('legal-consent-screen')).toHaveCount(0);
    const settings = await page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
    assert.match(settings.transcription_default_model, /^groq\//, 'the chosen service was not saved');
    assert.notEqual(settings.analytics_enabled, true, 'analytics turned on after being switched off');
    assert.deepEqual(errors, []);
    console.log('PASS - the terms come first, and setup choices survive a reload.');
  } finally {
    await browser.close();
  }
})().catch(error => { console.error(`FAIL - ${error.message}`); process.exitCode = 1; });
