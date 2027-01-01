import { test, expect } from './fixtures.mjs';
import path from 'node:path';
const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);

test('About source opens the organization repository', async ({ page }) => {
  // Opens a stand-in, because no test may ask the real GitHub.
  await page.context().route('https://github.com/**', route => route.fulfill({ contentType: 'text/html', body: '<title>Stand-in</title>' }));
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]:visible, button.settings-tab:visible').filter({ hasText: 'About' }).click();
  const source = page.locator('[data-setting-target="about-source"]').getByRole('button', { name: 'github.com/Verenu/Verenu', exact: true });
  await expect(source).toBeVisible();
  const popupPromise = page.waitForEvent('popup');
  await source.click();
  const popup = await popupPromise;
  await expect(popup).toHaveURL('https://github.com/Verenu/Verenu');
  await popup.close();
});

test('About update check uses real backend and reports failures honestly', async ({ page }) => {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]:visible, button.settings-tab:visible').filter({ hasText: 'About' }).click();
  const row = page.locator('[data-setting-target="about-updates"]');
  await expect(row.getByRole('button', { name: 'Check for updates', exact: true })).toBeVisible();
  await page.locator('.settings-page').evaluate(async element => {
    await Promise.all(element.getAnimations({ subtree: true }).filter(animation => animation.effect?.getComputedTiming().iterations !== Infinity).map(animation => animation.finished.catch(() => {})));
  });
  await page.screenshot({ path: path.join(directory, `updater-after-${test.info().project.name}.png`) });
  // A test session answers at once that GitHub is unavailable, so the request has to wait here.
  let letThrough;
  const seen = new Promise(resolve => { letThrough = resolve; });
  await page.route('**/__verenu_dev/invoke', async route => {
    if (route.request().postDataJSON()?.command === 'check_for_update') await seen;
    await route.fallback();
  });
  await row.getByRole('button', { name: 'Check for updates', exact: true }).click();
  const checking = row.getByRole('button', { name: 'Checking…', exact: true });
  await expect(checking).toBeVisible({ timeout: 10_000 });
  letThrough();
  await expect(checking).toHaveCount(0, { timeout: 30_000 });
  const status = row.locator('[role="status"]');
  await expect(status).toHaveText(/\S/, { timeout: 30_000 });
  await expect(status).toContainText(/latest version|is available|Could not check|unavailable|compatible/i, { timeout: 30_000 });
  await page.screenshot({ path: path.join(directory, `updater-result-${test.info().project.name}.png`) });
  await page.reload();
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]:visible, button.settings-tab:visible').filter({ hasText: 'About' }).click();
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
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]:visible, button.settings-tab:visible').filter({ hasText: 'About' }).click();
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
  let releaseCheck;
  let checkStarted;
  let checkDelivered;
  const pendingCheck = new Promise(resolve => { releaseCheck = resolve; });
  const checkArrived = new Promise(resolve => { checkStarted = resolve; });
  const checkReturned = new Promise(resolve => { checkDelivered = resolve; });
  await page.route('**/__verenu_dev/invoke', async route => {
    const command = route.request().postDataJSON()?.command;
    if (command === 'check_for_update') {
      checkStarted();
      await pendingCheck;
      await route.fulfill({ status: 200, json: null });
      checkDelivered();
      return;
    }
    if (command === 'install_update') return route.fulfill({ status: 200, json: 'installed' });
    return route.fallback();
  });
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]').click();
  await page.evaluate(async () => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    appStore.updateInfo = { version: '99.0.0', assetName: 'Verenu_99.0.0_amd64.AppImage', downloadUrl: 'https://example.invalid/synthetic.AppImage', installMode: 'install' };
  });
  const row = page.locator('[data-setting-target="about-updates"]');
  await row.getByRole('button', { name: 'Check for updates', exact: true }).click();
  await checkArrived;
  await page.locator('[data-debug-id="nav.back"]').click();
  await page.locator('.update-banner .callout-action').click();
  await expect.poll(() => page.evaluate(async () => (await import('/src/lib/stores.svelte.ts')).appStore.updateInstalled)).toBe(true);
  releaseCheck();
  await checkReturned;
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expect(page.locator('[data-update-card]')).toContainText('Restarting into Verenu 99.0.0');
  await expect(page.locator('.update-banner')).toHaveCount(0);
});

