import { test, expect } from './fixtures.mjs';

const KEYS = ['appearance_mode', 'accent_color', 'custom_theme', 'nightly_art_enabled'];

/** Sessions run the version of their source, which is a nightly one while a nightly is being released. */
async function runVersion(page, version) {
  await expect.poll(() => page.evaluate(async () => (await import('/src/lib/stores.svelte.ts')).appStore.appVersion)).not.toBe('');
  await page.evaluate(async (value) => { (await import('/src/lib/stores.svelte.ts')).appStore.appVersion = value; }, version);
}

async function openAppearance(page) {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.appearance"]').click();
  await expect(page.getByRole('heading', { name: 'Appearance', level: 2 })).toBeVisible();
}

test('nightly art follows its switch, the accent, and the theme', async ({ page, session }, testInfo) => {
  const previous = Object.fromEntries(await Promise.all(KEYS.map(async (key) => [key, await session.invoke('get_setting', { key })])));
  const art = page.locator('.nightly-art');
  const toggle = page.getByRole('switch', { name: 'Nightly art', exact: true });
  const row = page.locator('[data-setting-target="appearance-nightly-art"]');
  const saved = (key) => session.invoke('get_setting', { key });
  try {
    await session.invoke('save_setting', { key: 'appearance_mode', value: 'dark' });
    await session.invoke('save_setting', { key: 'accent_color', value: null });
    await page.reload();
    await runVersion(page, '0.22.0');
    await openAppearance(page);
    await expect(toggle).toHaveCount(0);
    await expect(art).toHaveCount(0);

    await runVersion(page, '0.22.0-nightly.20261228');
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
    await expect(art).toHaveCount(1);
    await expect(page.locator('.beta-marker')).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath('on.png') });

    await toggle.click();
    await expect(art).toHaveCount(0);
    await expect.poll(() => saved('nightly_art_enabled')).toBe(false);
    await page.reload();
    await runVersion(page, '0.22.0-nightly.20261228');
    await openAppearance(page);
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await expect(art).toHaveCount(0);
    await toggle.click();
    await expect(art).toHaveCount(1);
    await expect.poll(() => saved('nightly_art_enabled')).toBe(true);

    // An accent without a picture turns it off and locks the switch, and the saved choice stays.
    await page.getByRole('button', { name: 'Custom accent color' }).click();
    await page.getByRole('textbox', { name: 'Accent color hex value' }).fill('12AB34');
    await expect(toggle).toBeDisabled();
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await expect(row).toContainText('custom accent');
    await expect(art).toHaveCount(0);
    expect(await saved('nightly_art_enabled')).toBe(true);
    await page.getByRole('radio', { name: 'Orange', exact: true }).click();
    await expect(toggle).toBeEnabled();
    await expect(art).toHaveCSS('--night', '#D9733B');

    await page.getByRole('button', { name: 'Tokyo Night', exact: true }).click();
    await expect(toggle).toBeDisabled();
    await expect(row).toContainText('Turn off the theme');
    await expect(art).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath('theme.png') });
    await page.getByRole('button', { name: 'Turn off theme', exact: true }).click();
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
    await expect(art).toHaveCount(1);
  } finally {
    for (const key of KEYS) {
      await session.invoke('save_setting', { key, value: previous[key] ?? (key === 'appearance_mode' ? 'system' : key === 'nightly_art_enabled' ? true : null) });
    }
  }
});

test('nightly art plays once, rests, and stays still under reduced motion', async ({ page }) => {
  // The narrow sidebar has no room for the picture.
  await page.setViewportSize({ width: 1320, height: 860 });
  const running = () => page.evaluate(() => document.querySelector('.nightly-art')?.getAnimations({ subtree: true })
    .filter((animation) => animation instanceof CSSAnimation).length ?? -1);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.clock.install();
  await page.reload();
  await runVersion(page, '0.22.0-nightly.20261228');
  await expect(page.locator('.nightly-art')).toHaveCount(1);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect.poll(running).toBeGreaterThan(20);
  await page.clock.runFor(15_000);
  await expect.poll(running).toBe(0);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  expect(await running()).toBe(0);
  await page.clock.runFor(5 * 60_000);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect.poll(running).toBeGreaterThan(20);

  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect.poll(running).toBe(0);
});
