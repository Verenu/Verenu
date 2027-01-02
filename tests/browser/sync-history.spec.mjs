import { randomUUID } from 'node:crypto';
import { test, expect, emit, openDatabase, openSettings } from './fixtures.mjs';

test('open Text settings reflects voice commands after sync without remount or appearance change', async ({ page, session }) => {
  const appearance = await session.setting('appearance_mode');
  await session.save({ voice_commands_enabled: false });
  await openSettings(page, 'text');
  const control = page.getByRole('switch', { name: 'Voice commands', exact: true });
  await control.scrollIntoViewIfNeeded();
  await expect(control).toHaveAttribute('aria-checked', 'false');
  expect(await session.setting('voice_commands_enabled')).toBe(false);
  await session.save({ voice_commands_enabled: true });
  await emit(page, 'verenu:sync-status', { state: 'synced' });
  await expect(control).toHaveAttribute('aria-checked', 'true');
  expect(await session.setting('voice_commands_enabled')).toBe(true);
  await session.save({ voice_commands_enabled: false });
  await emit(page, 'verenu:sync-status', { state: 'synced' });
  await expect(control).toHaveAttribute('aria-checked', 'false');
  expect(await session.setting('voice_commands_enabled')).toBe(false);
  await control.click();
  await expect(control).toHaveAttribute('aria-checked', 'true');
  expect(await session.setting('voice_commands_enabled')).toBe(true);
  expect(await session.setting('appearance_mode')).toEqual(appearance);
});

for (const [when, event, payload] of [
  ['when sync completes', 'verenu:sync-status', { state: 'synced' }],
  ['for a change over an open link', 'verenu:sync-data-changed', { tables: ['history'] }],
]) test(`Home refreshes imported history and totals ${when}`, async ({ page, session }) => {
  await page.locator('[data-debug-id="nav.home"]').click();
  const before = await session.invoke('get_stats');
  // Home shows no stats until there is a word to count.
  if (before.total_words > 0) await expect(page.locator('.stat-num').first()).toHaveText(before.total_words.toLocaleString('en-US'));
  else await expect(page.locator('.stat-line')).toHaveCount(0);
  const text = `Synthetic synced history ${randomUUID()}`;
  const db = openDatabase();
  db.exec('BEGIN IMMEDIATE;');
  let row;
  try {
    row = db.prepare('INSERT INTO transcriptions(raw_text,clean_text,words,spoken_words,duration_ms,api_used,app_name) VALUES(?,?,3,3,1200,?,?) RETURNING id').get(text, text, 'fixture-model', 'Synthetic sync app');
    db.prepare('INSERT INTO lifetime_stats(id,total_words) VALUES(1,3) ON CONFLICT(id) DO UPDATE SET total_words=total_words+3').run();
    db.exec('COMMIT;');
    await emit(page, 'verenu:sync-status', { state: 'syncing' });
    await expect(page.getByText(text, { exact: true })).toHaveCount(0);
    await emit(page, event, payload);
    await expect(page.getByText(text, { exact: true })).toBeVisible();
    await expect(page.locator('.stat-num').first()).toHaveText((before.total_words + 3).toLocaleString('en-US'));
  } finally {
    if (!row) db.exec('ROLLBACK;');
    else {
      db.prepare('DELETE FROM transcriptions WHERE id=?').run(row.id);
      db.prepare('UPDATE lifetime_stats SET total_words=total_words-3 WHERE id=1').run();
    }
    db.close();
  }
});
