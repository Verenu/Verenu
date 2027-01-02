import { test, expect, emit, holdCommand, openDatabase, openSettings } from './fixtures.mjs';
import { randomUUID } from 'node:crypto';

const expireAfter = (session, days) => session.invoke('set_vocabulary_expiration', { days });
const synced = page => emit(page, 'verenu:sync-status', { state: 'synced' });
const rowOf = page => page.locator('[data-setting-target="text-vocabulary-expiration"]');
const selectOf = page => rowOf(page).getByRole('button', { name: 'Delete unused vocabulary after' });
const failCommand = (page, command, error) => page.route('**/__verenu_dev/invoke', route => route.request().postDataJSON()?.command === command
  ? route.fulfill({ status: 500, contentType: 'application/json', body: JSON.stringify({ error }) }) : route.fallback());
/** Keeps the first answer about the policy, as it is at that moment, until the test lets it through. */
const holdPolicy = page => holdCommand(page, 'get_vocabulary_expiration', null, { answered: true, once: true });

test.afterEach(({ session }) => expireAfter(session, null));

test('vocabulary expiration waits for its saved policy', async ({ page, session }, testInfo) => {
  await expireAfter(session, 60);
  const held = await holdCommand(page, 'get_vocabulary_expiration');
  await openSettings(page, 'text');
  await held.sent;
  const row = rowOf(page);
  await expect(row.getByRole('status')).toHaveText('Loading…');
  await expect(selectOf(page)).toHaveCount(0);
  await row.scrollIntoViewIfNeeded();
  await expect.poll(() => row.evaluate(element => {
    let opacity = 1;
    for (let node = element; node; node = node.parentElement) opacity *= Number(getComputedStyle(node).opacity);
    return opacity;
  })).toBeGreaterThan(0.99);
  await page.screenshot({ path: testInfo.outputPath('vocabulary-policy-loading.png') });
  held.release();
  await expect(selectOf(page)).toHaveText('60 days');
  await page.screenshot({ path: testInfo.outputPath('vocabulary-policy-loaded.png') });
});

test('vocabulary expiration reports an unavailable policy instead of Off', async ({ page, session }) => {
  await expireAfter(session, 60);
  await failCommand(page, 'get_vocabulary_expiration', 'Synthetic status failure');
  await openSettings(page, 'text');
  await expect(rowOf(page).getByRole('status')).toHaveText('Unavailable');
  await expect(selectOf(page)).toHaveCount(0);
  await expect(page.getByRole('alert')).toBeVisible();
  await page.unrouteAll({ behavior: 'wait' });
  await synced(page);
  await expect(selectOf(page)).toHaveText('60 days');
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('an older sync response cannot overwrite a newer policy', async ({ page, session }) => {
  await expireAfter(session, null);
  await openSettings(page, 'text');
  const select = selectOf(page);
  await expect(select).toHaveText('Off');
  const held = await holdPolicy(page);
  await synced(page);
  await held.sent;
  await select.click();
  await page.getByRole('option', { name: '60 days', exact: true }).click();
  await expect(select).toHaveText('60 days');
  await held.release();
  await expect(select).toHaveText('60 days');
  expect((await session.invoke('get_vocabulary_expiration')).days).toBe(60);
});

test('a late initial response cannot overwrite a newer sync refresh', async ({ page, session }) => {
  await expireAfter(session, null);
  const held = await holdPolicy(page);
  await openSettings(page, 'text');
  await held.sent;
  await expireAfter(session, 60);
  await synced(page);
  await expect(selectOf(page)).toHaveText('60 days');
  await held.release();
  await expect(selectOf(page)).toHaveText('60 days');
});

test('a failed edit does not leave a stale policy visible after sync', async ({ page, session }) => {
  await expireAfter(session, 60);
  await openSettings(page, 'text');
  const select = selectOf(page);
  await expect(select).toHaveText('60 days');
  await expireAfter(session, 7);
  await failCommand(page, 'set_vocabulary_expiration', 'Synthetic save failure');
  const held = await holdPolicy(page);
  await synced(page);
  await held.sent;
  await select.click();
  await page.getByRole('option', { name: '8 days', exact: true }).click();
  await expect(rowOf(page).getByRole('status')).toHaveText('Unavailable');
  await held.release();
  await expect(select).toHaveCount(0);
  expect((await session.invoke('get_vocabulary_expiration')).days).toBe(7);
  await expect(page.getByRole('alert')).toContainText('Could not save vocabulary expiration');
});

test('a restored item is not offered again when its refresh fails', async ({ page, session }) => {
  const db = openDatabase();
  const uuid = randomUUID();
  const requestId = randomUUID();
  try {
    db.prepare("INSERT INTO dictionary(term,uuid,created_at) VALUES ('Synthetic expired policy word',?,datetime('now','-20 days'))").run(uuid);
    db.prepare('INSERT INTO dictionary_contexts(context_id,dictionary_id) SELECT id,(SELECT id FROM dictionary WHERE uuid=?) FROM contexts WHERE is_everywhere=1').run(uuid);
    db.prepare("INSERT INTO vocabulary_expiration_marks(item_uuid,cutoff,deleted_at,request_id) VALUES (?,datetime('now','-7 days'),datetime('now'),?)").run(uuid, requestId);
    await openSettings(page, 'text');
    await page.getByRole('button', { name: '1 deleted', exact: true }).click();
    const deleted = page.locator('#deleted-vocabulary');
    await expect(deleted).toContainText('Synthetic expired policy word');
    await failCommand(page, 'get_vocabulary_expiration', 'Synthetic status failure');
    await deleted.getByRole('button', { name: 'Restore', exact: true }).click();
    await expect(rowOf(page).getByRole('status')).toHaveText('Unavailable');
    await expect(deleted).toHaveCount(0);
    expect((await session.invoke('get_vocabulary_expiration')).deleted.some(item => item.request_id === requestId)).toBe(false);
    await expect(page.getByRole('alert')).toContainText('Vocabulary restored, but its status could not be refreshed');
  } finally {
    db.prepare('DELETE FROM vocabulary_expiration_marks WHERE item_uuid=?').run(uuid);
    db.prepare('DELETE FROM vocabulary_expiration_usage WHERE item_uuid=?').run(uuid);
    db.prepare('DELETE FROM dictionary WHERE uuid=?').run(uuid);
    db.close();
  }
});

test('a saved policy is not replaced by a stale label when refresh fails', async ({ page, session }) => {
  await expireAfter(session, 60);
  await openSettings(page, 'text');
  const select = selectOf(page);
  await expect(select).toHaveText('60 days');
  await failCommand(page, 'get_vocabulary_expiration', 'Synthetic status failure');
  await select.click();
  await page.getByRole('option', { name: '7 days', exact: true }).click();
  await expect(rowOf(page).getByRole('status')).toHaveText('Unavailable');
  await expect(select).toHaveCount(0);
  expect((await session.invoke('get_vocabulary_expiration')).days).toBe(7);
  await expect(page.getByRole('alert')).toContainText('Policy saved, but its status could not be refreshed');
});
