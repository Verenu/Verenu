import { test, expect } from './fixtures.mjs';

const failure = {
  id: 'dictation', requested: 'Ctrl + Super', active: null, codes: [],
  note: 'Global shortcuts are unavailable. The desktop portal could not identify Verenu. Reinstall Verenu and restart the app. Verenu will retry automatically. Details: Creating shortcut session: An app id is required',
};
const working = { ...failure, active: 'Ctrl + Super', codes: ['ControlLeft', 'MetaLeft'], note: null };

async function publish(page, status) {
  await page.evaluate(async (item) => {
    const { emit } = await import('/src/lib/tauri.ts');
    await emit('verenu:shortcuts-changed', [item]);
  }, status);
}

test('shortcut failure remains visible and ready recovery restores dictation guidance', async ({ page, readySpeech }) => {
  await expect(page.getByRole('heading', { name: /Hold Ctrl.*Super.*to dictate/ })).toBeVisible();
  await publish(page, failure);
  await expect(page.getByRole('heading', { name: 'Dictation shortcut unavailable' })).toBeVisible();
  await expect(page.getByRole('status').filter({ hasText: 'An app id is required' })).toBeVisible();
  await expect(page.getByText('Hold Unavailable', { exact: false })).toHaveCount(0);
  await page.evaluate(async () => {
    const { emit } = await import('/src/lib/tauri.ts');
    await emit('verenu:hotkey-changed', ['ControlLeft', 'MetaLeft']);
  });
  await expect(page.getByRole('heading', { name: 'Dictation shortcut unavailable' })).toBeVisible();
  await page.evaluate(async () => {
    const { emit } = await import('/src/lib/tauri.ts');
    await emit('open-flow:open-settings-section', 'general');
  });
  await expect(page.getByRole('button', { name: 'Change dictation hotkey' })).toBeVisible();
  await publish(page, failure);
  await expect(page.getByRole('alert').filter({ hasText: 'An app id is required' })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await publish(page, working);
  await expect(page.getByRole('alert').filter({ hasText: 'An app id is required' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: /Hold Ctrl.*Super.*to dictate/ })).toBeVisible();
  await expect(page.getByRole('status').filter({ hasText: 'An app id is required' })).toHaveCount(0);
});

test('a shortcut service without Hyprland is explained once and offers a restart', async ({ page, readySpeech }) => {
  let restarts = 0;
  let refuse = true;
  await page.route('**/__verenu_dev/invoke', (route) => {
    if (route.request().postDataJSON().command !== 'restart_shortcut_portal') return route.fallback();
    restarts += 1;
    return refuse
      ? route.fulfill({ status: 500, json: { error: 'Could not restart the shortcut service.' } })
      : route.fulfill({ json: null });
  });
  const reason = "Shortcuts are off because the desktop's shortcut service started without Hyprland.";
  const down = (id, requested, note = null) => ({ id, requested, active: null, codes: [], note, conflict: null, can_restart_portal: id === 'dictation' });
  const all = [down('dictation', 'Ctrl + Super', reason), down('copy', 'Ctrl+Alt+C'), down('cancel', 'Escape'), down('handsfree', 'Space')];
  const send = (items) => page.evaluate(async (list) => {
    const { emit } = await import('/src/lib/tauri.ts');
    await emit('verenu:shortcuts-changed', list);
  }, items);

  await expect(page.getByRole('heading', { name: /to dictate/ })).toBeVisible();
  await send(all);
  await expect(page.getByRole('heading', { name: 'Dictation shortcut unavailable' })).toBeVisible();
  await expect(page.getByText(reason)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Restart service' })).toBeVisible();

  await page.evaluate(async () => {
    const { emit } = await import('/src/lib/tauri.ts');
    await emit('open-flow:open-settings-section', 'general');
  });
  await expect(page.getByRole('button', { name: 'Change dictation hotkey' })).toBeVisible();
  await send(all);
  const settings = page.locator('.settings-body');
  await expect(settings.locator('.shortcut-note')).toHaveCount(1);
  await expect(settings.getByRole('alert')).toContainText(reason);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  await settings.getByRole('button', { name: 'Restart service' }).click();
  await expect(settings.getByRole('alert')).toContainText('Could not restart the shortcut service');
  refuse = false;
  await settings.getByRole('button', { name: 'Restart service' }).click();
  await expect(settings.getByRole('button', { name: 'Restarting…' })).toBeDisabled();
  await send([working]);
  await expect(settings.locator('.shortcut-note')).toHaveCount(0);
  expect(restarts).toBe(2);
});

test('shortcut recovery keeps setup guidance while speech is not ready', async ({ page, incompleteSpeech }) => {
  await expect(page.getByRole('heading', { name: 'Finish dictation setup' })).toBeVisible();
  await publish(page, failure);
  await expect(page.getByRole('heading', { name: 'Dictation shortcut unavailable' })).toBeVisible();
  await page.evaluate(async () => {
    const { emit } = await import('/src/lib/tauri.ts');
    await emit('open-flow:open-settings-section', 'general');
  });
  await expect(page.getByRole('button', { name: 'Change dictation hotkey' })).toBeVisible();
  await publish(page, working);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('heading', { name: 'Finish dictation setup' })).toBeVisible();
  await expect(page.getByRole('heading', { name: /Hold Ctrl.*Super.*to dictate/ })).toHaveCount(0);
  await expect(page.getByText('does not support speech recognition')).toBeVisible();
});
