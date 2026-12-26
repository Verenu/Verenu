'use strict';

// Every setup screen keeps its buttons and links inside the window.
const { chromium, expect } = require('playwright/test');
const { TARGET_URL, seedDevState } = require('./_dev-helpers.cjs');

const WINDOWS = [
  { name: 'smallest desktop', width: 760, height: 560 },
  { name: 'short', width: 1024, height: 640 },
  { name: 'default', width: 1100, height: 760 },
  { name: 'wide', width: 1920, height: 1080 },
  { name: 'phone', width: 390, height: 844, android: true },
];

(async () => {
  const browser = await chromium.launch({ headless: true });
  const failures = [];
  await Promise.all(WINDOWS.map(async ({ name, width, height, android }) => {
    const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
    try {
      if (android) await page.addInitScript(() => { window.__VERENU_ANDROID__ = true; });
      page.on('pageerror', error => failures.push(`${name}: ${error.message}`));
      await page.route('**/*', route => new URL(route.request().url()).origin === new URL(TARGET_URL).origin ? route.continue() : route.abort());
      await seedDevState(page, { settings: { setup_complete: false, force_setup_on_launch: true, verenu_service_checks_enabled: false }, consent: 'unanswered' });
      await page.goto(TARGET_URL, { waitUntil: 'networkidle' });
      const setup = page.getByTestId('setup');
      const check = async (screen) => {
        await expect(page.locator(`[data-screen="${screen}"]`)).toBeVisible();
        await page.waitForTimeout(600);
        const outside = await page.evaluate((id) => {
          const parts = document.querySelectorAll(`[data-screen="${id}"] :is(h1, button, a, input), [data-testid="setup"] header button`);
          const list = [...parts].filter((part) => part.checkVisibility()).flatMap((part) => {
            const box = part.getBoundingClientRect();
            const inside = box.left >= -1 && box.right <= innerWidth + 1 && box.top >= -1 && box.bottom <= innerHeight + 1;
            return inside ? [] : [`${(part.textContent || part.getAttribute('aria-label') || part.tagName).trim().slice(0, 40)} (${[box.left, box.top, box.right, box.bottom].map(Math.round)})`];
          });
          if (document.documentElement.scrollWidth > innerWidth) list.push('the page scrolls sideways');
          return list;
        }, screen);
        if (outside.length) failures.push(`${name}, ${screen}: outside the window: ${outside.join('; ')}`);
      };
      await check('welcome');
      await setup.getByRole('button', { name: 'Get started' }).click();
      await check('terms');
      await setup.getByRole('button', { name: 'Skip' }).click();
      await check('engine');
      await setup.getByRole('button', { name: 'Use my own API key' }).click();
      await expect(page.locator('[data-screen="key"]')).toBeVisible();
      await page.waitForTimeout(500);
      await setup.getByRole('button', { name: 'Finish later' }).click();
      await check('done');

      // The first choices may scroll, but the way on stays in view and no control covers its label.
      await seedDevState(page, {
        settings: { setup_complete: false, force_setup_on_launch: true, verenu_service_checks_enabled: false, __provider_connected: { groq: true }, transcription_provider: 'groq', transcription_default_model: 'groq/whisper-large-v3-turbo', cleanup_default_model: 'groq/qwen/qwen3.8-27b', setup_progress: { version: 2, step: 5, provider: 'groq' } },
        consent: 'skipped',
      });
      await page.reload({ waitUntil: 'networkidle' });
      const choices = page.getByTestId('setup-choices');
      await expect(choices).toBeVisible();
      await expect(choices.getByRole('radiogroup', { name: 'Tone' })).toBeVisible();
      await expect(choices.locator('[data-primary]')).toBeInViewport({ ratio: 1 });
      const covered = await page.evaluate(() => [...document.querySelectorAll('[data-testid="setup-choices"] .ui-row')].flatMap((row) => {
        const control = row.querySelector('.ui-row-control').getBoundingClientRect();
        const text = document.createRange();
        const words = [...row.querySelectorAll('.ui-row-label, .ui-row-desc')].map((part) => { text.selectNodeContents(part); return text.getBoundingClientRect(); });
        const hit = words.some((box) => box.right > control.left + 1 && box.left < control.right && box.bottom > control.top + 1 && box.top < control.bottom - 1);
        return hit || control.right > innerWidth + 1 ? [row.textContent.trim().slice(0, 30)] : [];
      }));
      if (covered.length) failures.push(`${name}, choices: ${covered.join('; ')}`);
    } catch (error) {
      failures.push(`${name}: ${error.message}`);
    }
    await page.close();
  }));
  await browser.close();
  if (failures.length) { console.error(`FAIL\n${failures.join('\n')}`); process.exit(1); }
  console.log(`PASS - setup fits ${WINDOWS.length} window sizes.`);
})();
