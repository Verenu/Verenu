import { test, expect, openDatabase, openSettings } from './fixtures.mjs';

function seedCache() {
  const db = openDatabase();
  try {
    db.prepare("INSERT OR REPLACE INTO cleanup_cache(key,clean_text,expires_at,created_at_epoch,last_hit_at_epoch,expires_at_epoch) VALUES(?,?,datetime('now','+7 days'),unixepoch(),unixepoch(),unixepoch()+604800)").run('synthetic-clear-regression', 'Public synthetic cached output.');
  } finally { db.close(); }
}

test('invalid cache preferences fail without changing persisted settings', async ({ session }) => {
  const before = await session.setting('cleanup_cache_enabled');
  const response = await fetch(new URL('/__verenu_dev/invoke', session.access.localAccessUrl), {
    method: 'POST', headers: { Authorization: `Bearer ${session.access.token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ command: 'save_setting', args: { key: 'cleanup_cache_enabled', value: 'false' } }),
  });
  expect(response.ok).toBeFalsy();
  expect(await session.setting('cleanup_cache_enabled')).toBe(before);
});

test('cleanup caching can be disabled, reloaded, enabled, and cleared', async ({ page, session }) => {
  await session.save({ cleanup_cache_enabled: true });
  seedCache();
  expect((await session.invoke('get_cleanup_cache_status')).entry_count).toBeGreaterThan(0);
  await openSettings(page, 'privacy');
  await page.getByRole('button', { name: 'More options', exact: true }).click();
  const toggle = page.getByRole('switch', { name: 'Cleanup cache', exact: true });
  const storage = page.locator('[data-setting-target="privacy-cache-storage"]');
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  await expect(storage).toContainText('of text.');
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  await expect(storage).toContainText('Caching disabled and stored results cleared.');
  const status = await session.invoke('get_cleanup_cache_status');
  expect(status.entry_count).toBe(0);
  expect(status.payload_bytes).toBe(0);
  expect(status.session.hits).toBeGreaterThanOrEqual(0);
  await page.reload();
  await openSettings(page, 'privacy');
  await page.getByRole('button', { name: 'More options', exact: true }).click();
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-checked', 'true');
  seedCache();
  expect((await session.invoke('get_cleanup_cache_status')).entry_count).toBeGreaterThan(0);
  await page.getByRole('button', { name: 'Clear cache', exact: true }).click();
  await expect(storage).toContainText('Cache cleared.');
  await expect(storage).toContainText('0 cached results');
  expect((await session.invoke('get_cleanup_cache_status')).entry_count).toBe(0);
});
