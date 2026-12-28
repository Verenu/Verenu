'use strict';

const { chromium } = require('playwright');
const { TARGET_URL, TIMEOUT, seedDevState } = require('./_dev-helpers.cjs');

(async () => {
  const browser = await chromium.launch({ headless: true });
  const errors = [];

  async function newPage(settings) {
    const page = await browser.newPage();
    await seedDevState(page, { settings });
    page.on('pageerror', (err) => errors.push(`Page exception: ${err.message}`));
    page.on('console', (msg) => {
      if (msg.type() === 'error') errors.push(`Console error: ${msg.text()}`);
    });
    await page.goto(TARGET_URL, { waitUntil: 'networkidle', timeout: TIMEOUT });
    await page.locator('h1.page-h:has-text("Welcome back")').waitFor({ state: 'visible', timeout: TIMEOUT });
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('.settings-nav-item:has-text("Style")').click();
    await page.locator('.settings-page h2.settings-h:has-text("Style")').waitFor({ state: 'visible', timeout: TIMEOUT });
    return page;
  }

  try {
    {
      const page = await newPage({
        setup_complete: true,
        cleanup_enabled: true,
        cleanup_intensity: 'medium',
        default_tone: 'casual',
        legacy_features_enabled: false,
      });

      if (await page.locator('.settings-body [role="tablist"]').count()) {
        errors.push('Merged Style page still rendered a tablist');
      }
      await page.locator(':is(h2, h3):text-is("Cleanup")').waitFor({ state: 'visible', timeout: TIMEOUT });
      await page.locator(':is(h2, h3):text-is("Tone")').waitFor({ state: 'visible', timeout: TIMEOUT });

      await page.locator('.style-card:has-text("Strong")').click();
      await page.locator('.style-card:has-text("Formal")').click();

      const persisted = await page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
      if (persisted.cleanup_intensity !== 'high') errors.push('Merged Style page did not persist cleanup intensity');
      if (persisted.default_tone !== 'formal') errors.push('Merged Style page did not persist tone');

      await page.close();
    }

    {
      const page = await newPage({
        setup_complete: true,
        cleanup_enabled: true,
        cleanup_intensity: 'medium',
        default_tone: 'casual',
        legacy_features_enabled: true,
      });

      // Legacy pages keep the same Style page, without the parts that point to context groups.
      if (await page.locator('.settings-body [role="tablist"]').count()) errors.push('Legacy Style page rendered a tablist');
      if (await page.locator('.changed-by').count()) errors.push('Legacy Style page listed context groups');
      await page.locator('.style-card:has-text("Strong")').click();
      await page.locator('.style-card:has-text("Formal")').click();

      const persisted = await page.evaluate(() => JSON.parse(localStorage.getItem('verenu:dev-settings') || '{}'));
      if (persisted.cleanup_intensity !== 'high') errors.push('Legacy Style page did not persist cleanup intensity');
      if (persisted.default_tone !== 'formal') errors.push('Legacy Style page did not persist tone');

      await page.close();
    }

    {
      const page = await newPage({ setup_complete: true, cleanup_enabled: true });
      const navSvgPaths = await page.locator('.settings-nav-item:has-text("Style") svg path').evaluateAll((els) => els.map((el) => el.getAttribute('d')));
      if (!navSvgPaths.some((d) => d?.includes('16.5 3.5'))) {
        errors.push(`Style settings icon does not look like the pencil glyph (paths=${JSON.stringify(navSvgPaths)})`);
      }
      await page.close();
    }

    if (errors.length > 0) {
      console.error('FAIL');
      for (const error of errors) console.error(`  ${error}`);
      process.exit(1);
    }

    console.log('PASS - Style shows cleanup and tone on one page, with and without Legacy pages.');
  } catch (err) {
    console.error(`FAIL - style merge test threw: ${err.message}`);
    process.exit(1);
  } finally {
    await browser.close();
  }
})();
