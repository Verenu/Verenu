import { test, expect } from './fixtures.mjs';

const problem = 'Echo cancellation did not run for the last dictation because PipeWire gave Verenu no speaker audio.';

test('Audio settings say when echo cancellation is not running', async ({ page, session }) => {
  test.skip(process.platform !== 'linux', 'Echo cancellation is Linux only');
  const initial = await session.invoke('get_setting', { key: 'echo_cancellation' });
  const reported = [];
  try {
    await session.invoke('save_setting', { key: 'echo_cancellation', value: false });
    await page.route('**/__verenu_dev/invoke', async route => {
      if (route.request().postDataJSON().command !== 'get_echo_cancellation_problem') return route.continue();
      const response = await route.fetch();
      reported.push({ ok: response.ok(), value: await response.json() });
      await route.fulfill({ response, json: problem });
    });
    await page.locator('[data-debug-id="nav.settings"]').click();
    await page.locator('[data-debug-id="settings.advanced"]').click();
    await page.getByRole('button', { name: 'More options', exact: true }).click();
    const row = page.locator('[data-setting-target="audio-echo-cancellation"]');
    const toggle = row.getByRole('switch', { name: 'Echo cancellation' });
    await expect(toggle).toHaveAttribute('aria-checked', 'false');
    await expect(row.getByRole('note')).toHaveCount(0);

    await toggle.click();
    await expect(row.getByRole('note')).toHaveText(problem);
    // The real backend has nothing to report, or that this computer lacks the tool.
    expect(reported.length).toBeGreaterThan(0);
    for (const { ok, value } of reported) {
      expect(ok).toBe(true);
      if (value !== null) expect(value).toContain('pw-record is not installed');
    }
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