test('a late dismissal cannot hide the installed update', async ({ page }) => {
  let releaseDismissal;
  let dismissalStarted;
  let dismissalDelivered;
  const pendingDismissal = new Promise(resolve => { releaseDismissal = resolve; });
  const dismissalArrived = new Promise(resolve => { dismissalStarted = resolve; });
  const dismissalReturned = new Promise(resolve => { dismissalDelivered = resolve; });
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON() ?? {};
    if (command === 'save_setting' && args?.key === 'update_dismissed_version' && args?.value === '99.0.0') {
      dismissalStarted();
      await pendingDismissal;
      await route.fulfill({ status: 200, json: null });
      dismissalDelivered();
      return;
    }
    if (command === 'install_update') return route.fulfill({ status: 200, json: 'installed' });
    return route.fallback();
  });
  await page.evaluate(async () => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    appStore.updateInfo = { version: '99.0.0', assetName: 'Verenu_99.0.0_amd64.AppImage', downloadUrl: 'https://example.invalid/synthetic.AppImage', installMode: 'install' };
  });
  const banner = page.locator('.update-banner');
  await banner.getByRole('button', { name: 'Dismiss', exact: true }).click();
  await dismissalArrived;
  await banner.locator('.callout-action').click();
  await expect.poll(() => page.evaluate(async () => (await import('/src/lib/stores.svelte.ts')).appStore.updateInstalled)).toBe(true);
  releaseDismissal();
  await dismissalReturned;
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expect(page.locator('[data-update-card]')).toContainText('Restarting into Verenu 99.0.0');
  await expect(page.locator('.update-banner')).toHaveCount(0);
});

test('a pending beta setting change blocks installation until the offer is refreshed', async ({ page }) => {
  let releaseSave;
  let saveStarted;
  let saveReturned;
  let notificationSaved;
  let installs = 0;
  const pendingSave = new Promise(resolve => { releaseSave = resolve; });
  const saveArrived = new Promise(resolve => { saveStarted = resolve; });
  const returned = new Promise(resolve => { saveReturned = resolve; });
  const notification = new Promise(resolve => { notificationSaved = resolve; });
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON() ?? {};
    if (command === 'get_setting' && args?.key === 'beta_updates_enabled') {
      return route.fulfill({ status: 200, json: false });
    }
    if (command === 'save_setting' && args?.key === 'beta_updates_enabled') {
      saveStarted();
      await pendingSave;
      await route.fulfill({ status: 200, json: null });
      saveReturned();
      return;
    }
    if (command === 'save_setting' && args?.key === 'update_notified_version') {
      await route.fulfill({ status: 200, json: null });
      notificationSaved();
      return;
    }
    if (command === 'install_update') {
      installs++;
      return route.fulfill({ status: 200, json: 'installed' });
    }
    if (command === 'check_for_update') return route.fulfill({ status: 200, json: null });
    return route.fallback();
  });
  try {
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.about"]').click();
    await page.evaluate(async () => {
      const { appStore } = await import('/src/lib/stores.svelte.ts');
      appStore.updateInfo = { version: '99.0.0', assetName: 'Verenu_99.0.0_amd64.AppImage', downloadUrl: 'https://example.invalid/synthetic.AppImage', installMode: 'install' };
    });
    await page.getByRole('switch', { name: 'Beta updates' }).click();
    await page.getByRole('button', { name: 'Enable beta updates' }).click();
    await saveArrived;
    await page.locator('[data-debug-id="nav.back"]').click();
    await expect(page.locator('.update-banner .callout-action')).toBeDisabled();
    expect(installs).toBe(0);
    releaseSave();
    await returned;
    await notification;
    await expect(page.locator('.update-banner')).toHaveCount(0);
    expect(installs).toBe(0);
  } finally {
    releaseSave();
  }
});

