import { test, expect, holdCommand, openSettings, sessionDirectory as directory } from './fixtures.mjs';
import path from 'node:path';

const offerUpdate = page => page.evaluate(async () => {
  const { appStore } = await import('/src/lib/stores.svelte.ts');
  appStore.updateInfo = { version: '99.0.0', assetName: 'Verenu_99.0.0_amd64.AppImage', downloadUrl: 'https://example.invalid/synthetic.AppImage', installMode: 'install' };
});
const installed = page => expect.poll(() => page.evaluate(async () => (await import('/src/lib/stores.svelte.ts')).appStore.updateInstalled)).toBe(true);
const twoFrames = page => page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
/** Answers commands in the page itself. A command whose function gives nothing back goes on to the backend. */
const answer = (page, answers) => page.route('**/__verenu_dev/invoke', async route => {
  const { command, args } = route.request().postDataJSON() ?? {};
  const json = answers[command]?.(args);
  await (json === undefined ? route.fallback() : route.fulfill({ status: 200, json }));
});
const NOTHING = { status: 200, json: null };

test('About source opens the organization repository', async ({ page }) => {
  // Opens a stand-in, because no test may ask the real GitHub.
  await page.context().route('https://github.com/**', route => route.fulfill({ contentType: 'text/html', body: '<title>Stand-in</title>' }));
  await openSettings(page, 'about');
  const source = page.locator('[data-setting-target="about-source"]').getByRole('button', { name: 'github.com/Verenu/Verenu', exact: true });
  await expect(source).toBeVisible();
  const popupPromise = page.waitForEvent('popup');
  await source.click();
  const popup = await popupPromise;
  await expect(popup).toHaveURL('https://github.com/Verenu/Verenu');
  await popup.close();
});

test('About update check uses real backend and reports failures honestly', async ({ page }) => {
  await openSettings(page, 'about');
  const row = page.locator('[data-setting-target="about-updates"]');
  await expect(row.getByRole('button', { name: 'Check for updates', exact: true })).toBeVisible();
  await page.locator('.settings-page').evaluate(async element => {
    await Promise.all(element.getAnimations({ subtree: true }).filter(animation => animation.effect?.getComputedTiming().iterations !== Infinity).map(animation => animation.finished.catch(() => {})));
  });
  await page.screenshot({ path: path.join(directory, `updater-after-${test.info().project.name}.png`) });
  // A test session answers at once that GitHub is unavailable, so the request has to wait here.
  const check = await holdCommand(page, 'check_for_update');
  await row.getByRole('button', { name: 'Check for updates', exact: true }).click();
  const checking = row.getByRole('button', { name: 'Checking…', exact: true });
  await expect(checking).toBeVisible({ timeout: 10_000 });
  check.release();
  await expect(checking).toHaveCount(0, { timeout: 30_000 });
  const status = row.locator('[role="status"]');
  await expect(status).toHaveText(/\S/, { timeout: 30_000 });
  await expect(status).toContainText(/latest version|is available|Could not check|unavailable|compatible/i, { timeout: 30_000 });
  await page.screenshot({ path: path.join(directory, `updater-result-${test.info().project.name}.png`) });
  await page.reload();
  await openSettings(page, 'about');
  await expect(row).toBeVisible();
});

test('browser session cannot invoke native updater installation', async ({ session }) => {
  const url = new URL(session.access.localAccessUrl).origin;
  const response = await fetch(`${url}/__verenu_dev/invoke`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${session.access.token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ command: 'install_update', args: { downloadUrl: 'https://github.com/Verenu/Verenu/releases/download/test/Verenu_99.0.0_amd64.AppImage' } }),
  });
  expect(response.status).toBe(403);
});

test('an installed update says that Verenu restarts by itself', async ({ page }) => {
  await openSettings(page, 'about');
  await page.evaluate(async () => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    appStore.updateInfo = { version: '99.0.0', assetName: 'Verenu_99.0.0_amd64.AppImage', downloadUrl: 'https://example.invalid/synthetic.AppImage', installMode: 'install' };
    appStore.updateInstalled = true;
    appStore.updateProgress = 'Update ready. Restarting Verenu…';
  });
  const row = page.locator('[data-setting-target="about-updates"]');
  await expect(row.getByText('Update ready. Restarting Verenu…')).toBeVisible();
  await expect(row.getByRole('button', { name: 'Installed', exact: true })).toBeDisabled();
  await expect(page.locator('[data-update-card]')).toContainText('It comes back the way you left it.');
});

test('a late update check cannot hide the installed update', async ({ page }) => {
  const check = await holdCommand(page, 'check_for_update', null, { reply: NOTHING });
  await answer(page, { install_update: () => 'installed' });
  await openSettings(page, 'about');
  await offerUpdate(page);
  const row = page.locator('[data-setting-target="about-updates"]');
  await row.getByRole('button', { name: 'Check for updates', exact: true }).click();
  await check.sent;
  await page.locator('[data-debug-id="nav.back"]').click();
  await page.locator('.update-banner .callout-action').click();
  await installed(page);
  await check.release();
  await twoFrames(page);
  await expect(page.locator('[data-update-card]')).toContainText('Restarting into Verenu 99.0.0');
  await expect(page.locator('.update-banner')).toHaveCount(0);
});

