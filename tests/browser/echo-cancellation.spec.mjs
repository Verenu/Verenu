import { test, expect } from './fixtures.mjs';

const problem = 'Echo cancellation did not run for the last dictation because PipeWire gave Verenu no speaker audio.';

test('Audio settings say when echo cancellation is not running', async ({ page, session }) => {
  test.skip(process.platform !== 'linux', 'Echo cancellation is Linux only');
  const initial = await session.invoke('get_setting', { key: 'echo_cancellation' });
  try {
    await session.invoke('save_setting', { key: 'echo_cancellation', value: false });
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON().command !== 'get_echo_cancellation_problem') return route.continue();
      // Fails if the backend does not serve the command.
      const response = await route.fetch();
      expect(await response.json()).toBeNull();
      await route.fulfill({ response, json: problem });
    });
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.advanced"]:visible, button.settings-tab:visible').filter({ hasText: 'Audio' }).click();
    const row = page.locator('[data-setting-target="audio-echo-cancellation"]');
    const toggle = row.getByRole('switch', { name: 'Echo cancellation' });
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await expect(row.getByRole('note')).toHaveCount(0);

    await toggle.click();
    await expect(row.getByRole('note')).toHaveText(problem);
    const bounds = await row.getByRole('note').boundingBox();
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize().width);
    await expect.poll(() => session.invoke('get_setting', { key: 'echo_cancellation' })).toBe(true);

    await toggle.click();
    await expect(row.getByRole('note')).toHaveCount(0);
  } finally {
    await page.unrouteAll({ behavior: 'wait' });
    await session.invoke('save_setting', { key: 'echo_cancellation', value: initial ?? false });
  }
});