test('a failed beta save restores the toggle after navigating away and back', async ({ page }) => {
  let releaseSave;
  let saveStarted;
  const pending = new Promise(resolve => { releaseSave = resolve; });
  const started = new Promise(resolve => { saveStarted = resolve; });
  await page.route('**/__verenu_dev/invoke', async route => {
    const { command, args } = route.request().postDataJSON() ?? {};
    if (command === 'get_setting' && args?.key === 'beta_updates_enabled') return route.fulfill({ status: 200, json: false });
    if (command === 'save_setting' && args?.key === 'beta_updates_enabled') {
      saveStarted();
      await pending;
      return route.fulfill({ status: 500, json: { error: 'Synthetic setting failure' } });
    }
    return route.fallback();
  });
  try {
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.about"]').click();
    await page.getByRole('switch', { name: 'Beta updates' }).click();
    await page.getByRole('button', { name: 'Enable beta updates' }).click();
    await started;
    await page.locator('[data-debug-id="nav.back"]').click();
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.about"]').click();
    const toggle = page.getByRole('switch', { name: 'Beta updates' });
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
    await expect(toggle).toBeDisabled();
    releaseSave();
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await expect(toggle).toBeEnabled();
  } finally {
    releaseSave();
  }
});

test('developer reinstall survives navigation and restarts by itself', async ({ page }) => {
  let installs = 0;
  let restarts = 0;
  let completeInstall;
  const installPending = new Promise(resolve => { completeInstall = resolve; });
  await page.route('**/__verenu_dev/invoke', async route => {
    const command = route.request().postDataJSON()?.command;
    if (command === 'reinstall_latest_update') {
      installs++;
      await installPending;
      return route.fulfill({ status: 200, json: { version: '0.21.0', outcome: 'installed' } });
    }
    if (command === 'restart_app') {
      restarts++;
      return route.fulfill({ status: 500, json: { error: 'Synthetic replacement failure' } });
    }
    return route.fallback();
  });
  await page.evaluate(async () => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    appStore.updateInfo = { version: '99.0.0', assetName: 'Verenu_99.0.0_amd64.AppImage', downloadUrl: 'https://example.invalid/synthetic.AppImage', installMode: 'install' };
  });
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]').click();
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
  completeInstall();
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

test('a failed update says so once and can be tried again', async ({ page }) => {
  let installs = 0;
  await page.route('**/__verenu_dev/invoke', async route => {
    if (route.request().postDataJSON()?.command !== 'install_update') return route.fallback();
    installs++;
    if (installs > 1) return route.fulfill({ status: 200, json: 'installed' });
    return route.fulfill({ status: 500, json: { error: 'The update was cancelled at the password prompt. Nothing changed, and you can try again.' } });
  });
  await page.evaluate(async () => {
    const { appStore } = await import('/src/lib/stores.svelte.ts');
    appStore.updateInfo = { version: '99.0.0', assetName: 'verenu-99.0.0-1-x86_64.pkg.tar.zst', downloadUrl: 'https://example.invalid/synthetic.pkg.tar.zst', installMode: 'install' };
  });
  await page.locator('.update-banner .callout-action').click();
  const card = page.locator('[data-update-card]');
  await expect(card).toContainText('Verenu was not updated');
  await expect(card).toContainText('cancelled at the password prompt');
  await expect(page.getByText('cancelled at the password prompt')).toHaveCount(1);
  await expect(page.locator('.update-banner')).toHaveCount(0);
  await card.getByRole('button', { name: 'Try again' }).click();
  await expect(card).toContainText('Restarting into Verenu 99.0.0');
  expect(installs).toBe(2);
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
