import { test, expect } from './fixtures.mjs';

test.use({ reducedMotion: 'reduce', colorScheme: 'light' });

test('Context dialog and privacy settings retain their reviewed appearance', async ({ page, session, cachedCatalogs }) => {
  const original = await session.invoke('get_setting', { key: 'appearance_mode' });
  try {
    await session.invoke('save_setting', { key: 'appearance_mode', value: 'light' });
    await page.reload();
    await page.getByRole('button', { name: 'New context group', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'New context group', exact: true });
    await expect(dialog).toBeVisible();
    await page.evaluate(() => document.fonts.ready);
    await expect(dialog).toHaveScreenshot('new-context.png', { animations: 'disabled', caret: 'hide', maxDiffPixelRatio: 0.002 });
    await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.privacy"]').click();
    const privacy = page.locator('.settings-page .panel:visible').last();
    await privacy.getByRole('button', { name: 'More options', exact: true }).click();
    await expect(privacy.getByRole('switch', { name: 'Cleanup cache', exact: true })).toBeVisible();
    await page.evaluate(() => Promise.all(document.getAnimations().map(animation => animation.finished.catch(() => {}))));
    // The pointer still rests where "More options" was, which can be a button after scrolling back.
    await page.mouse.move(0, 0);
    await privacy.evaluate(element => element.scrollTo(0, 0));
    // The acceptance date and install ID change per run, so mask them.
    await expect(privacy).toHaveScreenshot('privacy.png', {
      animations: 'disabled',
      caret: 'hide',
      maxDiffPixelRatio: 0.002,
      mask: [
        privacy.locator('[data-setting-target="privacy-consent-status"] .desc'),
        privacy.locator('[data-testid="install-id"]'),
      ],
    });
  } finally { await session.invoke('save_setting', { key: 'appearance_mode', value: original ?? 'system' }); }
});
