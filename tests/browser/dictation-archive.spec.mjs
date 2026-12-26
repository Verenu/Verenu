import { test, expect } from './fixtures.mjs';
import fs from 'node:fs/promises';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const directory = path.dirname(process.env.VERENU_SESSION_ACCESS_FILE);
const archive = path.join(directory, 'data', 'dictation-archive', 'archive.db');
const RAW = 'um public synthetic archive sentence';

async function historyDb() {
  const manifest = JSON.parse(await fs.readFile(path.join(directory, 'session.json'), 'utf8'));
  expect(manifest.syntheticSeed, 'Only seed an owned public fixture database').toBe(true);
  const db = new DatabaseSync(path.join(directory, 'data', 'verenu.db'));
  db.exec('PRAGMA busy_timeout=5000');
  return db;
}

async function openDeveloperSettings(page) {
  await page.locator('[data-debug-id="nav.settings"]').click();
  await page.locator('[data-debug-id="settings.about"]').click();
  const version = page.locator('button.version-tap');
  await expect(version).toBeVisible();
  for (let tap = 0; tap < 10; tap += 1) await version.click();
  await page.locator('[data-debug-id="settings.developer"]').click();
  await page.getByRole('tab', { name: 'Developer Settings' }).click();
}

test('the archive is off by default, imports history, survives a reload, and deletes', async ({ page, session }) => {
  const db = await historyDb();
  db.prepare('INSERT INTO transcriptions(uuid, raw_text, clean_text, words, api_used) VALUES(?,?,?,?,?)')
    .run(`archive-${test.info().project.name}`, RAW, 'Public synthetic archive sentence.', 4, 'synthetic/speech/transcription');
  try {
    await openDeveloperSettings(page);
    const section = page.getByRole('region', { name: 'Dictation archive' });
    const keep = section.getByRole('switch', { name: 'Keep every dictation' });
    const audio = section.getByRole('switch', { name: 'Keep the audio too' });
    await expect(keep).toHaveAttribute('aria-checked', 'false');
    await expect(audio).toBeDisabled();
    await expect(section).toContainText('It ignores History retention');
    await expect(section).toContainText('Nothing saved yet');
    await section.screenshot({ path: path.join(directory, `archive-off-${test.info().project.name}.png`) });

    await keep.click();
    await expect(section.getByRole('status')).toContainText('Imported 1 dictation from history');
    await expect(section).toContainText('1 dictation using');
    await expect(audio).toBeEnabled();
    await expect(audio).toHaveAttribute('aria-checked', 'false');
    await audio.click();
    await expect(audio).toHaveAttribute('aria-checked', 'true');
    await expect.poll(() => session.invoke('get_setting', { key: 'dictation_archive_audio_enabled' })).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
    await section.screenshot({ path: path.join(directory, `archive-on-${test.info().project.name}.png`) });

    const saved = new DatabaseSync(archive, { readOnly: true });
    const record = JSON.parse(saved.prepare('SELECT payload FROM records').get().payload);
    saved.close();
    expect(record.raw_transcript).toBe(RAW);
    expect(record.missing).toEqual(expect.arrayContaining(['cleanup_calls', 'prompt_inputs', 'settings', 'cleanup_model']));

    await page.reload();
    await openDeveloperSettings(page);
    await expect(keep).toHaveAttribute('aria-checked', 'true');
    await section.getByRole('button', { name: 'Import history' }).click();
    await expect(section.getByRole('status')).toContainText('already in the archive');

    await section.getByRole('button', { name: 'Delete' }).click();
    const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog'));
    await expect(dialog).toContainText('1 dictation using');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(section).toContainText('1 dictation using');
    await section.getByRole('button', { name: 'Delete' }).click();
    await dialog.getByRole('button', { name: 'Delete archive' }).click();
    await expect(section).toContainText('Nothing saved yet');
    await expect(fs.stat(archive)).rejects.toThrow();
    expect(db.prepare('SELECT COUNT(*) AS n FROM transcriptions WHERE raw_text=?').get(RAW).n).toBe(1);
  } finally {
    await session.invoke('save_setting', { key: 'dictation_archive_audio_enabled', value: false });
    await session.invoke('save_setting', { key: 'dictation_archive_enabled', value: false });
    db.prepare('DELETE FROM transcriptions WHERE raw_text=?').run(RAW);
    db.close();
  }
});
