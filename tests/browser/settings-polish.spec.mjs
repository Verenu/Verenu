import { test, expect, openSettings } from './fixtures.mjs';

test('the About footer disappears while an unopened section loads', async ({ page }) => {
  const delayed = Promise.withResolvers();
  const requested = Promise.withResolvers();
  await page.route('**/PrivacySection.svelte*', async route => {
    requested.resolve();
    await delayed.promise;
    await route.continue();
  });
  await openSettings(page, 'about');
  await expect(page.getByRole('heading', { name: 'About', exact: true })).toBeVisible();
  await expect(page.locator('.settings-foot')).toBeVisible();
  await page.locator('[data-debug-id="settings.privacy"]').click();
  await requested.promise;
  const state = await page.evaluate(() => ({
    selected: document.querySelector('.settings-nav-item.active')?.getAttribute('data-debug-id'),
    footers: document.querySelectorAll('.settings-foot').length,
  }));
  expect(state).toEqual({ selected: 'settings.privacy', footers: 0 });
  delayed.resolve();
  await expect(page.getByRole('heading', { name: 'Privacy', exact: true })).toBeVisible();
});

test('Audio values roll their digits and advanced fades disclose smoothly', async ({ page, session }) => {
  test.skip(process.platform !== 'linux', 'The volume control is Linux only');
  await session.save({ duck_target: 40 });
  await openSettings(page, 'advanced');
  const slider = page.getByRole('slider', { name: 'Volume of audio while dictating' });
  const value = page.locator('.sound-volume-value').first();
  await expect(value.locator('.rolling-sr')).toHaveText('40%');
  await slider.fill('73');
  await expect(value.locator('.rolling-sr')).toHaveText('73%');
  await expect(value.locator('.rolling-strip').first()).toHaveCSS('transition-property', 'transform');

  const fades = page.getByRole('button', { name: 'Fade timing' });
  await expect(fades).toHaveAttribute('aria-expanded', 'false');
  await fades.click();
  await expect(fades).toHaveAttribute('aria-expanded', 'true');
  await expect(fades).toHaveAttribute('aria-controls', 'volume-fades-details');
  await expect(page.locator('#volume-fades-details').getByText('Fade down duration')).toBeVisible();
  await fades.click();
  await expect(page.locator('#volume-fades-details')).toHaveCount(0);
});

test('Switching Settings pages never shows the old and new page together', async ({ page }) => {
  await openSettings(page, 'general');
  await expect(page.locator('.settings-page .panel')).toHaveCount(1);
  await page.locator('[data-debug-id="settings.text"]').click();
  const overlap = await page.evaluate(async () => {
    const deadline = performance.now() + 900;
    while (performance.now() < deadline) {
      const visible = [...document.querySelectorAll('.settings-page .panel')]
        .filter((panel) => Number(getComputedStyle(panel).opacity) > 0.05);
      if (visible.length > 1) return true;
      await new Promise((resolve) => requestAnimationFrame(resolve));
    }
    return false;
  });
  expect(overlap).toBe(false);
});

test('Settings opened again while it is still closing shows its page', async ({ page }) => {
  await openSettings(page, 'general');
  await page.waitForTimeout(400);
  await page.evaluate(async () => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    appStore.settingsOpen = false;
    await new Promise((resolve) => setTimeout(resolve, 60));
    appStore.settingsOpen = true;
  });
  await expect(page.locator('.settings-page')).toHaveCSS('visibility', 'visible');
  await expect(page.locator('.settings-page')).toHaveCSS('opacity', '1');
});

test('each integration is one row of a card, with one action until it is set up', async ({ page }) => {
  await openSettings(page, 'integrations');
  const github = page.getByRole('region', { name: 'GitHub integration', exact: true });
  await expect(github).toBeVisible();
  await expect(page.locator('.ui-card', { has: github })).toHaveCSS('border-top-left-radius', /^(1[2-9]|[2-9]\d)px$/);
  await expect(github.getByRole('button')).toHaveCount(1);
  await github.getByRole('button', { name: 'Set up GitHub' }).click();
  await expect(github.getByRole('textbox', { name: 'GitHub username' })).toBeFocused();
  await github.getByRole('button', { name: 'Cancel' }).click();
  await expect(github.getByRole('button', { name: 'Set up GitHub' })).toBeFocused();
});