test('a late dismissal cannot hide the installed update', async ({ page }) => {
  const dismissal = await holdCommand(page, 'save_setting', 'update_dismissed_version', { reply: NOTHING });
  await answer(page, { install_update: () => 'installed' });
  await offerUpdate(page);
  const banner = page.locator('.update-banner');
  await banner.getByRole('button', { name: 'Dismiss', exact: true }).click();
  await dismissal.sent;
  await banner.locator('.callout-action').click();
  await installed(page);
  await dismissal.release();
  await twoFrames(page);
  await expect(page.locator('[data-update-card]')).toContainText('Restarting into Verenu 99.0.0');
  await expect(page.locator('.update-banner')).toHaveCount(0);
});

test('a pending beta setting change blocks installation until the offer is refreshed', async ({ page }) => {
  let installs = 0;
  const notification = Promise.withResolvers();
  await answer(page, {
    get_setting: ({ key }) => key === 'beta_updates_enabled' ? false : undefined,
    save_setting: ({ key }) => { if (key === 'update_notified_version') { notification.resolve(); return null; } },
    install_update: () => { installs++; return 'installed'; },
    check_for_update: () => null,
  });
  const save = await holdCommand(page, 'save_setting', 'beta_updates_enabled', { reply: NOTHING });
  await openSettings(page, 'about');
  await offerUpdate(page);
  await page.getByRole('switch', { name: 'Beta updates' }).click();
  await page.getByRole('button', { name: 'Enable beta updates' }).click();
  await save.sent;
  await page.locator('[data-debug-id="nav.back"]').click();
  await expect(page.locator('.update-banner .callout-action')).toBeDisabled();
  expect(installs).toBe(0);
  await save.release();
  await notification.promise;
  await expect(page.locator('.update-banner')).toHaveCount(0);
  expect(installs).toBe(0);
});

test('a failed beta save restores the toggle after navigating away and back', async ({ page }) => {
  await answer(page, { get_setting: ({ key }) => key === 'beta_updates_enabled' ? false : undefined });
  const save = await holdCommand(page, 'save_setting', 'beta_updates_enabled', { reply: { status: 500, json: { error: 'Synthetic setting failure' } } });
  await openSettings(page, 'about');
  await page.getByRole('switch', { name: 'Beta updates' }).click();
  await page.getByRole('button', { name: 'Enable beta updates' }).click();
  await save.sent;
  await page.locator('[data-debug-id="nav.back"]').click();
  await openSettings(page, 'about');
  const toggle = page.getByRole('switch', { name: 'Beta updates' });
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  await expect(toggle).toBeDisabled();
  save.release();
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  await expect(toggle).toBeEnabled();
});

test('developer reinstall survives navigation and restarts by itself', async ({ page }) => {
  let installs = 0;
  let restarts = 0;
  const install = Promise.withResolvers();
  await page.route('**/__verenu_dev/invoke', async route => {
    const command = route.request().postDataJSON()?.command;
    if (command === 'reinstall_latest_update') {
      installs++;
      await install.promise;
      return route.fulfill({ status: 200, json: { version: '0.21.0', outcome: 'installed' } });
    }
    if (command === 'restart_app') {
      restarts++;
      return route.fulfill({ status: 500, json: { error: 'Synthetic replacement failure' } });
    }
    return route.fallback();
  });
  await offerUpdate(page);
  await openSettings(page, 'about');
  const version = page.locator('button.version-tap');
  await expect(version).toBeVisible();
  for (let tap = 0; tap < 10; tap++) await version.click();
  await page.locator('[data-debug-id="settings.developer"]').click();
  await page.getByRole('tab', { name: 'Developer Settings' }).click();
  const button = page.locator('[data-setting-target="developer-installer"]').getByRole('button');
  await button.click();
  await expect(button).toBeDisabled();
  await page.getByRole('tab', { name: 'Overview', exact: true }).click();
  await page.getByRole('tab', { name: 'Developer Settings' }).click();
  await expect(button).toBeDisabled();
  install.resolve();
  await expect(button).toBeDisabled();
  await expect(page.getByRole('status').filter({ hasText: 'v0.21.0 is ready' })).toContainText('restarts by itself');
  await page.getByRole('tab', { name: 'Overview', exact: true }).click();
  await page.getByRole('tab', { name: 'Developer Settings' }).click();
  await expect(button).toHaveText('Reinstall latest');
  await expect(button).toBeDisabled();
  await expect(page.getByRole('status').filter({ hasText: 'v0.21.0 is ready' })).toContainText('restarts by itself');
  await page.locator('[data-debug-id="nav.back"]').click();
  await expect(page.locator('[data-update-card]')).toContainText('Restarting into Verenu 99.0.0');
  await expect(page.locator('.update-banner')).toHaveCount(0);
  expect(restarts).toBe(0);
  expect(installs).toBe(1);
});

test('the update card names what a restart waits for', async ({ page }) => {
  const show = phase => page.evaluate(async next => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    const { updateFlow } = await import('/src/lib/updateFlow.svelte.ts');
    appStore.updateInstalled = true;
    updateFlow.version = '99.0.0';
    updateFlow.restart = next;
  }, phase);
  const card = page.locator('[data-update-card]');
  await show('dictation');
  await expect(card).toContainText('as soon as your dictation is finished');
  await expect(card.getByRole('button')).toHaveCount(0);
  await show('unsaved');
  await expect(card.getByRole('button', { name: 'Restart without saving' })).toBeVisible();
  const box = await card.boundingBox();
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize().width);
});
