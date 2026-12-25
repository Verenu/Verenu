import path from 'node:path';
import { test, expect } from './fixtures.mjs';

const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
const FORM = /^https:\/\/posthogsurveys\.com\/external_surveys\//;

test.beforeEach(async ({ context }) => {
  // Keep test runs out of the real survey's view counts.
  await context.route(FORM, route => route.fulfill({ contentType: 'text/html', body: '<title>Feedback form</title>' }));
});

async function expectForm(page, button) {
  const popupPromise = page.waitForEvent('popup');
  await button.click();
  const popup = await popupPromise;
  await expect(popup).toHaveURL(FORM);
  const params = new URL(popup.url()).searchParams;
  expect([...params.keys()]).toEqual(['app_version', 'os']);
  expect(params.get('app_version')).toMatch(/^\d+\.\d+\.\d+/);
  await popup.close();
}

test('Settings opens the feedback form with only the app version and OS', async ({ page }) => {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]:visible, button.settings-tab:visible').filter({ hasText: 'About' }).click();
  const button = page.locator('[data-setting-target="about-feedback"]').getByRole('button', { name: 'Send feedback' });
  await button.scrollIntoViewIfNeeded();
  await expect(button).toBeInViewport({ ratio: 1 });
  await page.screenshot({ path: path.join(directory, `feedback-settings-${test.info().project.name}.png`) });
  await expectForm(page, button);
});

test('a failed dictation offers a report beside Retry', async ({ page }) => {
  let fail = false;
  await page.route('**/__verenu_dev/events?*', async route => {
    const response = await route.fetch();
    const body = await response.json();
    if (fail) {
      fail = false;
      body.events.push({ id: 0, event: 'verenu:pipeline-failed', payload: new Date().toISOString() });
    }
    await route.fulfill({ response, json: body });
  });
  await page.reload();
  // Home listens for failures from mount, so an earlier event would be lost.
  await expect(page.locator('.empty-h, .day-row').first()).toBeVisible();
  fail = true;
  const row = page.locator('.banner-row').filter({ hasText: 'could not be transcribed' });
  const report = row.getByRole('button', { name: 'Report this problem' });
  const retry = row.getByRole('button', { name: 'Retry' });
  await expect(report).toBeInViewport({ ratio: 1 });
  await expect(retry).toBeInViewport({ ratio: 1 });
  const [text, left, right] = await Promise.all([row.locator('.day-text'), report, retry].map(item => item.boundingBox()));
  expect(text.width, 'The message stays readable beside or above its actions').toBeGreaterThan(140);
  expect(text.x + text.width <= left.x || text.y + text.height <= left.y).toBe(true);
  expect(left.x + left.width).toBeLessThanOrEqual(right.x);
  await page.screenshot({ path: path.join(directory, `feedback-failed-${test.info().project.name}.png`) });
  await expectForm(page, report);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
